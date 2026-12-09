//! Screen reader and speech synthesis output.
//!
//! Every platform speaks through what it already has, the way CPyMO does, and
//! nothing third-party is linked in or loaded at run time. On Linux that is a
//! program the machine already ships: speech-dispatcher (which is also how Orca
//! speaks) or eSpeak. On Windows it is Tolk, loaded at run time, which hands the
//! line to whichever reader is running and falls back to `System.Speech`. On
//! Apple platforms it is the system itself: macOS drives `NSSpeechSynthesizer`
//! in the process, iOS posts to VoiceOver when it is on and falls back to
//! `AVSpeechSynthesizer` when it is off. Android talks to the platform's own
//! text-to-speech engine and screen reader, the Switch to its own reader. The
//! game never talks to a backend directly, so a missing or broken one costs the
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
    // 0.5 is the neutral speed the settings page starts from; slower means
    // proportionally more time.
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

/// iOS speech: VoiceOver when it is on, the system synthesiser when it is off.
///
/// AVFoundation and UIKit are Objective-C, and this crate deliberately has no
/// Objective-C toolchain of its own, so `packaging/ios/speech.m` (which the iOS
/// build already compiles) exposes four C functions. With VoiceOver running
/// they post an accessibility announcement, so the line is read with the voice
/// and speed chosen in the system; with it off they drive
/// `AVSpeechSynthesizer`. Asking VoiceOver's state comes through the same
/// bridge, which is what lets the game announce into a reader that is actually
/// running.
#[cfg(target_os = "ios")]
mod ios {
    use std::cell::Cell;
    use std::ffi::{c_char, CStr, CString};

    unsafe extern "C" {
        /// Reads `text`, replacing the line in progress when `interrupt` is set.
        fn clannad_ios_speak(text: *const c_char, interrupt: i32, rate: f32, volume: f32);
        /// Stops the line in progress.
        fn clannad_ios_stop();
        /// Non-zero while the synthesiser is still reading.
        fn clannad_ios_speaking() -> i32;
        /// The name of the screen reader that is running, or NULL.
        fn clannad_ios_reader() -> *const c_char;
    }

    /// VoiceOver's name, if VoiceOver is on.
    pub(super) fn reader() -> Option<String> {
        // SAFETY: the bridge returns either NULL or a string literal, which
        // lives for as long as the process does.
        let pointer = unsafe { clannad_ios_reader() };
        if pointer.is_null() {
            return None;
        }
        let name = unsafe { CStr::from_ptr(pointer) };
        Some(name.to_string_lossy().into_owned())
    }

    /// Speaks one line at a time through the system synthesiser.
    pub(super) struct Backend {
        rate: Cell<f32>,
        volume: Cell<f32>,
    }

    impl Backend {
        pub(super) fn open(rate: f32, volume: f32) -> Result<Self, String> {
            Ok(Self {
                rate: Cell::new(rate),
                volume: Cell::new(volume),
            })
        }

        /// A rate the synthesiser picks up on the next line. Its own neutral
        /// rate is 0.5, the same as ours.
        pub(super) fn set_rate(&self, rate: f32) -> Result<(), String> {
            self.rate.set(rate.clamp(0., 1.));
            Ok(())
        }

        /// The same, for volume.
        pub(super) fn set_volume(&self, volume: f32) -> Result<(), String> {
            self.volume.set(volume.clamp(0., 1.));
            Ok(())
        }

        /// Starts reading `text`, cutting off whatever is being read now.
        pub(super) fn speak(&self, text: &str, interrupt: bool) -> Result<(), String> {
            let text = CString::new(text).map_err(|error| error.to_string())?;
            // SAFETY: the pointer is a NUL-terminated string that outlives the
            // call, and the bridge copies it before returning.
            unsafe {
                clannad_ios_speak(
                    text.as_ptr(),
                    i32::from(interrupt),
                    self.rate.get(),
                    self.volume.get(),
                )
            };
            Ok(())
        }

