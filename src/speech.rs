//! Screen reader and speech synthesis output.
//!
//! Everything goes through [prism](https://github.com/ethindp/prism), which
//! picks whichever backend the machine actually has: a running screen reader
//! on Windows, macOS, or the desktop Linux buses, and a plain synthesizer when
//! there is no reader. The game never talks to a backend directly, so a missing
//! or broken one costs the announcements and nothing else.
//!
//! # Why a worker thread
//!
//! prism may bring up a screen reader client, an IPC connection, or a COM
//! object on first use, and speaking blocks until the backend has accepted the
//! text. None of that may happen on the render thread of a 60 fps visual novel,
//! so a single long-lived worker owns the backend and every call into it.
//! [`Speech`] itself is a handle onto shared state: it only ever queues text and
//! pokes the worker.
//!
//! # What gets spoken when
//!
//! The queue follows the general interruption rules for screen reader output
//! (see the "speech interrupt rules" chapter of the project notes):
//!
//! * A key press never stops speech by itself. It only records that the player
//!   is acting, [`Speech::note_input`].
//! * The first announcement after that input is the answer to it, and replaces
//!   whatever was being read, [`Speech::announce`].
//! * Anything else queues behind the current utterance unless the player is
//!   still acting, in which case only the newest update is kept,
//!   [`Speech::update`].
//! * Text identical to what is already being read or waiting is dropped.
//! * Leaving a round, pausing, and quitting clear the queue instead of saying
//!   goodbye.

use crate::settings::Speech as SpeechSettings;
#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_env = "msvc")))]
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// How long after the last key press the player still counts as acting.
const INPUT_GRACE: Duration = Duration::from_millis(700);
/// How many announcements may wait behind the one being read.
const MAX_QUEUED: usize = 4;
/// How often the worker looks at the queue and at the current utterance.
const POLL: Duration = Duration::from_millis(100);
/// Reading speed used when the backend cannot report whether it is speaking.
const MILLIS_PER_CHARACTER: f32 = 200.;
/// Extra time left after the estimated end of an utterance.
const UTTERANCE_TAIL: Duration = Duration::from_millis(250);
/// How long a backend gets to start before its silence ends the utterance.
/// Android's engine reports that it is not speaking until the audio has begun,
/// so without this a line would be cut off the moment it started.
const UTTERANCE_START: Duration = Duration::from_millis(250);
/// How long a backend that failed stays unfailed before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(30);

static SHARED: OnceLock<Shared> = OnceLock::new();

/// Handle onto the shared speech queue.
///
/// Cheap to copy: everything lives in the module's single worker program.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Speech;

/// What the backend turned out to be, for the settings page to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// The worker has not reported yet.
    Pending,
    /// A backend is up.
    Ready { name: String, screen_reader: bool },
    /// Nothing usable on this machine, with the reason in Chinese.
    Unavailable(String),
}

impl Speech {
    /// Stores the settings and makes them take effect, including stopping
    /// speech that the player just switched off.
    pub(crate) fn configure(&self, settings: &SpeechSettings) {
        {
            let mut inner = shared().lock();
            inner.settings = settings.clone();
            inner.recover();
            if !inner.active() {
                inner.silence();
            }
        }
        shared().wake();
    }

    /// Records a key press or click: the next announcement is its answer, and
    /// until [`INPUT_GRACE`] later only the newest update is kept.
    pub(crate) fn note_input(&self) {
        let shared = shared();
        {
            let mut inner = shared.lock();
            inner.input_at = Some(Instant::now());
            inner.recover();
        }
        shared.wake();
    }

    /// Speaks text that answers the player's most recent input.
    ///
    /// Reads over the current utterance and drops everything waiting, which is
    /// what a player pressing a key expects: the new line matters, the backlog
    /// does not.
    pub(crate) fn announce(&self, text: &str) {
        let Some(text) = sanitize(text) else { return };
        let shared = shared();
        {
            let mut inner = shared.lock();
            inner.recover();
            if !inner.active() || inner.mentions(&text) {
                return;
            }
            inner.queue.clear();
            inner.stop_requested = inner.current.is_some();
            inner.queue.push_back(text);
        }
        shared.wake();
    }

