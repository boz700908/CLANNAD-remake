//! Native counterpart of the approved bookmark-card preview.
use super::native_input;
use crate::{
    audio::setup::{self, Event, Job, LABELS, Progress, Verified},
    render::{Frame, Rect, TITLE_BACKGROUND_TEXTURE, TextStyle},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use winit::keyboard::{Key, ModifiersState, NamedKey};

const PATH_LABEL: &str = "原版游戏位置";
const INPUT: Rect = [298., 220., 575., 56.];
const ACCENT: [u8; 4] = [56, 98, 73, 255];
const INK: [u8; 4] = [45, 66, 55, 255];
const MUTED: [u8; 4] = [104, 118, 107, 255];
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    Input,
    Choose,
    Auto,
    Import,
    Help,
    Details,
    Quit,
    Check,
    Cancel,
    Candidate(usize),
    Status,
    Text(u64),
}

const FOCUS: [Control; 9] = [
    Control::Input,
    Control::Choose,
    Control::Auto,
    Control::Import,
    Control::Status,
    Control::Help,
    Control::Details,
    Control::Quit,
    Control::Check,
];
const CARD_HEIGHT: f32 = 452.;

pub struct State {
    touch_gestures: clannad_remake::accessibility::gesture::Gestures,
    touch_explored: Option<Control>,
    speech: clannad_remake::accessibility::Output,
    spoken_focus: Option<Control>,
    accessible_focus: Option<Control>,
    spoken_status: String,
    spoken_stage: String,
    progress_spoken_at: Option<Instant>,
    page_text: Vec<(u64, String, Rect)>,
    control_names: Vec<(Control, String)>,
    disabled_controls: Vec<Control>,
    spoken_name: String,
    page_notice: String,
    notice_pending: bool,
    feedback: Option<u8>,
    path: String,
    focus: usize,
    window_focused: bool,
    modifiers: ModifiersState,
    pointer: (f32, f32),
    pressed: Option<Control>,
    buttons: Vec<(Control, Rect)>,
    window: Option<std::sync::Arc<winit::window::Window>>,
    help: bool,
    help_amount: f32,
    details: bool,
    scroll: f32,
    started: Instant,
    tick: Instant,
    progress: Progress,
    interactive_check: bool,
    opening_notice_until: Option<Instant>,
    silent: bool,
    busy: bool,
    searching: bool,
    worker: Option<Job>,
    picker: Option<Job>,
    input: Option<native_input::Job>,
    config: PathBuf,
    force: bool,
    import_audio: bool,
    previous_import: Option<PathBuf>,
    candidates: Vec<PathBuf>,
    candidate_scroll: usize,
    pub warning: Option<String>,
}
impl State {
    pub fn recover(config: PathBuf, force: bool, error: String) -> Self {
        let mut state = Self::new(config, None, force, true);
        state.force = force;
        state.progress.message = "原版资源已失效，剧情已暂停，请重新检查或选择目录。".into();
        state.progress.errors.push(error);
        state
    }
    pub fn new(config: PathBuf, directory: Option<PathBuf>, force: bool, show: bool) -> Self {
        let (saved, warning) = match setup::remembered(&config) {
            Ok(path) => (path, None),
            Err(e) => (None, Some(format!("原版位置记录无法读取：{e}"))),
        };
        let resume =
            !show && directory.is_none() && saved.as_ref().is_some_and(|s| s.import_requested);
        let directory = directory.or_else(|| {
            let selected = saved.map(|s| s.original_directory);
            if resume && selected.as_ref().is_some_and(|p| !p.is_dir()) {
                setup::startup_directory(None).or(selected)
            } else {
                setup::startup_directory(selected)
            }
        });
        let previous_import = if resume {
            setup::startup_directory(None).filter(|p| Some(p) != directory.as_ref())
        } else {
            None
        };
        let path = directory
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut state = Self {
            touch_gestures: Default::default(),
            touch_explored: None,
            speech: if cfg!(test) {
                clannad_remake::accessibility::Output::silent()
            } else {
                Default::default()
            },
            spoken_focus: None,
            accessible_focus: None,
            spoken_status: String::new(),
            spoken_stage: String::new(),
            progress_spoken_at: None,
            page_text: Vec::new(),
            control_names: Vec::new(),
            disabled_controls: Vec::new(),
            spoken_name: String::new(),
            page_notice: String::new(),
            notice_pending: true,
            feedback: None,
            path,
            focus: 0,
            window_focused: true,
            modifiers: ModifiersState::empty(),
            pointer: (-1., -1.),
            pressed: None,
            buttons: Vec::new(),
            window: None,
            help: false,
            help_amount: 0.,
            details: false,
            scroll: 0.,
            started: Instant::now(),
            tick: Instant::now(),
            progress: Progress::default(),
            interactive_check: false,
            opening_notice_until: None,
            silent: false,
            busy: false,
            searching: false,
            worker: None,
            picker: None,
            input: None,
            config,
            force: force || show,
            import_audio: resume,
            previous_import,
            candidates: Vec::new(),
            candidate_scroll: 0,
            warning,
        };
        if show {
            setup::clean_interrupted_import();
        } else {
            state.start(directory, false);
        }
        state
    }
    fn start(&mut self, root: Option<PathBuf>, interactive: bool) {
        self.interactive_check = interactive;
        self.opening_notice_until = None;
        self.silent = !interactive && root.is_some() && !self.force && !self.import_audio;
        self.worker = Some(if self.silent {
            setup::startup_check(root, self.force, self.import_audio, &self.config)
        } else {
            setup::check(root, self.force, self.import_audio, Some(&self.config))
        });
        self.busy = true;
        self.searching = false;
        self.progress = Progress {
            message: "正在检查音频资源…".into(),
            ..Default::default()
        };
        self.details = false;
        self.candidates.clear();
        self.scroll = 0.;
    }
    fn changed(&mut self) {
        self.previous_import = None;
        self.worker = None;
        self.busy = false;
        self.searching = false;
        self.progress = Progress::default();
        self.details = false;
        self.candidates.clear();
    }
    pub(crate) fn selected_directory(&self) -> Option<&std::path::Path> {
        (!self.path.is_empty()).then(|| std::path::Path::new(&self.path))
    }