        /// Stops the line in progress.
        pub(super) fn stop(&self) -> Result<(), String> {
            // SAFETY: the bridge takes no arguments and only touches its own
            // synthesiser.
            unsafe { clannad_ios_stop() };
            Ok(())
        }

        /// Whether the synthesiser is still reading.
        pub(super) fn is_speaking(&self) -> Result<bool, String> {
            // SAFETY: the bridge takes no arguments and reads one flag.
            Ok(unsafe { clannad_ios_speaking() } != 0)
        }
    }
}

#[cfg(target_os = "ios")]
struct Engine {
    backend: ios::Backend,
    name: String,
    screen_reader: bool,
}

#[cfg(target_os = "ios")]
impl Engine {
    fn open() -> Result<Self, String> {
        let backend = ios::Backend::open(0.5, 1.)?;
        Ok(Self {
            name: "iOS 语音".to_string(),
            screen_reader: ios::reader().is_some(),
            backend,
        })
    }

    /// The synthesiser always knows whether it is reading, so an estimated end
    /// of the utterance is never needed.
    fn speaking(&self, _deadline: Option<Instant>) -> bool {
        self.backend.is_speaking().unwrap_or(false)
    }

    /// VoiceOver can be switched on or off from the Control Centre while the
    /// game runs, so the next line goes to whichever state the device is in.
    fn stale(&self) -> bool {
        ios::reader().is_some() != self.screen_reader
    }
}

/// Speaking through Tolk, the Windows screen-reader bridge CPyMO uses too.
///
/// Tolk is loaded at run time rather than linked, so one executable reaches
/// whichever reader is running: NVDA, JAWS, Window-Eyes, ZDSR, or SAPI where
/// there is no reader at all.
///
/// The runtime travels inside the executable as resources. The first call
/// writes it to `%LOCALAPPDATA%\ClannadRemake\tolk` and loads it from there, so
/// the download stays a single file; a `Tolk.dll` beside the executable is used
/// instead when the runtime cannot be written.
#[cfg(target_os = "windows")]
mod tolk {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    /// The runtime files. `packaging/windows/app.rc` stores them as RCDATA
    /// resources counting up from [`RESOURCE_ID`], in this order.
    const FILES: [&str; 14] = [
        "byctrl.conf",
        "byctrl-x64.dll",
        "dolapi32.dll",
        "ibmeci.dll",
        "nvdaControllerClient64.dll",
        "PCTKUSR.dll",
        "SAAPI64.dll",
        "Tolk.dll",
        "TolkGml.dll",
        "TTSHelper.dll",
        "TTSHelperIFly.dll",
        "ZDCloudAPI.dll",
        "ZDSRAPI.ini",
        "ZDSRAPI_x64.dll",
    ];

    /// The id of the first file; `app.rc` counts up from here.
    const RESOURCE_ID: usize = 1000;
    /// `RT_RCDATA`, the resource type `app.rc` stores the files under.
    const RCDATA: usize = 10;
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn FindResourceW(module: *mut c_void, name: *const u16, kind: *const u16) -> *mut c_void;
        fn LoadResource(module: *mut c_void, resource: *mut c_void) -> *mut c_void;
        fn SizeofResource(module: *mut c_void, resource: *mut c_void) -> u32;
        fn LockResource(resource: *mut c_void) -> *mut c_void;
        fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    /// `Tolk_Output`: says one line, cutting the previous one short when asked.
    type Output = unsafe extern "system" fn(*const u16, u8) -> u8;
    /// `Tolk_Silence`.
    type Silence = unsafe extern "system" fn() -> u8;
    /// `Tolk_IsSpeaking`.
    type Speaking = unsafe extern "system" fn() -> u8;
    /// `Tolk_DetectScreenReader`.
    type Reader = unsafe extern "system" fn() -> *const u16;
    /// `Tolk_Load`.
    type Load = unsafe extern "system" fn();
    /// `Tolk_Unload`.
    type Unload = unsafe extern "system" fn();