    /// Speaks text that reports a state change without answering a key.
    ///
    /// Queues behind the current utterance, except while the player is acting:
    /// then the queue is trimmed to this newest update, so dragging a slider or
    /// holding an arrow key does not build a backlog of stale values.
    pub(crate) fn update(&self, text: &str) {
        let Some(text) = sanitize(text) else { return };
        let shared = shared();
        {
            let mut inner = shared.lock();
            inner.recover();
            if !inner.active() || inner.mentions(&text) {
                return;
            }
            if inner.acting() {
                inner.queue.clear();
            }
            while inner.queue.len() >= MAX_QUEUED {
                inner.queue.pop_front();
            }
            inner.queue.push_back(text);
        }
        shared.wake();
    }

    /// Drops the queue and stops speaking. Used when leaving a round, pausing,
    /// and at exit; never followed by a spoken farewell.
    pub(crate) fn clear(&self) {
        let shared = shared();
        {
            let mut inner = shared.lock();
            inner.silence();
        }
        shared.wake();
    }

    /// Whether announcements happen at all, as the settings now stand. False
    /// before the first [`Self::configure`] call.
    pub(crate) fn enabled(&self) -> bool {
        let inner = shared().lock();
        inner.usable() && inner.active()
    }

    /// The backend name for the settings page, or why there is none.
    pub(crate) fn status_text(&self) -> String {
        match &shared().lock().status {
            Status::Pending => "正在检测语音后端…".to_string(),
            Status::Ready {
                name,
                screen_reader: true,
            } => format!("{name}（屏幕阅读器）"),
            Status::Ready {
                name,
                screen_reader: false,
            } => format!("{name}（语音合成）"),
            Status::Unavailable(reason) => reason.clone(),
        }
    }
}

struct Shared {
    inner: Mutex<Inner>,
    worker: OnceLock<Thread>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic in the worker must cost announcements, not the game.
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Starts the worker on first use and, once started, wakes it up.
    fn wake(&self) {
        let thread = self.worker.get_or_init(|| {
            let shared = SHARED.get().expect("shared state outlives its handle");
            thread::Builder::new()
                .name("speech".into())
                .spawn(move || run(shared))
                .ok()
                .map_or_else(|| thread::current(), |handle| handle.thread().clone())
        });
        thread.unpark();
    }
}

struct Inner {
    settings: SpeechSettings,
    status: Status,
    /// Text waiting to be read, oldest first.
    queue: VecDeque<String>,
    /// Text the backend is reading now.
    current: Option<String>,
    /// When [`Self::current`] is estimated to end, for backends that cannot
    /// report whether they are still speaking.
    deadline: Option<Instant>,
    /// When the backend was handed [`Self::current`], so that the silence of a
    /// backend that has not started yet does not end the utterance.
    started: Option<Instant>,
    /// The worker should silence the backend before reading anything else.
    stop_requested: bool,
    /// Settings as last applied to the backend, rate and volume.
    applied: Option<(f32, f32)>,
    /// Last input from the player, for [`INPUT_GRACE`].
    input_at: Option<Instant>,
    /// When the next attempt at opening a backend is allowed, or `None` when
    /// there is nothing to wait for.
    retry_at: Option<Instant>,
    shutdown: bool,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            settings: SpeechSettings::default(),
            status: Status::Pending,
            queue: VecDeque::new(),
            current: None,
            deadline: None,
            started: None,
            stop_requested: false,
            applied: None,
            input_at: None,
            retry_at: None,
            shutdown: false,
        }
    }
}

impl Inner {
    /// Drop what is being read and what is waiting, and stop the backend.
    fn silence(&mut self) {
        self.queue.clear();
        self.current = None;
        self.deadline = None;
        self.started = None;
        self.stop_requested = true;
    }

    /// Whether a backend was found at all.
    fn usable(&self) -> bool {
        !matches!(self.status, Status::Unavailable(_))
    }

