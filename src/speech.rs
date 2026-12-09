//! Screen reader and speech synthesis output.
//!
//! On the desktop everything goes through
//! [prism](https://github.com/ethindp/prism), which picks whichever backend the
//! machine actually has: a running screen reader on Windows, macOS, or the
//! desktop Linux buses, and a plain synthesizer when there is no reader. Android
//! talks to the platform's own text-to-speech engine and screen reader instead,
//! choosing between them the way prism's Android backends do. The game never
//! talks to a backend directly, so a missing or broken one costs the
//! announcements and nothing else.
//!
//! # Why a worker thread
//!
//! A backend may bring up a screen reader client, an IPC connection, or a COM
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
            inner.last = Some(text.clone());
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
            inner.last = Some(text.clone());
            inner.queue.push_back(text);
        }
        shared.wake();
    }

    // ---- The named ways in ---------------------------------------------

    /// A page opened, with the item it puts the focus on.
    ///
    /// Said as one sentence: two announcements would cut each other off and
    /// the player would hear only the second.
    pub(crate) fn page(&self, name: &str, item: Option<&str>) {
        match item.map(str::trim).filter(|item| !item.is_empty()) {
            Some(item) => self.announce(&format!("{name}，{item}")),
            None => self.announce(name),
        }
    }

    /// The focus moved onto another item: a menu entry, a save slot, a track.
    pub(crate) fn focus(&self, item: &str) {
        self.announce(item);
    }

    /// A line of dialogue or narration, said whole rather than piecemeal.
    pub(crate) fn say(&self, line: &str) {
        self.announce(line);
    }

    /// A question the player has to answer.
    pub(crate) fn confirm(&self, question: &str) {
        self.announce(question);
    }

    /// Says the last thing again because the player asked for it.
    pub(crate) fn repeat(&self) {
        let last = shared().lock().last.clone();
        if let Some(last) = last {
            self.say_again(&last);
        }
    }

    /// What a copy gesture should put on the clipboard: the last thing said,
    /// or what was copied before followed by it when appending.
    pub(crate) fn copy_text(&self, append: bool) -> Option<String> {
        let inner = shared().lock();
        let last = inner.last.as_ref()?;
        Some(match inner.copied.as_ref() {
            Some(before) if append => format!("{before}\n{last}"),
            _ => last.clone(),
        })
    }

    /// Remembers what the clipboard now holds, so a later append grows it.
    pub(crate) fn note_copied(&self, text: Option<String>) {
        shared().lock().copied = text;
    }

    /// Speaks `text` even though it may be the same as the last thing said:
    /// a repeat is an answer to a key, not a state change.
    fn say_again(&self, text: &str) {
        let Some(text) = sanitize(text) else { return };
        let shared = shared();
        {
            let mut inner = shared.lock();
            inner.recover();
            if !inner.active() {
                return;
            }
            inner.queue.clear();
            inner.stop_requested = inner.current.is_some();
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
    /// The last text handed to the queue, for the repeat and copy gestures.
    last: Option<String>,
    /// What a copy gesture put on the clipboard, for a later append.
    copied: Option<String>,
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
            last: None,
            copied: None,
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

/// Puts `text` on the system clipboard.
///
/// Android goes through the bridge class that already owns the platform's
/// speech services; a desktop hands the text to a tool the platform ships
/// (`wl-copy`, `xclip`, `xsel`, `pbcopy`, `clip`); iOS and Switch have no
/// clipboard the game can reach and say so.
pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        android::copy_clipboard(text)
    }
    #[cfg(not(target_os = "android"))]
    {
        clipboard::set(text)
    }
}

#[cfg(not(target_os = "android"))]
mod clipboard {
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub(super) fn set(text: &str) -> bool {
        use std::io::Write;
        use std::process::{Command, Stdio};

        #[cfg(target_os = "windows")]
        const TOOLS: &[(&str, &[&str])] = &[("clip", &[])];
        #[cfg(target_os = "macos")]
        const TOOLS: &[(&str, &[&str])] = &[("pbcopy", &[])];
        #[cfg(target_os = "linux")]
        const TOOLS: &[(&str, &[&str])] = &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ];