    /// The loaded runtime and the entry points the game calls.
    pub(super) struct Tolk {
        module: *mut c_void,
        output: Output,
        silence: Silence,
        speaking: Speaking,
        reader: Reader,
        unload: Unload,
    }

    // Every entry point is a plain function inside one DLL; Tolk keeps no state
    // a second thread could race with.
    unsafe impl Send for Tolk {}
    unsafe impl Sync for Tolk {}

    impl Tolk {
        /// Fills the entry points from a loaded module and starts it up.
        unsafe fn from_module(module: *mut c_void) -> Option<Self> {
            let load: Load = unsafe { symbol(module, "Tolk_Load") }?;
            let output = unsafe { symbol(module, "Tolk_Output") }?;
            let silence = unsafe { symbol(module, "Tolk_Silence") }?;
            let speaking = unsafe { symbol(module, "Tolk_IsSpeaking") }?;
            let reader = unsafe { symbol(module, "Tolk_DetectScreenReader") }?;
            let unload = unsafe { symbol(module, "Tolk_Unload") }?;
            unsafe { load() };
            Some(Self {
                module,
                output,
                silence,
                speaking,
                reader,
                unload,
            })
        }

        /// Reads one line; `interrupt` cuts short whatever is being said.
        /// Tolk speaks at the reader's own rate, so there is nothing to set.
        pub(super) fn output(&self, text: &str, interrupt: bool) {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe { (self.output)(wide.as_ptr(), u8::from(interrupt)) };
        }

        /// Stops the line in progress.
        pub(super) fn silence(&self) {
            unsafe { (self.silence)() };
        }

        /// Whether the reader is still speaking.
        pub(super) fn is_speaking(&self) -> bool {
            unsafe { (self.speaking)() != 0 }
        }

        /// The reader running now, by the name Tolk gives it.
        pub(super) fn reader(&self) -> Option<String> {
            let name = unsafe { (self.reader)() };
            if name.is_null() {
                return None;
            }
            let length = (0..)
                .take_while(|&index| unsafe { *name.add(index) } != 0)
                .count();
            let name = unsafe { std::slice::from_raw_parts(name, length) };
            Some(String::from_utf16_lossy(name))
        }
    }

    impl Drop for Tolk {
        fn drop(&mut self) {
            unsafe {
                (self.unload)();
                FreeLibrary(self.module);
            }
        }
    }

    /// One exported function, by its C name.
    unsafe fn symbol<T>(module: *mut c_void, name: &str) -> Option<T> {
        let mut c_name = name.as_bytes().to_vec();
        c_name.push(0);
        let address = unsafe { GetProcAddress(module, c_name.as_ptr()) };
        if address.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute_copy(&address) })
    }

    /// The runtime, loaded once for the life of the process.
    static RUNTIME: OnceLock<Option<Tolk>> = OnceLock::new();

    /// The runtime, or `None` when this copy of the game carries none and no
    /// `Tolk.dll` can be found. Only the first call looks.
    pub(super) fn open() -> Option<&'static Tolk> {
        RUNTIME.get_or_init(load).as_ref()
    }

    fn load() -> Option<Tolk> {
        let mut dirs = Vec::new();
        if let Some(dir) = unpack() {
            dirs.push(dir);
        }
        let beside = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf));
        if let Some(dir) = beside {
            dirs.push(dir);
        }
        dirs.into_iter().find_map(|dir| load_from(&dir))
    }

    /// Loads `Tolk.dll` from `dir`, letting Windows find the rest of the
    /// runtime beside it.
    fn load_from(dir: &Path) -> Option<Tolk> {
        let path = dir.join("Tolk.dll");
        if !path.is_file() {
            return None;
        }
        let wide: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if module.is_null() {
            return None;
        }
        let runtime = unsafe { Tolk::from_module(module) };
        if runtime.is_none() {
            unsafe { FreeLibrary(module) };
        }
        runtime
    }

    /// Writes the embedded runtime to `%LOCALAPPDATA%` and returns the folder.
    /// A file already holding the right bytes is left alone, so an earlier run
    /// keeps its copy.
    fn unpack() -> Option<PathBuf> {
        let local = std::env::var_os("LOCALAPPDATA")?;
        let dir = PathBuf::from(local).join("ClannadRemake").join("tolk");
        std::fs::create_dir_all(&dir).ok()?;
        let module = unsafe { GetModuleHandleW(std::ptr::null()) };
        for (index, name) in FILES.iter().enumerate() {
            let id = (RESOURCE_ID + index) as *const u16;
            let resource = unsafe { FindResourceW(module, id, RCDATA as *const u16) };
            if resource.is_null() {
                return None;
            }
            let size = unsafe { SizeofResource(module, resource) } as usize;
            let handle = unsafe { LoadResource(module, resource) };
            if handle.is_null() || size == 0 {
                return None;
            }
            let data = unsafe { LockResource(handle) } as *const u8;
            if data.is_null() {
                return None;
            }
            let bytes = unsafe { std::slice::from_raw_parts(data, size) };
            let path = dir.join(name);
            if std::fs::read(&path).is_ok_and(|old| old == bytes) {
                continue;
            }
            std::fs::write(&path, bytes).ok()?;
        }
        Some(dir)
    }
}