    /// Forget an earlier failure once [`RETRY_AFTER`] has passed, so that the
    /// next thing the player does tries the backend again.
    ///
    /// A backend can be missing for a moment — a phone whose engine was still
    /// starting, a library path a player has just repaired — and the game must
    /// not need a restart to notice. Only the paths a player drives call this:
    /// keys, clicks, new announcements, settings. Never a timer.
    fn recover(&mut self) {
        let due = match &self.status {
            Status::Unavailable(_) => self.retry_at.is_none_or(|at| Instant::now() >= at),
            _ => false,
        };
        if due {
            self.status = Status::Pending;
            self.retry_at = None;
        }
    }

    /// Whether the player wants announcements. Until the player says either
    /// way, speak whenever a backend is usable: a machine with a working speech
    /// backend is a machine where someone relies on speech, and a player who
    /// hears nothing has no way to find the switch that turns it on. Usable has
    /// to include a backend that has not been opened yet, because a queued
    /// announcement is what opens one: waiting for [`Status::Ready`] before
    /// queueing would leave automatic speech silent for good.
    fn active(&self) -> bool {
        match self.settings.enabled {
            Some(enabled) => enabled,
            None => self.usable(),
        }
    }

    fn acting(&self) -> bool {
        self.input_at
            .is_some_and(|at| at.elapsed() < INPUT_GRACE)
    }

    /// Whether `text` is already being read or waiting to be.
    fn mentions(&self, text: &str) -> bool {
        self.current.as_deref() == Some(text) || self.queue.iter().any(|queued| queued.as_str() == text)
    }
}

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared {
        inner: Mutex::new(Inner::default()),
        worker: OnceLock::new(),
    })
}

/// Trims and flattens text into something a synthesizer reads as one sentence:
/// line breaks become a pause, other control characters disappear, and empty
/// results say nothing at all.
fn sanitize(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' | '\r' | '\u{b}' | '\u{c}' => {
                if !out.ends_with('，') {
                    out.push('，');
                }
            }
            character if character.is_control() => {}
            character => out.push(character),
        }
    }
    let trimmed = out
        .trim_matches(|character| matches!(character, ' ' | '\u{3000}' | '，'))
        .trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Guesses how long the backend needs to read `text` at `rate`.
fn estimate(text: &str, rate: f32) -> Duration {
    let characters = text.chars().count().max(1) as f32;
    // prism's 0.5 is neutral speed; slower means proportionally more time.
    let millis = characters * MILLIS_PER_CHARACTER * (0.5 / rate.clamp(0.1, 1.));
    Duration::from_millis(millis as u64) + UTTERANCE_TAIL
}

/// What the worker should do next.
enum Step {
    Idle,
    Stop,
    Speak(String),
}

fn run(shared: &'static Shared) {
    let mut engine: Option<Engine> = None;
    loop {
        let step = {
            let mut inner = shared.lock();
            if inner.shutdown {
                break;
            }
            plan(&mut inner, engine.as_ref())
        };
        match step {
            Step::Idle => thread::park_timeout(POLL),
            Step::Stop => {
                if let Some(engine) = &engine {
                    let _ = engine.backend.stop();
                }
                let mut inner = shared.lock();
                inner.stop_requested = false;
                inner.current = None;
                inner.deadline = None;
                inner.started = None;
            }
            Step::Speak(text) => {
                if engine.is_none() {
                    match Engine::open() {
                        Ok(opened) => {
                            let mut inner = shared.lock();
                            inner.status = Status::Ready {
                                name: opened.name.clone(),
                                screen_reader: opened.screen_reader,
                            };
                            inner.applied = None;
                            inner.retry_at = None;
                            engine = Some(opened);
                        }
                        Err(reason) => {
                            let mut inner = shared.lock();
                            inner.status = Status::Unavailable(reason);
                            inner.retry_at = Some(Instant::now() + RETRY_AFTER);
                            inner.queue.clear();
                            continue;
                        }
                    }
                }
                let Some(opened) = engine.as_mut() else {
                    continue;
                };
                apply_settings(shared, opened);
                // The player may have switched speech off or replaced the text
                // while the backend was being prepared.
                if !shared.lock().queue.front().is_some_and(|next| *next == text) {
                    continue;
                }
                let rate = shared.lock().settings.rate;
                let _ = opened.backend.speak(&text, true);
                let mut inner = shared.lock();
                // The queue may have been replaced while the backend was taking
                // the text, in which case the line that replaced it is the one
                // to keep.
                if inner.queue.front().is_some_and(|next| *next == text) {
                    inner.queue.pop_front();
                }
                inner.current = Some(text.clone());
                inner.deadline = Some(Instant::now() + estimate(&text, rate));
                inner.started = Some(Instant::now());
            }
        }
    }
}