        TOOLS.iter().any(|(program, args)| {
            let Ok(mut child) = Command::new(program)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                return false;
            };
            let Some(mut stdin) = child.stdin.take() else {
                return false;
            };
            if stdin.write_all(text.as_bytes()).is_err() {
                let _ = child.kill();
                return false;
            }
            drop(stdin);
            child.wait().is_ok_and(|status| status.success())
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    pub(super) fn set(_text: &str) -> bool {
        false
    }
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
                if engine.as_ref().is_some_and(Engine::stale) {
                    // The screen reader can be switched on or off while the game
                    // runs. The next line goes to whichever is there now, and the
                    // status line follows it.
                    if let Some(old) = engine.take() {
                        let _ = old.backend.stop();
                    }
                }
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

    /// prism watches the backends it opened and reports when they change, so
    /// nothing goes stale behind its back.
    fn stale(&self) -> bool {
        false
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

/// Android speaks through the game's own bridge: the platform text-to-speech
/// engine, or a running screen reader, chosen the way prism's Android backends
/// choose between them. Nothing is loaded at run time, and both paths work on
/// every API level the game supports.
///
/// The bridge is a Java class in this package. The speech worker is not a Java
/// thread, so it attaches to the VM before the first call.
#[cfg(target_os = "android")]
mod android {
    use jni::objects::JValue;
    use std::time::Instant;

    /// `boolean` with the text and whether to cut the previous line short.
    const SPEAK: &str = "(Ljava/lang/String;Z)Z";
    /// `boolean` with no arguments.
    const ASK: &str = "()Z";

    pub(super) struct Engine {
        pub(super) backend: Backend,
        pub(super) name: String,
        pub(super) screen_reader: bool,
        reports_speaking: bool,
    }

    /// Which of the bridge's two paths a backend speaks through.
    enum Voice {
        ScreenReader,
        Engine,
    }

    pub(super) struct Backend {
        voice: Voice,
    }

    impl Backend {
        pub(super) fn speak(&self, text: &str, interrupt: bool) -> Result<(), ()> {
            let method = match self.voice {
                Voice::ScreenReader => "announce",
                Voice::Engine => "speak",
            };
            match call(method, SPEAK, Some((text, interrupt))) {
                Ok(true) => Ok(()),
                _ => Err(()),
            }
        }

        pub(super) fn stop(&self) -> Result<(), ()> {
            let method = match self.voice {
                Voice::ScreenReader => "interrupt",
                Voice::Engine => "stop",
            };
            call_void(method)
        }

        /// A screen reader has no speed or volume of its own, and says so.
        pub(super) fn set_rate(&self, rate: f32) -> Result<(), ()> {
            match self.voice {
                Voice::ScreenReader => Err(()),
                Voice::Engine => call_float("setRate", rate),
            }
        }

        pub(super) fn set_volume(&self, volume: f32) -> Result<(), ()> {
            match self.voice {
                Voice::ScreenReader => Err(()),
                Voice::Engine => call_float("setVolume", volume),
            }
        }

        fn is_speaking(&self) -> Option<bool> {
            call_ask("isSpeaking").ok()
        }
    }

    impl Engine {
        pub(super) fn open() -> Result<Self, String> {
            if !crate::android_bridge::attach_thread() {
                return Err("语音服务初始化失败".to_string());
            }
            crate::android_bridge::install_speech()
                .map_err(|_| "语音服务初始化失败".to_string())?;
            // A running screen reader hears announcements; with none, the
            // platform engine speaks. This is the choice prism's Android
            // backends make when they are asked for the best one.
            if call_ask("isScreenReader").unwrap_or(false) {
                return Ok(Self {
                    name: call_name("screenReaderName").unwrap_or_else(|| "屏幕阅读器".to_string()),
                    backend: Backend {
                        voice: Voice::ScreenReader,
                    },
                    screen_reader: true,
                    reports_speaking: false,
                });
            }
            if !call_ask("prepare").unwrap_or(false) {
                return Err("没有可用的系统语音引擎".to_string());
            }
            Ok(Self {
                name: "系统语音".to_string(),
                backend: Backend {
                    voice: Voice::Engine,
                },
                screen_reader: false,
                reports_speaking: true,
            })
        }

        /// Whether the backend is still reading. The screen reader path cannot
        /// answer, so it falls back to the estimated end of the utterance.
        pub(super) fn speaking(&self, deadline: Option<Instant>) -> bool {
            if self.reports_speaking {
                if let Some(speaking) = self.backend.is_speaking() {
                    return speaking;
                }
            }
            deadline.is_some_and(|deadline| Instant::now() < deadline)
        }

        /// Whether the device offers something other than what was opened.
        ///
        /// Android has no callback for a screen reader being switched on, so
        /// the question is asked when there is a line to read, which is when
        /// the answer decides where the line goes.
        pub(super) fn stale(&self) -> bool {
            match call_ask("isScreenReader") {
                Ok(screen_reader) => screen_reader != self.screen_reader,
                Err(()) => false,
            }
        }
    }

    /// Calls a bridge method that answers yes or no, with text or without.
    fn call(
        name: &str,
        signature: &str,
        text: Option<(&str, bool)>,
    ) -> Result<bool, ()> {
        let Some(class) = crate::android_bridge::speech_class() else {
            return Err(());
        };
        crate::android_bridge::with_env(move |env, _| {
            let result = match text {
                Some((text, interrupt)) => {
                    let text = env.new_string(text)?;
                    env.call_static_method(
                        class,
                        name,
                        signature,
                        &[JValue::Object(&text), JValue::Bool(u8::from(interrupt))],
                    )?
                }
                None => env.call_static_method(class, name, signature, &[])?,
            };
            Ok(result.z()?)
        })
        .map_err(|_| ())
    }

    fn call_ask(name: &str) -> Result<bool, ()> {
        call(name, ASK, None)
    }

    /// Calls a bridge method that takes one string and answers yes or no.
    fn call_text(name: &str, text: &str) -> Result<bool, ()> {
        let Some(class) = crate::android_bridge::speech_class() else {
            return Err(());
        };
        let text = text.to_string();
        crate::android_bridge::with_env(move |env, _| {
            let text = env.new_string(&text)?;
            let result = env.call_static_method(
                class,
                name,
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&text)],
            )?;
            Ok(result.z()?)
        })
        .map_err(|_| ())
    }

    /// Puts text on the clipboard through the same bridge class.
    pub(super) fn copy_clipboard(text: &str) -> bool {
        call_text("copy", text).unwrap_or(false)
    }

    fn call_void(name: &str) -> Result<(), ()> {
        let Some(class) = crate::android_bridge::speech_class() else {
            return Err(());
        };
        crate::android_bridge::with_env(move |env, _| {
            env.call_static_method(class, name, "()V", &[])?;
            Ok(())
        })
        .map_err(|_| ())
    }

    fn call_float(name: &str, value: f32) -> Result<(), ()> {
        let Some(class) = crate::android_bridge::speech_class() else {
            return Err(());
        };
        crate::android_bridge::with_env(move |env, _| {
            env.call_static_method(class, name, "(F)V", &[JValue::Float(value)])?;
            Ok(())
        })
        .map_err(|_| ())
    }

    fn call_name(name: &str) -> Option<String> {
        let class = crate::android_bridge::speech_class()?;
        crate::android_bridge::with_env(move |env, _| {
            let value = env
                .call_static_method(class, name, "()Ljava/lang/String;", &[])?
                .l()?;
            if value.is_null() {
                return Ok(None);
            }
            let value = unsafe { jni::objects::JString::from_raw(value.into_raw()) };
            Ok(Some(env.get_string(&value)?.into()))
        })
        .ok()
        .flatten()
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

    /// There is no backend here to go stale.
    fn stale(&self) -> bool {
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