    pub fn check_path(&mut self) {
        match setup::normalize_path(&self.path) {
            Ok(root) => {
                self.path = root.to_string_lossy().into_owned();
                self.start(Some(root), true);
            }
            Err(error) => {
                self.progress.message = error;
                self.progress.errors.clear();
            }
        }
    }
    pub fn set_window(&mut self, window: std::sync::Arc<winit::window::Window>) {
        self.window = Some(window);
    }
    pub fn silent(&self) -> bool {
        self.silent && self.busy
    }
    pub fn checking(&self) -> bool {
        self.busy
    }
    pub fn failed(&self) -> bool {
        !self.busy && !self.progress.errors.is_empty()
    }
    pub fn set_input(&mut self, value: String) {
        self.input = None;
        self.path = value;
        self.changed();
    }
    pub fn poll(&mut self) -> Option<Verified> {
        if let Some(job) = &mut self.input {
            let Some(result) = job.poll() else {
                return None;
            };
            self.input = None;
            match result {
                Ok(Some(value)) => self.set_input(value),
                Ok(None) => {}
                Err(error) => self.progress.message = error,
            }
            self.spoken_focus = None;
            self.pressed = None;
            self.modifiers = ModifiersState::empty();
            self.tick = Instant::now();
            return None;
        }
        let dt = self.tick.elapsed().as_secs_f32().min(0.1);
        self.tick = Instant::now();
        let target = if self.help { 1. } else { 0. };
        self.help_amount += (target - self.help_amount).clamp(-dt / 0.24, dt / 0.24);
        // Keep the result readable on manual import only. Leave Finished queued
        // so changing the directory or cancelling still discards the old job.
        if self.progress.opening_failed
            && self
                .opening_notice_until
                .is_some_and(|until| self.tick < until)
        {
            return None;
        }
        while let Some(worker) = &self.worker {
            let event = match worker.receiver.try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.busy = false;
                    self.searching = false;
                    self.silent = false;
                    self.progress = Progress {
                        message: "资源检查已中断，请重试。".into(),
                        ..Default::default()
                    };
                    break;
                }
            };
            match event {
                Event::Progress(progress) => {
                    self.silent = false;
                    self.progress = progress;
                    if self.interactive_check
                        && self.progress.opening_failed
                        && self.progress.errors.is_empty()
                        && self.opening_notice_until.is_none()
                    {
                        self.progress.message = "片头将静音播放，不影响进入游戏。".into();
                        self.opening_notice_until = Some(self.tick + Duration::from_secs(2));
                        return None;
                    }
                }
                Event::Finished(result) => {
                    self.worker = None;
                    self.busy = false;
                    match result {
                        Ok(verified) => {
                            if let Some(root) = &verified.root {
                                if let Err(error) =
                                    setup::remember(&self.config, root, verified.will_import())
                                {
                                    self.warning = Some(format!(
                                        "本次可正常使用，但原版位置未能保存：{error}"
                                    ));
                                }
                            }
                            self.progress.message = "原版资源核验通过，正在进入游戏。".into();
                            self.accessible_tick();
                            return Some(verified);
                        }
                        Err(progress) => {
                            if let Some(previous) = self.previous_import.take() {
                                self.set_input(previous.to_string_lossy().into_owned());
                                self.import_audio = false;
                                self.start(Some(previous), false);
                                continue;
                            }
                            self.progress = progress;
                            self.scroll = 0.;
                        }
                    }
                }
                Event::Found(result) => {
                    self.worker = None;
                    self.busy = false;
                    self.searching = false;
                    match result {
                        Ok(mut paths) if paths.len() == 1 => {
                            let root = paths.remove(0);
                            self.set_input(root.to_string_lossy().into_owned());
                            self.start(Some(root), true);
                        }
                        Ok(paths) if paths.is_empty() => {
                            self.progress.message =
                                "未在 Steam 安装记录中找到《CLANNAD》，请手动指定目录。".into()
                        }
                        Ok(paths) => {
                            self.candidates = paths;
                            self.candidate_scroll = 0;
                            self.progress.message = "找到多个安装位置，请选择要使用的一份。".into();
                        }
                        Err(error) => {
                            self.progress.message =
                                format!("自动查找未完成：{error} 请手动选择目录。")
                        }
                    }
                }
                Event::Picked(_) => {}
            }
        }
        if let Some(result) = self.picker.as_ref().and_then(Job::directory_result) {
            self.picker = None;
            match result {
                Ok(Some(root)) => {
                    self.set_input(root.to_string_lossy().into_owned());
                    self.start(Some(root), true);
                }
                Ok(None) => {}
                Err(error) => self.progress.message = error,
            }
        }
        None
    }
    pub fn focused(&mut self, focused: bool) {
        if !focused {
            self.cancel_pointer_input();
            self.speech.clear();
            self.spoken_focus = None;
        }
        self.window_focused = focused;
        if !focused {
            self.modifiers = ModifiersState::empty();
        }
    }
    pub fn take_speech(&mut self) -> (clannad_remake::accessibility::Output, Instant) {
        (
            std::mem::replace(
                &mut self.speech,
                clannad_remake::accessibility::Output::silent(),
            ),
            self.started,
        )
    }
    pub fn modifiers(&mut self, modifiers: ModifiersState) {
        self.modifiers = modifiers;
    }
    // The OS dialog owns text input; the game has no inline IME target.
    pub fn text_rect(&self) -> Option<Rect> {
        None
    }
    pub(crate) fn native_window_open(&self) -> bool {
        self.input.is_some() || self.picker.is_some()
    }
    fn open_path_editor(&mut self) {
        self.cancel_pointer_input();
        let dialog =
            native_input::Dialog::text("输入原版游戏位置", PATH_LABEL, self.path.clone(), 4096);
        #[cfg(test)]
        let request: Result<native_input::Job, String> = Ok(native_input::enqueue(dialog));
        #[cfg(not(test))]
        let request = native_input::open(dialog);
        match request {
            Ok(job) => {
                self.input = Some(job);
                self.speech.clear();
                self.pressed = None;
                self.modifiers = ModifiersState::empty();
            }
            Err(error) => self.progress.message = error,
        }
    }
    pub fn pointer(&mut self, point: (f32, f32)) {
        if self.native_window_open() {
            return;
        }
        self.pointer = point;
    }
    fn hit(&self) -> Option<Control> {
        self.buttons
            .iter()
            .rev()
            .find(|(_, r)| contains(*r, self.pointer))
            .map(|(c, _)| *c)
    }
    pub fn input_hover(&self) -> bool {
        self.hit() == Some(Control::Input)
    }
    pub fn button_hover(&self) -> bool {
        self.hit().is_some()
    }
    pub fn mouse_down(&mut self) {
        if self.native_window_open() {
            return;
        }
        self.pressed = self.hit();
    }
    pub fn mouse_up(&mut self) -> bool {
        if self.native_window_open() {
            return false;
        }
        let hit = self.hit();
        if self.pressed.take() != hit {
            return false;
        }
        if let Some(control) = hit {
            self.accessible_focus = Some(control);
            self.spoken_focus = None;
            return self.activate(control);
        }
        false
    }
    fn activate(&mut self, control: Control) -> bool {
        if self.native_window_open() {
            return false;
        }
        if cfg!(feature = "accessibility") {
            self.feedback = Some(if self.disabled_controls.contains(&control) {
                1
            } else if matches!(control, Control::Text(_) | Control::Status) {
                2
            } else {
                0
            });
        }

        if self.disabled_controls.contains(&control) {
            return false;
        }

        match control {
            Control::Input => {
                self.focus = 0;
                self.open_path_editor();
            }
            Control::Choose => {
                if self.picker.is_none() {
                    if self.busy {
                        self.worker = None;
                        self.busy = false;
                        self.searching = false;
                        self.progress = Progress {
                            message: "检查已取消。".into(),
                            ..Default::default()
                        };
                    }
                    self.cancel_pointer_input();
                    self.speech.clear();
                    self.picker = Some(setup::choose_directory(
                        setup::normalize_path(&self.path).ok(),
                        self.window.clone(),
                    ));
                }
            }
            Control::Auto => {
                self.worker = Some(setup::find_steam());
                self.busy = true;
                self.searching = true;
                self.details = false;
                self.candidates.clear();
                self.progress = Progress {
                    message: "正在查找 Steam 安装位置…".into(),
                    ..Default::default()
                };
            }
            Control::Import if !self.busy => {
                self.focus = FOCUS
                    .iter()
                    .position(|item| *item == Control::Import)
                    .unwrap();
                self.import_audio = !self.import_audio;
            }
            Control::Status | Control::Text(_) => {}
            Control::Help => self.help = !self.help,
            Control::Details => {
                self.details = !self.details;
                self.scroll = 0.;
            }
            Control::Quit => {
                self.worker = None;
                self.picker = None;
                return true;
            }
            Control::Check if !self.busy => self.check_path(),
            Control::Cancel => {
                self.worker = None;
                self.busy = false;
                self.searching = false;
                self.progress = Progress {
                    message: "检查已取消。".into(),
                    ..Default::default()
                };
            }
            Control::Candidate(index) => {
                if let Some(root) = self.candidates.get(index).cloned() {
                    self.set_input(root.to_string_lossy().into_owned());
                    self.start(Some(root), true);
                }
            }
            _ => {}
        }
        false
    }
    pub fn key(&mut self, key: &Key) -> bool {
        if self.native_window_open() {
            return false;
        }
        if let Some(result) = self.accessible_key(key) {
            return result;
        }
        if matches!(key, Key::Named(NamedKey::Tab)) {
            self.focus = (self.focus
                + if self.modifiers.shift_key() {
                    FOCUS.len() - 1
                } else {
                    1
                })
                % FOCUS.len();
        } else if matches!(key, Key::Named(NamedKey::Escape)) && self.busy {
            return self.activate(Control::Cancel);
        } else if matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
            let control = match FOCUS[self.focus] {
                Control::Check if self.busy => Control::Cancel,
                control => control,
            };
            return self.activate(control);
        }
        false
    }
    fn accessible_name(&self, control: Control) -> String {
        if self.disabled_controls.contains(&control) {
            if let Some((_, label)) = self.control_names.iter().find(|(item, _)| *item == control) {
                return format!("{label}，不可用");
            }
        }

        if let Control::Text(id) = control {
            return self
                .page_text
                .iter()
                .find(|(key, _, _)| *key == id)
                .map(|(_, text, _)| text.clone())
                .unwrap_or_default();
        }
        if let Some((_, label)) = self.control_names.iter().find(|(item, _)| *item == control) {
            return if control == Control::Import {
                format!(
                    "{label}，{}",
                    if self.import_audio {
                        "开启"
                    } else {
                        "关闭"
                    }
                )
            } else {
                label.clone()
            };
        }
        match control {
            Control::Input => format!(
                "{PATH_LABEL}，{}",
                if self.path.is_empty() {
                    "未填写"
                } else {
                    &self.path
                }
            ),
            Control::Choose => "选择文件夹".into(),
            Control::Auto => "自动查找 Steam 安装位置".into(),
            Control::Import => format!(
                "游戏资源加速，{}",
                if self.import_audio {
                    "开启"
                } else {
                    "关闭"
                }
            ),
            Control::Help => if self.help {
                "收起目录查找帮助"
            } else {
                "目录查找帮助"
            }
            .into(),
            Control::Details => format!(
                "{}，{}项问题",
                if self.details {
                    "收起检测详情"
                } else {
                    "查看检测详情"
                },
                self.progress.errors.len()
            ),
            Control::Quit => "退出游戏".into(),
            Control::Check => "检查目录".into(),
            Control::Cancel => "取消检查".into(),
            Control::Candidate(index) => self
                .candidates
                .get(index)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Control::Status => self.progress_description(),
            Control::Text(_) => String::new(),
        }
    }
    fn progress_row(&self, index: usize) -> String {
        if index == 3 && self.progress.opening_failed {
            return "解析失败".into();
        }
        let done = self.progress.done[index];
        let total = self.progress.total[index];
        if total > 0 && done == total {
            "通过".into()
        } else if self.progress.active == Some(index) && self.busy {
            format!("正在检查 {done}/{total}")
        } else if !self.busy && total > done {
            format!("尚缺 {} 项", total - done)
        } else {
            "等待检查".into()
        }
    }
    fn progress_description(&self) -> String {
        let mut parts = vec![self.progress.message.clone()];
        if self.directory_check_total() > 0 {
            for (i, label) in LABELS.iter().enumerate() {
                parts.push(format!("{label}，{}", self.progress_row(i)));
            }
        }
        if !self.progress.errors.is_empty() {
            parts.push(format!(
                "{}项问题。{}",
                self.progress.errors.len(),
                self.progress.errors.join("。")
            ));
        }
        if let Some(warning) = &self.warning {
            parts.push(warning.clone());
        }
        parts.join("。")
    }
    fn accessible_tick(&mut self) {
        if !cfg!(feature = "accessibility") || !self.window_focused || self.native_window_open() {
            return;
        }
        let now = self.started.elapsed().as_millis() as u64;
        self.speech.tick(now);
        if self.speech.take_failure() {
            self.warning = Some("无障碍朗读不可用，请检查读屏或系统语音服务。".into());
        }
        let current = self.accessible_focus.unwrap_or(FOCUS[self.focus]);
        let name = self.accessible_name(current);
        if self.spoken_focus != Some(current)
            || (current != Control::Status && self.spoken_name != name)
            || (self.notice_pending && !self.page_notice.is_empty())
        {
            self.spoken_name = name.clone();
            if current == Control::Status {
                self.spoken_status = name.clone();
            }
            let name = if !self.page_notice.is_empty() && std::mem::take(&mut self.notice_pending) {
                format!("{}，{name}", self.page_notice)
            } else {
                name
            };
            self.speech.answer(name, now);
            self.spoken_focus = Some(current);
        }
        let description = self.progress_description();
        let stage = format!(
            "{:?}/{:?}/{}/{}",
            self.progress.active,
            std::array::from_fn::<_, 4, _>(
                |i| self.progress.total[i] > 0 && self.progress.done[i] == self.progress.total[i]
            ),
            self.busy,
            self.progress.errors.join("。")
        );
        if !self.progress.message.is_empty()
            && self.spoken_status != description
            && (self.spoken_stage != stage
                || self
                    .progress_spoken_at
                    .is_none_or(|at| at.elapsed().as_millis() >= 1500))
        {
            self.spoken_status = description.clone();
            self.spoken_stage = stage;
            self.progress_spoken_at = Some(Instant::now());
            self.speech.automatic(description, now);
        }
    }
    pub(crate) fn cancel_pointer_input(&mut self) {
        self.pressed = None;
        self.touch_gestures.cancel();
        self.touch_explored = None;
    }
    pub(crate) fn accessibility_touch(
        &mut self,
        id: u64,
        phase: clannad_remake::accessibility::gesture::Phase,
        x: f32,
        y: f32,
    ) -> bool {
        let now = self.started.elapsed().as_millis() as u64;
        self.accessibility_touch_at(id, phase, x, y, now)
    }
    fn accessibility_touch_at(
        &mut self,
        id: u64,
        phase: clannad_remake::accessibility::gesture::Phase,
        x: f32,
        y: f32,
        now: u64,
    ) -> bool {
        if !cfg!(feature = "accessibility") || !self.window_focused || self.native_window_open() {
            self.touch_gestures.cancel();
            self.touch_explored = None;
            return false;
        }
        if matches!(phase, clannad_remake::accessibility::gesture::Phase::Start) {
            self.touch_explored = None;
        }
        let actions = self.touch_gestures.update(id, phase, x, y, now);
        self.accessibility_touch_actions(actions)
    }
    pub(crate) fn accessibility_touch_tick(&mut self) -> bool {
        let now = self.started.elapsed().as_millis() as u64;
        self.accessibility_touch_tick_at(now)
    }
    fn accessibility_touch_tick_at(&mut self, now: u64) -> bool {
        if !cfg!(feature = "accessibility") || !self.window_focused || self.native_window_open() {
            self.touch_gestures.cancel();
            self.touch_explored = None;
            return false;
        }
        let actions = self.touch_gestures.tick(now);
        self.accessibility_touch_actions(actions)
    }
    fn accessibility_touch_actions(
        &mut self,
        actions: Vec<clannad_remake::accessibility::gesture::Action>,
    ) -> bool {
        use clannad_remake::accessibility::gesture::Action as G;
        for action in actions {
            let key = match action {
                G::Up => Some(NamedKey::ArrowUp),
                G::Down => Some(NamedKey::ArrowDown),
                G::Confirm => Some(NamedKey::Enter),
                G::Cancel => {
                    self.feedback = Some(1);
                    Some(NamedKey::Escape)
                }
                G::Explore(x, y) => {
                    // The drawn controls already own label merging and disabled state.
                    let controls = self.accessible_controls();
                    if let Some(control) = self
                        .buttons
                        .iter()
                        .rev()
                        .find(|(control, rect)| {
                            controls.contains(control) && contains(*rect, (x, y))
                        })
                        .map(|(control, _)| *control)
                    {
                        if self.touch_explored != Some(control) {
                            self.touch_explored = Some(control);
                            if self.accessible_focus != Some(control) {
                                self.feedback = Some(2);
                            }
                            self.spoken_focus = None;
                            self.accessible_focus = Some(control);
                            if let Some(index) = FOCUS.iter().position(|item| *item == control) {
                                self.focus = index;
                            }
                            self.accessible_tick();
                        }
                    }
                    None
                }
                _ => {
                    self.feedback = Some(1);
                    None
                }
            };
            if let Some(key) = key {
                if self.key(&Key::Named(key)) {
                    return true;
                }
            }
        }
        false
    }

    pub fn take_accessibility_feedback(&mut self) -> Option<u8> {
        self.feedback.take()
    }
    fn accessible_controls(&self) -> Vec<Control> {
        // The rendered buttons own geometry and availability. A candidate list
        // is one scrolling block whose internal order comes from its model.
        let mut blocks: Vec<(Rect, Vec<Control>)> = Vec::new();
        let mut candidates = None;
        for &(control, rect) in &self.buttons {
            if matches!(control, Control::Candidate(_)) {
                if candidates.is_none() {
                    candidates = Some(rect);
                }
                continue;
            }
            if let Control::Text(id) = control {
                let Some((_, value, _)) = self.page_text.iter().find(|(key, _, _)| *key == id)
                else {
                    continue;
                };
                if !value.chars().any(char::is_alphanumeric)
                    || (!self.page_notice.is_empty() && self.page_notice.contains(value))
                {
                    continue;
                }
                let center = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
                if self.buttons.iter().any(|(other, area)| {
                    if matches!(other, Control::Text(_) | Control::Candidate(_)) {
                        return false;
                    }
                    contains(*area, center)
                        && (*other == Control::Status
                            || self
                                .control_names
                                .iter()
                                .any(|(owner, label)| owner == other && label.contains(value)))
                }) {
                    continue;
                }
            }
            if rect[2] > 0.
                && rect[3] > 0.
                && !blocks.iter().any(|(_, list)| list.contains(&control))
            {
                blocks.push((rect, vec![control]));
            }
        }
        if let Some(rect) = candidates {
            blocks.push((
                rect,
                (0..self.candidates.len()).map(Control::Candidate).collect(),
            ));
        }
        blocks.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]).then(a.0[0].total_cmp(&b.0[0])));
        let mut row = 0;
        while row < blocks.len() {
            let end = (row + 1..blocks.len())
                .find(|&i| blocks[i].0[1] - blocks[row].0[1] > 18.)
                .unwrap_or(blocks.len());
            blocks[row..end].sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
            row = end;
        }
        blocks
            .into_iter()
            .flat_map(|(_, controls)| controls)
            .collect()
    }
    fn accessible_key(&mut self, key: &Key) -> Option<bool> {
        if !cfg!(feature = "accessibility") {
            return None;
        }
        let current = self.accessible_focus.unwrap_or(FOCUS[self.focus]);
        let delta = match key {
            Key::Named(NamedKey::Tab) => Some(if self.modifiers.shift_key() { -1 } else { 1 }),
            Key::Named(NamedKey::ArrowUp) => Some(-1),
            Key::Named(NamedKey::ArrowDown) => Some(1),
            _ => None,
        };
        if let Some(delta) = delta {
            let controls = self.accessible_controls();
            if controls.is_empty() {
                return Some(false);
            }
            let at = controls.iter().position(|c| *c == current).unwrap_or(0);
            let next = controls[(at as i32 + delta).rem_euclid(controls.len() as i32) as usize];
            self.feedback = Some(if next == current { 1 } else { 2 });
            self.accessible_focus = Some(next);
            if let Control::Candidate(index) = next {
                if index < self.candidate_scroll {
                    self.candidate_scroll = index;
                } else if index >= self.candidate_scroll + 4 {
                    self.candidate_scroll = index.saturating_sub(3);
                }
            }
            if let Some(index) = FOCUS.iter().position(|c| *c == next) {
                self.focus = index;
            }
            if let Some((_, rect)) = self.buttons.iter().find(|(c, _)| *c == next) {
                if rect[1] < 80. {
                    self.scroll = (self.scroll + rect[1] - 80.).max(0.);
                } else if rect[1] + rect[3] > 680. {
                    self.scroll = (self.scroll + rect[1] + rect[3] - 680.).min(self.max_scroll());
                }
            }
            self.accessible_tick();
            return Some(false);
        }
        if matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
            let result = self.activate(current);
            self.spoken_focus = None;
            self.accessible_tick();
            return Some(result);
        }
        None
    }
    pub fn wheel(&mut self, delta: f32) {
        if self.native_window_open() {
            return;
        }
        if !self.candidates.is_empty() {
            self.candidate_scroll = (self.candidate_scroll as i32 - delta.signum() as i32)
                .clamp(0, self.candidates.len().saturating_sub(4) as i32)
                as usize;
        } else {
            self.scroll = (self.scroll - delta * 30.).clamp(0., self.max_scroll());
        }
    }
    fn directory_check_total(&self) -> usize {
        if self.path.is_empty() {
            return 0;
        }
        self.progress.total.iter().sum()
    }
    fn feedback_height(&self) -> f32 {
        if self.directory_check_total() > 0 {
            174.
        } else if !self.progress.message.is_empty() {
            48.
        } else {
            0.
        }
    }
    fn extra_height(&self) -> f32 {
        let details_button = if self.progress.errors.is_empty() {
            0.
        } else {
            34.
        };
        let candidates = self.candidates.len().min(4) as f32 * 34.;
        let help = if self.busy {
            0.
        } else {
            self.help_amount * 218.
        };
        let details = if self.details {
            self.progress.errors.len().min(128) as f32 * 42. + 12.
        } else {
            0.
        };
        self.feedback_height() + details_button + candidates + help + details
    }
    fn max_scroll(&self) -> f32 {
        (64. + CARD_HEIGHT + self.extra_height() - 690.).max(0.)
    }
    pub fn frame(&mut self, hd: bool, title: Option<Frame>) -> Frame {
        let frame = self.visual_frame(hd, title);
        self.accessible_tick();
        frame
    }
    fn visual_frame(&mut self, hd: bool, title: Option<Frame>) -> Frame {
        self.scroll = self.scroll.min(self.max_scroll());
        let offset = self.scroll;
        let y = 64. - offset;
        let height = CARD_HEIGHT + self.extra_height();
        let mut frame = title.unwrap_or_else(|| {
            let mut background = Frame {
                hd_art: hd,
                ..Frame::default()
            };
            background.image([0., 0., 1280., 720.], TITLE_BACKGROUND_TEXTURE, 1.);
            background
        });
        paper_card(&mut frame, y, height);
        text(
            &mut frame,
            "audio-setup-heading",
            "请选择原版游戏安装目录",
            [298., y + 31., 710., 47.],
            29.,
            INK,
            true,
        );
        frame.text(
            "audio-setup-intro",
            "请选择含 dat、g00、mov、bgm、koe 和 wav 的原版目录，用于读取文本、图片、影片与音频。",
            [298., y + 86., 712., 30.],
            16.,
            MUTED,
        );
        self.buttons.clear();
        self.control_names.clear();
        self.disabled_controls.clear();
        frame.text(
            "audio-setup-label",
            PATH_LABEL,
            [298., y + 127., 180., 27.],
            14.,
            INK,
        );
        self.button(
            &mut frame,
            Control::Auto,
            [929., y + 122., 82., 30.],
            "自动查找",
            false,
            !self.busy,
        );
        let input = [INPUT[0], INPUT[1] - offset, INPUT[2], INPUT[3]];
        frame.rect([298., y + 156., 714., 56.], [0.973, 0.980, 0.965, 1.]);
        outline(
            &mut frame,
            [298., y + 156., 714., 56.],
            if self.focus == 0 {
                ACCENT
            } else {
                [205, 217, 202, 255]
            },
        );
        self.buttons.push((Control::Input, input));
        self.draw_input(&mut frame, input);
        frame.rect([873., y + 157., 138., 54.], [0.937, 0.957, 0.922, 1.]);
        self.button(
            &mut frame,
            Control::Choose,
            [873., y + 156., 139., 56.],
            "选择文件夹",
            false,
            self.picker.is_none(),
        );
        let toggle = [298., y + 223., 140., 31.];
        let square = [300., y + 231., 16., 16.];
        if !self.busy {
            self.buttons.push((Control::Import, toggle));
            if FOCUS[self.focus] == Control::Import {
                outline(&mut frame, toggle, ACCENT);
            }
        }
        outline(&mut frame, square, ACCENT);
        if self.import_audio {
            frame.rect(square, [0.22, 0.38, 0.29, 1.]);
            for (x, dy, length, angle) in [(303., 9., 5., 0.78), (306., 11., 10., -0.86)] {
                let cy = square[1] + dy;
                frame.rect([x, cy - 1., length, 2.], [1.; 4]);
                let stroke = frame.quads.last_mut().unwrap();
                stroke.rotation = angle;
                stroke.pivot = [x, cy];
            }
        }
        text(
            &mut frame,
            "audio-setup-import",
            "游戏资源加速",
            [327., y + 226., 180., 27.],
            16.,
            INK,
            false,
        );
        frame.text(
            "audio-setup-import-description",
            "默认从原版目录读取资源。勾选后，进入游戏时会在后台将remake必要的资源复制到remake目录。",
            [298., y + 260., 714., 24.],
            14.,
            MUTED,
        );
        frame.text(
            "audio-setup-import-space",
            "导入会额外占用磁盘空间。不勾选也能正常游戏。",
            [298., y + 283., 714., 24.],
            14.,
            MUTED,
        );
        let mut section_y = y + 324.;
        if !self.progress.message.is_empty() {
            frame.text(
                "audio-setup-status",
                &self.progress.message,
                [298., section_y, 714., 45.],
                15.,
                if self.progress.errors.is_empty() {
                    INK
                } else {
                    [128, 85, 46, 255]
                },
            );
        }
        let total = self.directory_check_total();
        if total > 0 {
            let done: usize = self.progress.done.iter().sum();
            frame.rect([298., section_y + 49., 714., 3.], [0.88, 0.92, 0.87, 1.]);
            frame.rect(
                [298., section_y + 49., 714. * done as f32 / total as f32, 3.],
                [0.25, 0.47, 0.34, 1.],
            );
            for (index, label) in LABELS.iter().enumerate() {
                let row = section_y + 60. + index as f32 * 22.;
                frame.text(
                    format!("audio-setup-group-{index}"),
                    *label,
                    [298., row, 220., 24.],
                    14.,
                    MUTED,
                );
                let opening_failed = index == 3 && self.progress.opening_failed;
                let value = self.progress_row(index);
                text(
                    &mut frame,
                    &format!("audio-setup-result-{index}"),
                    &value,
                    [722., row, 290., 24.],
                    14.,
                    if opening_failed {
                        [128, 85, 46, 255]
                    } else {
                        MUTED
                    },
                    false,
                );
                frame.text.last_mut().unwrap().style.right_aligned = true;
            }
        }
        if cfg!(feature = "accessibility") && !self.progress.message.is_empty() {
            self.buttons.push((
                Control::Status,
                [298., section_y, 714., self.feedback_height().max(45.)],
            ));
        }
        section_y += self.feedback_height();
        if !self.progress.errors.is_empty() {
            self.button(
                &mut frame,
                Control::Details,
                [298., section_y, 180., 28.],
                if self.details {
                    "收起检测详情"
                } else {
                    "查看检测详情"
                },
                false,
                true,
            );
            section_y += 34.;
        }
        for index in self.candidate_scroll..(self.candidate_scroll + 4).min(self.candidates.len()) {
            let path = self.candidates[index].to_string_lossy().into_owned();
            self.button(
                &mut frame,
                Control::Candidate(index),
                [298., section_y, 714., 34.],
                &path,
                false,
                true,
            );
            section_y += 34.;
        }
        if self.details {
            for (index, error) in self.progress.errors.iter().enumerate() {
                frame.text(
                    format!("audio-setup-error-{index}"),
                    error,
                    [298., section_y, 714., 42.],
                    13.,
                    [128, 85, 46, 255],
                );
                section_y += 42.;
            }
            section_y += 12.;
        }
        if !self.busy {
            self.button(
                &mut frame,
                Control::Help,
                [298., section_y, 714., 30.],
                "不知道该选择哪个文件夹？",
                false,
                true,
            );
            frame.icon(
                [990., section_y + 9., 12., 12.],
                crate::render::UiIcon::ChevronDown,
                [0.22, 0.38, 0.29, 1.],
            );
            if self.help {
                let chevron = frame.quads.last_mut().unwrap();
                chevron.rotation = std::f32::consts::PI;
                chevron.pivot = [996., section_y + 15.];
            }
            let reveal = [298., section_y + 36., 714., self.help_amount * 208.];
            if self.help_amount > 0. {
                let lines = [
                    "通过 Steam 安装的原版游戏，可以这样找到：",
                    "1. 打开 Steam，在「库」中找到《CLANNAD》。",
                    "2. 右键点击游戏，选择「管理」中的「浏览本地文件」，打开安装目录。",
                    "3. 回到这里点击「选择文件夹」，选择刚才打开的同一个目录。",
                    "尚未安装原版，请先在 Steam 中完成安装；其他来源请选择原版游戏程序所在目录。",
                    "目前支持官方中文版。",
                ];
                for (index, line) in lines.iter().enumerate() {
                    frame.text(
                        format!("audio-setup-help-{index}"),
                        *line,
                        [314., section_y + 43. + index as f32 * 30., 698., 28.],
                        14.,
                        MUTED,
                    );
                    frame.text.last_mut().unwrap().clip = Some(reveal);
                }
            }
        }
        let footer = y + height - 66.;
        frame.rect([298., footer - 10., 714., 1.], [0.87, 0.90, 0.86, 1.]);
        frame.text(
            "audio-setup-remember",
            if self.import_audio {
                "核验通过后即可游玩，资源将在后台复制。"
            } else {
                "通过后自动记住此位置，下次启动无需重复选择。"
            },
            [298., footer + 10., if self.busy { 380. } else { 435. }, 28.],
            14.,
            MUTED,
        );
        if self.busy {
            self.button(
                &mut frame,
                Control::Quit,
                [700., footer, 75., 44.],
                "退出游戏",
                false,
                true,
            );
            self.button(
                &mut frame,
                Control::Cancel,
                [782., footer, 90., 44.],
                "取消检查",
                false,
                true,
            );
            self.button(
                &mut frame,
                Control::Check,
                [884., footer, 128., 44.],
                if self.progress.opening_failed && self.progress.errors.is_empty() {
                    "正在进入…"
                } else {
                    "正在检查…"
                },
                true,
                false,
            );
        } else {
            self.button(
                &mut frame,
                Control::Quit,
                [752., footer, 83., 44.],
                "退出游戏",
                false,
                true,
            );
            self.button(
                &mut frame,
                Control::Check,
                [862., footer, 150., 44.],
                "检查目录",
                true,
                !self.path.trim().is_empty() && self.picker.is_none(),
            );
        }
        self.page_text = frame
            .text
            .iter()
            .filter(|text| {
                text.id.starts_with("audio-setup-")
                    && !text.id.starts_with("audio-setup-button-")
                    && text.id != "audio-setup-input"
                    && text.color[3] > 0
                    && text
                        .clip
                        .is_none_or(|[_, y, _, h]| h > 0. && text.rect[1] < y + h)
            })
            .map(|text| {
                let id = text.id.bytes().fold(14695981039346656037u64, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(1099511628211)
                });
                (id, text.value.clone(), text.rect)
            })
            .collect();
        if cfg!(feature = "accessibility") {
            self.page_notice = frame
                .text
                .iter()
                .filter(|text| {
                    text.color[3] > 0
                        && matches!(
                            text.id.as_str(),
                            "audio-setup-heading" | "audio-setup-intro"
                        )
                })
                .map(|text| text.value.as_str())
                .collect::<Vec<_>>()
                .join("，");
            for (id, control) in [
                ("audio-setup-label", Control::Input),
                ("audio-setup-import", Control::Import),
            ] {
                if let Some(text) = frame.text.iter().find(|text| text.id == id) {
                    let label = if control == Control::Input {
                        format!(
                            "{}，{}",
                            text.value,
                            if self.path.is_empty() {
                                "未填写"
                            } else {
                                &self.path
                            }
                        )
                    } else {
                        text.value.clone()
                    };
                    self.control_names.push((control, label));
                    if let Some((_, rect)) =
                        self.buttons.iter_mut().find(|(owner, _)| *owner == control)
                    {
                        let [x, y, w, h] = *rect;
                        let left = x.min(text.rect[0]);
                        let top = y.min(text.rect[1]);
                        *rect = [
                            left,
                            top,
                            (x + w).max(text.rect[0] + text.rect[2]) - left,
                            (y + h).max(text.rect[1] + text.rect[3]) - top,
                        ];
                    }
                }
            }
            for (id, _, rect) in &self.page_text {
                self.buttons.push((Control::Text(*id), *rect));
            }
            let controls = self.accessible_controls();
            self.buttons.retain(|(control, _)| {
                !matches!(control, Control::Text(_)) || controls.contains(control)
            });
            if self
                .accessible_focus
                .is_some_and(|control| !controls.contains(&control))
            {
                self.accessible_focus = controls.first().copied();
                self.spoken_focus = None;
            }
            if let Some(Control::Text(id)) = self.accessible_focus {
                if let Some((_, _, rect)) = self.page_text.iter().find(|(key, _, _)| *key == id) {
                    outline(&mut frame, *rect, ACCENT);
                }
            }
        }
        frame
    }
    fn button(
        &mut self,
        frame: &mut Frame,
        control: Control,
        rect: Rect,
        label: &str,
        solid: bool,
        enabled: bool,
    ) {
        if enabled || cfg!(feature = "accessibility") {
            self.buttons.push((control, rect));
        }
        if !enabled {
            self.disabled_controls.push(control);
        }
        self.control_names.push((control, label.into()));
        let hover = enabled && contains(rect, self.pointer);
        if solid {
            frame.rect(
                rect,
                if enabled {
                    [0.22, 0.38, 0.29, 1.]
                } else {
                    [0.93, 0.95, 0.92, 1.]
                },
            );
            frame.quads.last_mut().unwrap().rounding = [2., 0.];
        } else if hover {
            frame.rect(rect, [0.22, 0.38, 0.29, 0.055]);
        }
        text(
            frame,
            &format!("audio-setup-button-{control:?}"),
            label,
            [
                rect[0] + 6.,
                rect[1] + (rect[3] - 24.) / 2.,
                rect[2] - 12.,
                24.,
            ],
            15.,
            if !enabled {
                [138, 152, 134, 255]
            } else if solid {
                [255; 4]
            } else {
                ACCENT
            },
            false,
        );
        if matches!(
            control,
            Control::Help | Control::Details | Control::Candidate(_)
        ) {
        } else {
            frame.text.last_mut().unwrap().style.centered = true;
        }
        let keyboard = if cfg!(feature = "accessibility") {
            self.accessible_focus.unwrap_or(FOCUS[self.focus])
        } else {
            FOCUS[self.focus]
        };
        if enabled && keyboard == control && control != Control::Input {
            outline(frame, rect, ACCENT);
        }
    }
    fn draw_input(&self, frame: &mut Frame, rect: Rect) {
        frame.text(
            "audio-setup-input",
            if self.path.is_empty() {
                "输入或粘贴原版游戏安装目录"
            } else {
                &self.path
            },
            [rect[0] + 14., rect[1] + 14., rect[2] - 28., 30.],
            16.,
            if self.path.is_empty() {
                [128, 144, 134, 255]
            } else {
                INK
            },
        );
        let text = frame.text.last_mut().unwrap();
        text.set_fixed_font("Noto Sans CJK SC");
        text.clip = Some(rect);
    }
}
fn contains(rect: Rect, p: (f32, f32)) -> bool {
    p.0 >= rect[0] && p.1 >= rect[1] && p.0 < rect[0] + rect[2] && p.1 < rect[1] + rect[3]
}
pub(super) fn paper_card(frame: &mut Frame, y: f32, height: f32) {
    frame.begin_modal();
    frame.rect([0., 0., 1280., 720.], [0.07, 0.20, 0.16, 0.06]);
    // A few translucent expanded rectangles give the card its quiet paper shadow.
    for (spread, alpha) in [(18., 0.018), (12., 0.025), (7., 0.035), (3., 0.045)] {
        frame.rect(
            [
                230. - spread,
                y + 8. - spread,
                820. + spread * 2.,
                height + spread * 2.,
            ],
            [0.12, 0.22, 0.17, alpha],
        );
        frame.quads.last_mut().unwrap().rounding = [3. + spread, 0.];
    }
    frame.rect([230., y, 820., height], [1., 1., 1., 1.]);
    frame.quads.last_mut().unwrap().rounding = [3., 0.];
    // The notch is drawn in the card's white, with no image or duplicated asset.
    frame.rect([256., y - 9., 22., 65.], [0.247, 0.424, 0.318, 1.]);
    frame.rect([259.2, y + 49., 15.6, 15.6], [1., 1., 1., 1.]);
    let notch = frame.quads.last_mut().unwrap();
    notch.rotation = std::f32::consts::FRAC_PI_4;
    notch.pivot = [267., y + 56.8];
}
pub(super) fn outline(frame: &mut Frame, r: Rect, c: [u8; 4]) {
    let c = c.map(|v| v as f32 / 255.);
    for rect in [
        [r[0], r[1], r[2], 1.],
        [r[0], r[1] + r[3] - 1., r[2], 1.],
        [r[0], r[1], 1., r[3]],
        [r[0] + r[2] - 1., r[1], 1., r[3]],
    ] {
        frame.rect(rect, c);
    }
}
pub(super) fn text(
    frame: &mut Frame,
    id: &str,
    value: &str,
    rect: Rect,
    size: f32,
    color: [u8; 4],
    heading: bool,
) {
    frame.styled_text(
        id,
        value,
        rect,
        size,
        color,
        TextStyle {
            weight: if heading {
                glyphon::Weight::SEMIBOLD
            } else {
                glyphon::Weight::NORMAL
            },
            ..Default::default()
        },
    );
    frame.text.last_mut().unwrap().set_fixed_font(if heading {
        "Noto Serif CJK SC"
    } else {
        "Noto Sans CJK SC"
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn opening_failure_is_visible_before_automatic_entry() {
        let root = std::env::temp_dir().join(format!("clannad-op-ui-{}", std::process::id()));
        let config = root.join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.set_input(root.to_string_lossy().into_owned());
        state.busy = true;
        state.interactive_check = true;
        let (sender, receiver) = std::sync::mpsc::channel();
        state.worker = Some(Job {
            receiver,
            cancel: Default::default(),
        });
        sender
            .send(Event::Progress(Progress {
                total: [1; 4],
                done: [1; 4],
                opening_failed: true,
                ..Default::default()
            }))
            .ok()
            .unwrap();
        sender
            .send(Event::Finished(Ok(setup::test_verified(root.clone()))))
            .ok()
            .unwrap();
        assert!(state.poll().is_none());
        let frame = state.frame(false, None);
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "audio-setup-result-3" && t.value == "解析失败")
        );
        assert!(!state.failed() && !config.exists());
        state.opening_notice_until = Some(Instant::now());
        assert!(state.poll().is_some());
        assert!(config.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    use super::*;
    #[test]
    fn interrupted_directory_picker_releases_setup_and_exposes_the_failure() {
        let mut state = State::new(
            PathBuf::from("/nonexistent/audio-picker-interruption.json"),
            None,
            false,
            true,
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        state.picker = Some(Job {
            receiver,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });
        drop(sender);
        assert!(state.native_window_open());
        assert!(state.poll().is_none());
        assert!(!state.native_window_open());
        assert!(state.progress.message.contains("中断"));
        state.frame(false, None);
        if cfg!(feature = "accessibility") {
            assert!(
                state
                    .accessible_controls()
                    .iter()
                    .any(|control| state.accessible_name(*control).contains("中断"))
            );
        }
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_setup_touch_native_round_trip_cancels_taps_without_an_intervening_tick() {
        use clannad_remake::accessibility::gesture::Phase as P;
        for choose_folder in [false, true] {
            let folder = std::env::temp_dir().join(format!(
                "clannad-setup-native-touch-{}-{choose_folder}", std::process::id()));
            std::fs::create_dir(&folder).unwrap();
            let mut state = State::new(folder.join("config.json"), None, false, true);
            state.frame(false, None);
            state.accessible_focus = Some(Control::Help);
            let rect = state.buttons.iter().find(|(control, _)| *control == Control::Import).unwrap().1;
            let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
            state.accessibility_touch_at(0, P::Start, x, y, 0);
            state.accessibility_touch_at(0, P::End, x, y, 40);
            // Complete the real transaction boundary without calling a gesture
            // tick while ownership belongs to the operating-system dialog.
            state.activate(if choose_folder { Control::Choose } else { Control::Input });
            assert!(state.native_window_open());
            if !choose_folder {
                state.input.as_ref().unwrap().test_answer(Ok(None));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while state.native_window_open() {
                assert!(state.poll().is_none());
                assert!(Instant::now() < deadline, "cancelled picker did not return");
                std::thread::yield_now();
            }
            state.accessibility_touch_tick_at(500);
            assert_eq!(state.accessible_focus, Some(Control::Help),
                "a pending tap survived the native dialog round trip");
            assert!(!state.help && state.path.is_empty());
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_setup_touch_explores_then_double_taps_the_current_control() {
        use clannad_remake::accessibility::gesture::Phase as P;
        let config = std::env::temp_dir()
            .join(format!("clannad-setup-touch-{}", std::process::id()))
            .join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.frame(false, None);
        let (_, rect) = state
            .buttons
            .iter()
            .find(|(control, _)| *control == Control::Help)
            .unwrap();
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        assert!(!state.accessibility_touch_at(0, P::Start, x, y, 0));
        assert!(!state.accessibility_touch_at(0, P::End, x, y, 40));
        assert!(
            !state.help,
            "a first tap activated a control instead of exploration"
        );
        state.accessibility_touch_tick_at(500);
        assert_eq!(state.accessible_focus, Some(Control::Help));
        assert!(!state.help);
        // Double tap elsewhere still activates the focused help control.
        state.accessibility_touch_at(1, P::Start, 310., 235., 600);
        state.accessibility_touch_at(1, P::End, 310., 235., 640);
        state.accessibility_touch_at(2, P::Start, 310., 235., 700);
        state.accessibility_touch_at(2, P::End, 310., 235., 740);
        assert!(state.help);
        assert!(
            state.input.is_none(),
            "double tap leaked into path-field mouse activation"
        );
        let _ = std::fs::remove_dir_all(config.parent().unwrap());
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_setup_touch_swipes_reuse_real_order_and_focus_loss_cancels_pending_taps() {
        use clannad_remake::accessibility::gesture::Phase as P;
        let config = std::env::temp_dir()
            .join(format!("clannad-setup-touch-order-{}", std::process::id()))
            .join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.frame(false, None);
        let controls = state.accessible_controls();
        state.accessible_focus = Some(controls[0]);
        state.accessibility_touch_at(0, P::Start, 600., 300., 0);
        state.accessibility_touch_at(0, P::Move, 600., 350., 80);
        state.accessibility_touch_at(0, P::End, 600., 410., 150);
        assert_eq!(state.accessible_focus, Some(controls[1]));
        assert!(
            state.picker.is_none(),
            "navigation activated the folder picker"
        );
        let before = state.accessible_focus;
        state.accessibility_touch_at(1, P::Start, 310., 235., 600);
        state.accessibility_touch_at(1, P::End, 310., 235., 640);
        state.focused(false);
        state.focused(true);
        state.accessibility_touch_tick_at(1500);
        assert_eq!(state.accessible_focus, before, "a tap survived focus loss");
        state.accessibility_touch_at(2, P::Start, 310., 235., 1600);
        state.accessibility_touch_at(2, P::Cancel, 310., 235., 1640);
        state.accessibility_touch_tick_at(2200);
        assert_eq!(state.accessible_focus, before);
        let _ = std::fs::remove_dir_all(config.parent().unwrap());
    }
    #[test]
    fn native_touch_pointer_path_keeps_single_click_activation_and_cancel_does_not_click() {
        let config = std::env::temp_dir()
            .join(format!(
                "clannad-setup-pointer-touch-{}",
                std::process::id()
            ))
            .join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.frame(false, None);
        let (_, rect) = state
            .buttons
            .iter()
            .find(|(control, _)| *control == Control::Help)
            .unwrap();
        let point = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        state.pointer(point);
        state.mouse_down();
        assert!(!state.help);
        state.mouse_up();
        assert!(
            state.help,
            "ordinary touch release did not activate the visible control"
        );
        state.mouse_down();
        state.cancel_pointer_input();
        state.mouse_up();
        assert!(state.help, "cancelled ordinary touch activated a control");
        let _ = std::fs::remove_dir_all(config.parent().unwrap());
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_setup_orders_real_controls_and_reports_disabled_actions() {
        let config = std::env::temp_dir()
            .join(format!("clannad-a11y-setup-order-{}", std::process::id()))
            .join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.candidates = (0..7)
            .map(|i| PathBuf::from(format!("/games/candidate-{i}")))
            .collect();
        let frame = state.frame(false, None);
        state.window_focused = true;
        state.accessible_tick();
        let heading = &frame
            .text
            .iter()
            .find(|text| text.id == "audio-setup-heading")
            .unwrap()
            .value;
        assert!(state.speech.take_recorded().iter().any(|effect| matches!(effect,clannad_remake::accessibility::speech::Effect::Speak(text) if text.contains(heading))));
        assert!(!state.notice_pending);
        let controls = state.accessible_controls();
        assert!(
            controls
                .iter()
                .all(|&control| !state.accessible_name(control).trim().is_empty())
        );
        for (index, control) in controls.iter().enumerate() {
            assert!(
                !controls[..index].contains(control),
                "duplicate {control:?}"
            );
        }
        for index in 0..6 {
            let at = controls
                .iter()
                .position(|c| *c == Control::Candidate(index))
                .unwrap();
            assert_eq!(controls[at + 1], Control::Candidate(index + 1));
        }
        let position = |control| controls.iter().position(|c| *c == control).unwrap();
        assert!(position(Control::Input) < position(Control::Choose));
        assert!(position(Control::Candidate(6)) < position(Control::Quit));
        assert!(position(Control::Quit) < position(Control::Check));
        for text in frame.text.iter().filter(|text| {
            text.id.starts_with("audio-setup-")
                && text.color[3] > 0
                && text.value.chars().any(char::is_alphanumeric)
        }) {
            assert!(
                state
                    .page_text
                    .iter()
                    .any(|(_, value, _)| value == &text.value)
                    || state
                        .control_names
                        .iter()
                        .any(|(_, name)| name == &text.value)
                    || text.id == "audio-setup-input",
                "missing visible setup text {}",
                text.id
            );
        }
        state.busy = true;
        state.progress.message = "正在核验原版游戏素材".into();
        state.frame(false, None);
        assert!(state.accessible_controls().contains(&Control::Check));
        assert!(state.accessible_name(Control::Check).contains("不可用"));
        assert!(!state.activate(Control::Check));
        assert_eq!(state.take_accessibility_feedback(), Some(1));
        assert!(state.busy && state.worker.is_none());
        state.accessible_focus = Some(Control::Status);
        state.accessible_tick();
        assert!(state.spoken_status.contains("正在核验原版游戏素材"));
        assert!(!config.exists());
    }

    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_setup_reaches_candidates_beyond_the_visible_page_without_checking_them() {
        let config = std::env::temp_dir()
            .join(format!("clannad-a11y-candidates-{}", std::process::id()))
            .join("config.json");
        let mut state = State::new(config.clone(), None, false, true);
        state.candidates = (0..7)
            .map(|i| PathBuf::from(format!("/games/candidate-{i}")))
            .collect();
        state.frame(false, None);
        state.accessible_focus = Some(Control::Candidate(0));
        for index in 1..7 {
            state.key(&Key::Named(NamedKey::ArrowDown));
            state.frame(false, None);
            assert_eq!(state.accessible_focus, Some(Control::Candidate(index)));
            assert!(
                state
                    .buttons
                    .iter()
                    .any(|(c, _)| *c == Control::Candidate(index))
            );
            assert!(!state.busy && state.worker.is_none());
            assert!(!config.exists());
        }
        state.key(&Key::Named(NamedKey::ArrowUp));
        assert_eq!(state.accessible_focus, Some(Control::Candidate(5)));
    }
    #[test]
    fn checklist_only_shows_results_for_a_selected_directory() {
        let mut state = State::new(
            PathBuf::from("/nonexistent/audio-setup-test.json"),
            None,
            false,
            true,
        );
        state.set_input(String::new());
        let progress = Progress {
            total: [50, 42705, 44, 1],
            message: "请选择原版游戏安装目录。".into(),
            ..Default::default()
        };
        let count_rows = |state: &mut State| {
            state
                .frame(false, None)
                .text
                .iter()
                .filter(|text| text.id.starts_with("audio-setup-group-"))
                .count()
        };
        state.progress = progress.clone();
        state.busy = true;
        assert_eq!(count_rows(&mut state), 0);
        state.busy = false;
        assert_eq!(count_rows(&mut state), 0);
        let prompt_height = state.extra_height();

        state.set_input("C:/Games/CLANNAD".into());
        assert_eq!(count_rows(&mut state), 0);
        state.progress = Progress {
            message: "正在核验原版音频…".into(),
            ..progress
        };
        state.busy = true;
        assert_eq!(count_rows(&mut state), LABELS.len());
        assert!(state.extra_height() > prompt_height);
        state.busy = false;
        let frame = state.frame(false, None);
        assert!(frame.text.iter().any(|text| text.value == "尚缺 50 项"));

        state.set_input("C:/Games/Other".into());
        assert_eq!(count_rows(&mut state), 0);
    }
    #[test]
    fn native_path_editor_commits_unicode_cancels_and_owns_setup_navigation() {
        let mut state = State::new(
            PathBuf::from("/nonexistent/audio-setup-test.json"),
            None,
            false,
            true,
        );
        state.set_input("D:/原版 目录".into());
        state.frame(false, None);
        assert!(!state.key(&Key::Named(NamedKey::Enter)));
        let job = state
            .input
            .as_ref()
            .expect("the path field must open the standard dialog");
        assert_eq!(job.test_dialog().prompt, PATH_LABEL);
        assert_eq!(job.test_dialog().value, "D:/原版 目录");
        state.key(&Key::Named(NamedKey::ArrowDown));
        state.wheel(-1.);
        state.mouse_down();
        state.mouse_up();
        state.speech.take_recorded();
        state.frame(false, None);
        assert!(
            state.speech.take_recorded().is_empty(),
            "setup spoke behind the native editor"
        );
        assert_eq!(state.focus, 0);
        assert!(state.poll().is_none());
        state
            .input
            .as_ref()
            .unwrap()
            .test_answer(Ok(Some("D:/新目录/中文 日本語".into())));
        assert!(state.poll().is_none());
        assert_eq!(state.path, "D:/新目录/中文 日本語");
        assert!(!state.busy);
        state.frame(false, None);
        if cfg!(feature = "accessibility") {
            let spoken: Vec<_> = state
                .speech
                .take_recorded()
                .into_iter()
                .filter_map(|effect| {
                    if let clannad_remake::accessibility::Effect::Speak(text) = effect {
                        Some(text)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(spoken, vec![format!("{PATH_LABEL}，D:/新目录/中文 日本語")]);
        }
        state.activate(Control::Input);
        state.input.as_ref().unwrap().test_answer(Ok(None));
        state.poll();
        assert_eq!(state.path, "D:/新目录/中文 日本語");
        assert!(state.input.is_none());
    }
    #[test]
    fn card_uses_sharp_background_and_keeps_top_fixed_when_help_opens() {
        let mut state = State::new(
            PathBuf::from("/nonexistent/audio-setup-test.json"),
            None,
            false,
            true,
        );
        let mut title = Frame::default();
        title.text("test-title", "CLANNAD", [800., 80., 400., 80.], 28., INK);
        let closed = state.frame(false, Some(title));
        assert_eq!(closed.overlay_start, Some((0, 1)));
        assert_eq!(closed.text[0].id, "test-title");
        state.help = true;
        state.help_amount = 1.;
        let open = state.frame(false, None);
        assert!(closed.frost.is_none() && open.frost.is_none());
        assert_eq!(
            closed
                .text
                .iter()
                .find(|t| t.id == "audio-setup-heading")
                .unwrap()
                .rect[1],
            open.text
                .iter()
                .find(|t| t.id == "audio-setup-heading")
                .unwrap()
                .rect[1]
        );
        assert!(open.text.iter().any(|t| t.value.contains("浏览本地文件")));
    }
    #[test]
    fn import_is_optional_and_can_be_toggled_by_pointer_and_keyboard() {
        let mut state = State::new(
            PathBuf::from("/nonexistent/audio-setup-test.json"),
            None,
            false,
            true,
        );
        let frame = state.frame(false, None);
        assert!(!state.import_audio);
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.value.contains("不勾选也能正常游戏"))
        );
        let rect = state
            .buttons
            .iter()
            .find(|(c, _)| *c == Control::Import)
            .unwrap()
            .1;
        state.pointer((rect[0] + 5., rect[1] + 5.));
        state.mouse_down();
        state.mouse_up();
        assert!(state.import_audio);
        state.key(&Key::Named(NamedKey::Space));
        assert!(!state.import_audio);
        state.busy = true;
        state.activate(Control::Import);
        assert!(!state.import_audio);
    }
    #[test]
    fn successful_check_saves_and_completes_without_a_second_click() {
        let directory =
            std::env::temp_dir().join(format!("clannad-audio-setup-auto-{}", std::process::id()));
        let config = directory.join("audio-sources.json");
        let root = directory.join("原版游戏");
        let mut state = State::new(config.clone(), None, false, true);
        let (sender, receiver) = std::sync::mpsc::channel();
        state.worker = Some(Job {
            receiver,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });
        sender
            .send(Event::Finished(Ok(setup::test_verified(root.clone()))))
            .ok()
            .unwrap();
        assert!(state.poll().is_some());
        assert_eq!(
            setup::remembered(&config)
                .unwrap()
                .map(|s| s.original_directory),
            Some(root)
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn automatic_startup_keeps_a_fast_result_off_screen_until_a_full_check_is_required() {
        let config = std::env::temp_dir()
            .join(format!("clannad-gate-{}", std::process::id()))
            .join("config.json");
        let mut state = State::new(config, None, false, true);
        let (sender, receiver) = std::sync::mpsc::channel();
        state.worker = Some(Job {
            receiver,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });
        state.silent = true;
        state.busy = true;
        assert!(state.poll().is_none());
        assert!(state.silent());
        sender
            .send(Event::Progress(Progress::default()))
            .ok()
            .unwrap();
        assert!(state.poll().is_none());
        assert!(!state.silent());
        drop(sender);
        state.silent = true;
        assert!(state.poll().is_none());
        assert!(!state.silent() && !state.checking());
        assert!(state.progress.message.contains("中断"));
    }

    #[test]
    fn changed_path_discards_an_old_success_and_never_saves_it() {
        let directory =
            std::env::temp_dir().join(format!("clannad-audio-setup-stale-{}", std::process::id()));
        let config = directory.join("audio-sources.json");
        let mut state = State::new(config.clone(), None, false, true);
        let (sender, receiver) = std::sync::mpsc::channel();
        state.worker = Some(Job {
            receiver,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });
        sender
            .send(Event::Finished(Ok(setup::test_verified(directory.clone()))))
            .ok()
            .unwrap();
        state.activate(Control::Input);
        assert!(
            state.poll().is_none(),
            "a queued success escaped the native input window"
        );
        assert!(!config.exists());
        state
            .input
            .as_ref()
            .unwrap()
            .test_answer(Ok(Some("/games/new".into())));
        assert!(state.poll().is_none());
        assert!(state.poll().is_none());
        assert!(!config.exists());
    }
}