/// Linux and Windows speech: one program per utterance, run from the worker
/// thread.
///
/// Nothing is linked in; the voice is whichever program the machine already
/// has, and a machine with none reports speech as unavailable instead of
/// failing to start. On Windows the voice is used only when Tolk cannot load.
///
/// With a screen reader running the same programs read into its voice —
/// `spd-say` hands the text to speech-dispatcher, which is what Orca listens to
/// — so the game never has to know which of the two is speaking.
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod desktop {
    use std::cell::Cell;
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    /// The program that reads the text out.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Voice {
        /// speech-dispatcher's client, which is also how Orca speaks.
        SpdSay,
        /// A plain synthesiser, for machines without speech-dispatcher.
        EspeakNg,
        /// The older name of the same synthesiser.
        Espeak,
        /// Windows' `System.Speech`, when Tolk cannot load.
        PowerShell,
    }

    impl Voice {
        /// The best voice this machine has, if it has one.
        fn find() -> Option<Self> {
            let candidates: &[Self] = if cfg!(target_os = "linux") {
                &[Self::SpdSay, Self::EspeakNg, Self::Espeak]
            } else {
                &[Self::PowerShell]
            };
            candidates.iter().copied().find(|voice| voice.present())
        }

        fn program(self) -> &'static str {
            match self {
                Self::SpdSay => "spd-say",
                Self::EspeakNg => "espeak-ng",
                Self::Espeak => "espeak",
                Self::PowerShell => "powershell",
            }
        }

        /// Whether the program can be started at all. A program that runs and
        /// rejects the argument is still a program this machine has.
        fn present(self) -> bool {
            Command::new(self.program())
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok()
        }

        /// The arguments that read `text` at `rate` and `volume`.
        fn args(self, text: &str, rate: f32, volume: f32) -> Vec<String> {
            match self {
                Self::SpdSay => vec![
                    "-r".to_string(),
                    percent(rate).to_string(),
                    "-i".to_string(),
                    percent(volume).to_string(),
                    // `--` so a line that begins with `-` is read, not parsed.
                    "--".to_string(),
                    text.to_string(),
                ],
                Self::EspeakNg | Self::Espeak => vec![
                    "-s".to_string(),
                    words_per_minute(rate).to_string(),
                    "-a".to_string(),
                    level(volume).to_string(),
                    text.to_string(),
                ],
                Self::PowerShell => vec![
                    "-NoProfile".to_string(),
                    "-NonInteractive".to_string(),
                    "-Command".to_string(),
                    script(text, rate, volume),
                ],
            }
        }

        /// What the settings page calls this voice.
        fn name(self) -> &'static str {
            match self {
                Self::SpdSay => "speech-dispatcher",
                Self::EspeakNg => "eSpeak NG",
                Self::Espeak => "eSpeak",
                Self::PowerShell => "Windows 语音",
            }
        }

        /// Whether the voice can tell when it has finished. `spd-say` and the
        /// eSpeak clients hand the line over and exit, so only PowerShell keeps
        /// a process alive for as long as it is reading.
        fn reports_speaking(self) -> bool {
            matches!(self, Self::PowerShell)
        }
    }

    /// Our rate, where 0.5 is neutral, as speech-dispatcher's -100..100.
    fn percent(rate: f32) -> i32 {
        ((rate.clamp(0.1, 1.) * 2. - 1.) * 100.).round() as i32
    }

    /// ...as words per minute, the unit `say` and eSpeak use.
    fn words_per_minute(rate: f32) -> i32 {
        (175. * rate.clamp(0.1, 1.) / 0.5).round() as i32
    }

    /// Our volume, 0..1, as eSpeak's 0..200.
    fn level(volume: f32) -> i32 {
        (volume.clamp(0., 1.) * 200.).round() as i32
    }

    /// The PowerShell that reads one line through `System.Speech`.
    fn script(text: &str, rate: f32, volume: f32) -> String {
        // A single quote ends a PowerShell literal and is escaped by doubling.
        let quoted = text.replace('\'', "''");
        let speed = ((rate.clamp(0.1, 1.) * 2. - 1.) * 10.).round() as i32;
        let loudness = (volume.clamp(0., 1.) * 100.).round() as i32;
        format!(
            "Add-Type -AssemblyName System.Speech; \
             $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $s.Rate = {speed}; $s.Volume = {loudness}; $s.Speak('{quoted}')"
        )
    }

    /// The name of a screen reader that is running, if one is. Read afresh so a
    /// reader started or stopped mid-game is noticed.
    pub(super) fn screen_reader() -> Option<String> {
        #[cfg(target_os = "windows")]
        if let Some(tolk) = super::tolk::open() {
            return tolk.reader();
        }
        if cfg!(target_os = "windows") {
            let script = "Get-Process nvda,jaws,Narrator -ErrorAction SilentlyContinue | \
                          Select-Object -First 1 -ExpandProperty Name";
            let output = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()?;
            let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return (!name.is_empty()).then_some(name);
        }
        // Orca on Linux, VoiceOver on macOS: both answer to `pgrep`.
        for (pattern, name) in [("orca", "Orca"), ("VoiceOver", "VoiceOver")] {
            let found = Command::new("pgrep")
                .args(["-x", pattern])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if found {
                return Some(name.to_string());
            }
        }
        None
    }

    /// Speaks one line at a time, and can cut the line in progress short.
    pub(super) struct Backend {
        voice: Voice,
        rate: Cell<f32>,
        volume: Cell<f32>,
        child: Mutex<Option<Child>>,
        /// Tolk, when its runtime loaded: the screen reader says the line.
        #[cfg(target_os = "windows")]
        tolk: Option<&'static super::tolk::Tolk>,
    }

    impl Backend {
        /// Opens the best voice this machine has.
        pub(super) fn open(rate: f32, volume: f32) -> Result<Self, String> {
            #[cfg(target_os = "windows")]
            let tolk = super::tolk::open();
            let voice = match Voice::find() {
                Some(voice) => voice,
                #[cfg(target_os = "windows")]
                None if tolk.is_some() => Voice::PowerShell,
                None => return Err("没有找到系统语音程序".to_string()),
            };
            Ok(Self {
                voice,
                rate: Cell::new(rate),
                volume: Cell::new(volume),
                child: Mutex::new(None),
                #[cfg(target_os = "windows")]
                tolk,
            })
        }

        /// What the voice is called, for the settings page.
        pub(super) fn name(&self) -> &'static str {
            #[cfg(target_os = "windows")]
            if self.tolk.is_some() {
                return "Tolk";
            }
            self.voice.name()
        }

        /// Whether the voice can tell when it has finished.
        pub(super) fn reports_speaking(&self) -> bool {
            #[cfg(target_os = "windows")]
            if self.tolk.is_some() {
                return true;
            }
            self.voice.reports_speaking()
        }

        /// A rate the voice picks up on the next line; a line in progress keeps
        /// the speed it started with.
        pub(super) fn set_rate(&self, rate: f32) -> Result<(), String> {
            self.rate.set(rate);
            Ok(())
        }

        /// The same, for volume.
        pub(super) fn set_volume(&self, volume: f32) -> Result<(), String> {
            self.volume.set(volume);
            Ok(())
        }

        /// Starts reading `text`, cutting off whatever is being read now.
        pub(super) fn speak(&self, text: &str, interrupt: bool) -> Result<(), String> {
            #[cfg(target_os = "windows")]
            if let Some(tolk) = self.tolk {
                tolk.output(text, interrupt);
                return Ok(());
            }
            if interrupt {
                self.stop()?;
            }
            let args = self.voice.args(text, self.rate.get(), self.volume.get());
            let child = Command::new(self.voice.program())
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("无法启动语音程序（{error}）"))?;
            if let Ok(mut slot) = self.child.lock() {
                *slot = Some(child);
            }
            Ok(())
        }

        /// Stops the line in progress.
        pub(super) fn stop(&self) -> Result<(), String> {
            #[cfg(target_os = "windows")]
            if let Some(tolk) = self.tolk {
                tolk.silence();
                return Ok(());
            }
            let Ok(mut slot) = self.child.lock() else {
                return Ok(());
            };
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            Ok(())
        }

        /// Whether the voice is still reading.
        pub(super) fn is_speaking(&self) -> Result<bool, String> {
            #[cfg(target_os = "windows")]
            if let Some(tolk) = self.tolk {
                return Ok(tolk.is_speaking());
            }
            let Ok(mut slot) = self.child.lock() else {
                return Ok(false);
            };
            let Some(child) = slot.as_mut() else {
                return Ok(false);
            };
            Ok(child
                .try_wait()
                .map(|status| status.is_none())
                .unwrap_or(false))
        }
    }
}