/// Decides the next worker step without calling into the backend.
fn plan(inner: &mut Inner, engine: Option<&Engine>) -> Step {
    if !inner.active() {
        inner.queue.clear();
        if inner.stop_requested || inner.current.is_some() {
            return Step::Stop;
        }
        return Step::Idle;
    }
    if inner.stop_requested {
        return Step::Stop;
    }
    if let (Some(engine), Some(_)) = (engine, inner.current.as_ref()) {
        // A backend that was only just handed the text may not have started
        // yet, and would otherwise look finished straight away.
        let settled = inner
            .started
            .is_none_or(|started| started.elapsed() >= UTTERANCE_START);
        if settled && !engine.speaking(inner.deadline) {
            inner.current = None;
            inner.deadline = None;
            inner.started = None;
        }
    }
    if inner.current.is_some() {
        return Step::Idle;
    }
    // A backend that just failed is not reopened for every single line.
    if inner.retry_at.is_some_and(|at| Instant::now() < at) {
        return Step::Idle;
    }
    match inner.queue.front().cloned() {
        Some(text) => Step::Speak(text),
        None => Step::Idle,
    }
}

fn apply_settings(shared: &'static Shared, engine: &mut Engine) {
    let wanted = {
        let inner = shared.lock();
        (inner.settings.rate, inner.settings.volume)
    };
    if shared.lock().applied == Some(wanted) {
        return;
    }
    // Screen readers cannot have their speed or volume set, and say so; that is
    // not a failure worth reporting.
    let _ = engine.backend.set_rate(wanted.0);
    let _ = engine.backend.set_volume(wanted.1);
    shared.lock().applied = Some(wanted);
}

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_env = "msvc")))]
struct Engine {
    backend: prismer::Backend<'static>,
    name: String,
    screen_reader: bool,
    reports_speaking: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_env = "msvc")))]
impl Engine {
    fn open() -> Result<Self, String> {
        let prism = prism()?;
        let backend = prism
            .create_best()
            .map_err(|error| format!("没有可用的语音后端（{error:?}）"))?;
        let features = backend.features();
        if !has(features, prismer::Features::SPEAK) {
            return Err("语音后端不支持朗读".to_string());
        }
        Ok(Self {
            name: backend.name(),
            screen_reader: has(features, prismer::Features::IS_SCREEN_READER),
            reports_speaking: has(features, prismer::Features::IS_SPEAKING),
            backend,
        })
    }

    /// Whether the backend is still reading. Backends that cannot answer fall
    /// back to the estimated end of the utterance.
    fn speaking(&self, deadline: Option<Instant>) -> bool {
        if self.reports_speaking {
            if let Ok(speaking) = self.backend.is_speaking() {
                return speaking;
            }
        }
        deadline.is_some_and(|deadline| Instant::now() < deadline)
    }
}

/// Whether a backend advertises every capability in `wanted`.
#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_env = "msvc")))]
fn has(features: prismer::Features, wanted: prismer::Features) -> bool {
    (features & wanted) == wanted
}

/// The prism context, created once per process and kept forever: a second
/// context would race the first over the same registries and buses.
///
/// It lives in a thread local rather than a static because prism's context is
/// neither `Send` nor `Sync`; only the speech worker ever touches it, and it
/// outlives the thread's stack because it is leaked on creation.
#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_env = "msvc")))]
fn prism() -> Result<&'static prismer::Prism, String> {
    thread_local! {
        static PRISM: Cell<Option<&'static prismer::Prism>> = const { Cell::new(None) };
    }
    if let Some(prism) = PRISM.get() {
        return Ok(prism);
    }
    let prism = prismer::Prism::new().map_err(|_| "语音引擎初始化失败".to_string())?;
    let prism: &'static prismer::Prism = Box::leak(Box::new(prism));
    PRISM.set(Some(prism));
    Ok(prism)
}