/// macOS speaks through its own synthesiser, inside the process.
///
/// AppKit is Objective-C and this crate carries no Objective-C toolchain of its
/// own, so `packaging/macos/speech.m` — compiled by `build.rs` — exposes one
/// `NSSpeechSynthesizer` over three C functions. Announcements and stops share
/// that one instance on the main queue, which is what lets a new line cut the
/// old one short instead of talking over it.
#[cfg(target_os = "macos")]
mod macos {
    use std::cell::Cell;
    use std::ffi::{CString, c_char};
    use std::process::{Command, Stdio};

    unsafe extern "C" {
        /// Reads `text`, cutting off the line in progress.
        fn clannad_macos_speech_speak(text: *const c_char, words_per_minute: f32, volume: f32);
        /// Stops the line in progress.
        fn clannad_macos_speech_stop();
        /// Non-zero while the synthesiser is still reading.
        fn clannad_macos_speech_speaking() -> i32;
    }

    /// The name of the screen reader that is running, if one is. Read afresh so
    /// VoiceOver switched on mid-game is noticed.
    pub(super) fn screen_reader() -> Option<String> {
        let found = Command::new("pgrep")
            .args(["-x", "VoiceOver"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        found.then(|| "VoiceOver".to_string())
    }

    /// Our rate, where 0.5 is neutral, as the synthesiser's words per minute.
    fn words_per_minute(rate: f32) -> f32 {
        (350. * rate.clamp(0.1, 1.)).clamp(80., 700.)
    }

    /// Speaks one line at a time through the system synthesiser.
    pub(super) struct Backend {
        rate: Cell<f32>,
        volume: Cell<f32>,
    }

    impl Backend {
        pub(super) fn open(rate: f32, volume: f32) -> Result<Self, String> {
            Ok(Self {
                rate: Cell::new(rate),
                volume: Cell::new(volume),
            })
        }

        /// What the settings page calls this voice.
        pub(super) fn name(&self) -> &'static str {
            "macOS 语音"
        }

        /// Whether the voice can tell when it has finished.
        pub(super) fn reports_speaking(&self) -> bool {
            true
        }

        /// A rate the synthesiser picks up on the next line; a line in progress
        /// keeps the speed it started with.
        pub(super) fn set_rate(&self, rate: f32) -> Result<(), String> {
            self.rate.set(rate);
            Ok(())
        }

        /// The same, for volume.
        pub(super) fn set_volume(&self, volume: f32) -> Result<(), String> {
            self.volume.set(volume);
            Ok(())
        }

        /// Starts reading `text`, cutting off whatever is being read now.
        pub(super) fn speak(&self, text: &str, interrupt: bool) -> Result<(), String> {
            if interrupt {
                self.stop()?;
            }
            let text = CString::new(text).map_err(|error| error.to_string())?;
            // SAFETY: the pointer is a NUL-terminated string that outlives the
            // call, and the bridge copies it before it returns.
            unsafe {
                clannad_macos_speech_speak(
                    text.as_ptr(),
                    words_per_minute(self.rate.get()),
                    self.volume.get(),
                );
            }
            Ok(())
        }

        /// Stops the line in progress.
        pub(super) fn stop(&self) -> Result<(), String> {
            // SAFETY: the bridge only touches the process's own synthesiser.
            unsafe { clannad_macos_speech_stop() };
            Ok(())
        }

        /// Whether the voice is still reading.
        pub(super) fn is_speaking(&self) -> Result<bool, String> {
            // SAFETY: the same, read on the main queue.
            Ok(unsafe { clannad_macos_speech_speaking() } != 0)
        }
    }
}

/// What the desktop platforms speak through: a program on Linux and Windows,
/// the process's own synthesiser on macOS.
#[cfg(any(target_os = "linux", target_os = "windows"))]
type Platform = desktop::Backend;
#[cfg(target_os = "macos")]
type Platform = macos::Backend;

/// The name of a screen reader that is running, if one is. Asked afresh every
/// time, so a reader started or stopped mid-game is noticed.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn running_screen_reader() -> Option<String> {
    desktop::screen_reader()
}
#[cfg(target_os = "macos")]
fn running_screen_reader() -> Option<String> {
    macos::screen_reader()
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
struct Engine {
    backend: Platform,
    name: String,
    screen_reader: bool,
    reader: Option<String>,
    reports_speaking: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
impl Engine {
    fn open() -> Result<Self, String> {
        let backend = Platform::open(0.5, 1.)?;
        let reader = running_screen_reader();
        Ok(Self {
            name: backend.name().to_string(),
            screen_reader: reader.is_some(),
            reports_speaking: backend.reports_speaking(),
            backend,
            reader,
        })
    }

    /// Whether the voice is still reading. A voice that cannot answer falls
    /// back to the estimated end of the utterance.
    fn speaking(&self, deadline: Option<Instant>) -> bool {
        if self.reports_speaking {
            if let Ok(speaking) = self.backend.is_speaking() {
                return speaking;
            }
        }
        deadline.is_some_and(|deadline| Instant::now() < deadline)
    }

    /// A screen reader can be started or stopped while the game runs, so the
    /// next line goes to whichever the machine has now.
    fn stale(&self) -> bool {
        running_screen_reader() != self.reader
    }
}

/// Android speaks through the game's own bridge: the platform text-to-speech
/// engine, or a running screen reader, choosing between them the way CPyMO's
/// Android backend does. Nothing is loaded at run time, and both paths work on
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
            // platform engine speaks. This is the choice CPyMO's Android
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
    target_os = "windows",
    target_os = "android",
    target_os = "ios"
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
    target_os = "windows",
    target_os = "android",
    target_os = "ios"
)))]
struct Quiet;

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "windows",
    target_os = "android",
    target_os = "ios"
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
    target_os = "windows",
    target_os = "android",
    target_os = "ios"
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