/// Android reaches prism through the library's own Java bridge: the release is
/// an AAR whose native half only loads on API level 26 and later. Every symbol
/// is therefore resolved at run time, and a device below that level — or one
/// whose library fails to load — keeps quiet instead of failing to start.
///
/// The backends are Java objects. prism asks native threads to attach
/// themselves to the VM, and the speech worker is one of those, so it attaches
/// before the library is touched.
#[cfg(target_os = "android")]
mod android {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::sync::OnceLock;
    use std::time::Instant;

    /// The native half of prism's AAR, extracted next to the game library.
    const LIBRARY: &str = "libprism.so\0";
    const RTLD_NOW: c_int = 2;
    /// `PRISM_OK`, the only error value this module compares against.
    const OK: c_int = 0;
    /// The first Android release prism supports.
    const MIN_API_LEVEL: i32 = 26;
    /// `PRISM_BACKEND_SUPPORTS_SPEAK`.
    const SUPPORTS_SPEAK: u64 = 1 << 2;
    /// `PRISM_BACKEND_SUPPORTS_IS_SPEAKING`.
    const SUPPORTS_IS_SPEAKING: u64 = 1 << 6;
    /// `PRISM_BACKEND_IS_SCREEN_READER`.
    const IS_SCREEN_READER: u64 = 1 << 56;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// Room for the `PrismConfig` that `prism_config_init` returns by value.
    ///
    /// The struct stays opaque here: only prism reads its fields, so a buffer
    /// larger than the real struct keeps the copy the C ABI performs safe.
    #[repr(C, align(8))]
    struct Config([u8; 256]);

    type ConfigInit = unsafe extern "C" fn() -> Config;
    type Init = unsafe extern "C" fn(*mut Config) -> *mut c_void;
    type CreateBest = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Name = unsafe extern "C" fn(*mut c_void) -> *const c_char;
    type Features = unsafe extern "C" fn(*mut c_void) -> u64;
    type Speak = unsafe extern "C" fn(*mut c_void, *const c_char, bool) -> c_int;
    type Stop = unsafe extern "C" fn(*mut c_void) -> c_int;
    type IsSpeaking = unsafe extern "C" fn(*mut c_void, *mut bool) -> c_int;
    type SetFloat = unsafe extern "C" fn(*mut c_void, f32) -> c_int;
    type Free = unsafe extern "C" fn(*mut c_void);

    /// The prism entry points this module uses, resolved once per process,
    /// together with the one context they are used with.
    ///
    /// The context is built here, with the symbols, and not with the backend:
    /// prism cannot reuse a context after shutdown and the backend registry
    /// belongs to it, so a second context would race the first over the same
    /// registries. A backend that fails to open must not build another one.
    struct Api {
        /// The `PrismContext`, held as an address because the table lives in a
        /// static and a raw pointer would make it unsendable.
        context: usize,
        config_init: ConfigInit,
        init: Init,
        create_best: CreateBest,
        name: Name,
        features: Features,
        speak: Speak,
        stop: Stop,
        is_speaking: IsSpeaking,
        set_volume: SetFloat,
        set_rate: SetFloat,
        free: Free,
    }

    macro_rules! symbols {
        ($handle:expr, $($field:ident: $name:literal as $type:ty),+ $(,)?) => {
            Api {
                // Filled in once every symbol is in place.
                context: 0,
                $($field: unsafe {
                    let raw = dlsym($handle, concat!($name, "\0").as_ptr().cast());
                    if raw.is_null() {
                        return Err(format!("语音库缺少符号 {}", $name));
                    }
                    std::mem::transmute::<*mut c_void, $type>(raw)
                }),+
            }
        };
    }

    fn load() -> Result<Api, String> {
        let level = crate::android_bridge::api_level().unwrap_or(0);
        if level < MIN_API_LEVEL {
            return Err("Android 8.0 以下的系统不支持语音播报".to_string());
        }
        if !crate::android_bridge::attach_thread() {
            return Err("语音服务初始化失败".to_string());
        }
        crate::android_bridge::set_prism_context()
            .map_err(|_| "语音服务初始化失败".to_string())?;
        let handle = unsafe { dlopen(LIBRARY.as_ptr().cast(), RTLD_NOW) };
        if handle.is_null() {
            return Err("语音库加载失败".to_string());
        }
        // The handle is never closed: the cached pointers point into it.
        let mut api = symbols!(
            handle,
            config_init: "prism_config_init" as ConfigInit,
            init: "prism_init" as Init,
            create_best: "prism_registry_create_best" as CreateBest,
            name: "prism_backend_name" as Name,
            features: "prism_backend_get_features" as Features,
            speak: "prism_backend_speak" as Speak,
            stop: "prism_backend_stop" as Stop,
            is_speaking: "prism_backend_is_speaking" as IsSpeaking,
            set_volume: "prism_backend_set_volume" as SetFloat,
            set_rate: "prism_backend_set_rate" as SetFloat,
            free: "prism_backend_free" as Free,
        );
        let mut config = unsafe { (api.config_init)() };
        let context = unsafe { (api.init)(&mut config) };
        if context.is_null() {
            return Err("语音扩展初始化失败".to_string());
        }
        api.context = context as usize;
        Ok(api)
    }

    fn api() -> Result<&'static Api, String> {
        static API: OnceLock<Result<Api, String>> = OnceLock::new();
        API.get_or_init(load).as_ref().map_err(Clone::clone)
    }

    pub(super) struct Backend {
        api: &'static Api,
        raw: *mut c_void,
    }

    impl Backend {
        fn name(&self) -> String {
            let name = unsafe { (self.api.name)(self.raw) };
            if name.is_null() {
                return "语音合成".to_string();
            }
            unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        }

        pub(super) fn speak(&self, text: &str, interrupt: bool) -> c_int {
            // Announcements are stripped of control characters before they get
            // here, so a string that cannot be handed over means the caller
            // skipped that step; saying nothing is still the right answer.
            let Ok(text) = CString::new(text) else {
                return OK;
            };
            unsafe { (self.api.speak)(self.raw, text.as_ptr(), interrupt) }
        }

        pub(super) fn stop(&self) {
            unsafe { (self.api.stop)(self.raw) };
        }

        pub(super) fn set_rate(&self, rate: f32) {
            unsafe { (self.api.set_rate)(self.raw, rate) };
        }

        pub(super) fn set_volume(&self, volume: f32) {
            unsafe { (self.api.set_volume)(self.raw, volume) };
        }

        fn is_speaking(&self) -> Option<bool> {
            let mut speaking = false;
            let result = unsafe { (self.api.is_speaking)(self.raw, &mut speaking) };
            (result == OK).then_some(speaking)
        }
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            unsafe { (self.api.free)(self.raw) };
        }
    }

    pub(super) struct Engine {
        pub(super) backend: Backend,
        pub(super) name: String,
        pub(super) screen_reader: bool,
        reports_speaking: bool,
    }

    impl Engine {
        pub(super) fn open() -> Result<Self, String> {
            let api = api()?;
            let raw = unsafe { (api.create_best)(api.context as *mut c_void) };
            if raw.is_null() {
                return Err("没有可用的语音后端".to_string());
            }
            let backend = Backend { api, raw };
            let features = unsafe { (api.features)(raw) };
            // `create_best` may settle on a backend that carries other kinds of
            // access instead of speech, including the one that reads to nobody.
            if features & SUPPORTS_SPEAK == 0 {
                return Err("语音后端不支持朗读".to_string());
            }
            Ok(Self {
                name: backend.name(),
                backend,
                screen_reader: features & IS_SCREEN_READER != 0,
                reports_speaking: features & SUPPORTS_IS_SPEAKING != 0,
            })
        }

        /// Whether the backend is still reading. Backends that cannot answer
        /// fall back to the estimated end of the utterance.
        pub(super) fn speaking(&self, deadline: Option<Instant>) -> bool {
            if self.reports_speaking {
                if let Some(speaking) = self.backend.is_speaking() {
                    return speaking;
                }
            }
            deadline.is_some_and(|deadline| Instant::now() < deadline)
        }
    }
}

#[cfg(target_os = "android")]
use android::Engine;

/// The engine for platforms that have no speech runtime this crate can reach.
///
/// It keeps the shape the worker expects — a backend, the name of the voice
/// that would have been used, and whether the backend is a screen reader — so
/// that one worker serves every platform. Nothing here is ever constructed:
/// `open` fails and the worker then reports that speech is unsupported.
#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    all(target_os = "windows", target_env = "msvc"),
    target_os = "android"
)))]
struct Engine {
    name: String,
    screen_reader: bool,
    backend: Quiet,
}

/// A backend that quietly accepts and discards every request.
#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    all(target_os = "windows", target_env = "msvc"),
    target_os = "android"
)))]
struct Quiet;

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    all(target_os = "windows", target_env = "msvc"),
    target_os = "android"
)))]
impl Quiet {
    fn stop(&self) {}

    fn speak(&self, _text: &str, _interrupt: bool) -> Result<(), ()> {
        Ok(())
    }

    fn set_rate(&self, _rate: f32) {}

    fn set_volume(&self, _volume: f32) {}
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    all(target_os = "windows", target_env = "msvc"),
    target_os = "android"
)))]
impl Engine {
    fn open() -> Result<Self, String> {
        Err("此平台暂不支持语音播报".to_string())
    }

    fn speaking(&self, _deadline: Option<Instant>) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_flattens_lines_and_drops_empty_text() {
        assert_eq!(sanitize("  "), None);
        assert_eq!(sanitize("\n\r\n"), None);
        assert_eq!(
            sanitize("春原：\nおはよう").unwrap(),
            "春原：，おはよう".to_string()
        );
        assert_eq!(sanitize("欢迎回来\u{0}").unwrap(), "欢迎回来".to_string());
    }

    #[test]
    fn estimate_slows_down_with_the_rate() {
        let text = "一二三四五六七八九十";
        assert!(estimate(text, 0.5) < estimate(text, 0.25));
        assert!(estimate(text, 0.5) > estimate(text, 1.));
    }

    #[test]
    fn queue_keeps_the_newest_update_while_acting() {
        let mut inner = Inner::default();
        inner.status = Status::Ready {
            name: "test".into(),
            screen_reader: true,
        };
        assert!(inner.active());
        inner.input_at = Some(Instant::now());
        assert!(inner.acting());
        inner.input_at = Some(Instant::now() - INPUT_GRACE - Duration::from_millis(1));
        assert!(!inner.acting());
    }

    #[test]
    fn an_explicit_choice_beats_detection() {
        let mut inner = Inner::default();
        // Automatic speaks before anything was opened, so that the first
        // announcement is what opens a backend.
        assert!(inner.active());
        inner.settings.enabled = Some(false);
        assert!(!inner.active());
        inner.status = Status::Unavailable("none".into());
        inner.settings.enabled = None;
        assert!(!inner.active());
        inner.settings.enabled = Some(true);
        assert!(inner.active());
    }

    #[test]
    fn a_failed_backend_is_retried_after_the_wait() {
        let mut inner = Inner::default();
        inner.status = Status::Unavailable("none".into());
        inner.retry_at = Some(Instant::now() + RETRY_AFTER);
        inner.recover();
        assert!(matches!(inner.status, Status::Unavailable(_)));
        inner.retry_at = Some(Instant::now() - Duration::from_millis(1));
        inner.recover();
        assert!(matches!(inner.status, Status::Pending));
        assert!(inner.active());
    }

    #[test]
    fn duplicate_text_is_not_repeated() {
        let mut inner = Inner::default();
        inner.current = Some("你好".into());
        assert!(inner.mentions("你好"));
        inner.current = None;
        inner.queue.push_back("再见".into());
        assert!(inner.mentions("再见"));
        assert!(!inner.mentions("晚安"));
    }
}
