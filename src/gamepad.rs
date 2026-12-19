//! Controller mapping for the Nintendo Switch build: physical buttons -> game actions.
//!
//! Modeled on nixentric/rpynx's platform/input (MIT): every action is bound to a bitmask of
//! buttons and has a mode (press, hold, repeat, plus tap / long-press so one button can carry
//! two actions), presets, conflict detection, essential actions that must stay bound, a fixed
//! emergency reset (+ and − held for 3 s, checked before any mapping) and a versioned
//! controller.json with a .bak copy. Pure Rust with no console calls, so it is unit-tested on
//! the desktop; src/switch.rs fills [`Raw`] from libnx.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Physical buttons by their Nintendo labels, plus the left stick's four directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L,
    R,
    ZL,
    ZR,
    Plus,
    Minus,
    DUp,
    DDown,
    DLeft,
    DRight,
    LStick,
    RStick,
    SL,
    SR,
    NavUp,
    NavDown,
    NavLeft,
    NavRight,
}

impl Button {
    pub const ALL: [Self; 22] = [
        Self::A,
        Self::B,
        Self::X,
        Self::Y,
        Self::L,
        Self::R,
        Self::ZL,
        Self::ZR,
        Self::Plus,
        Self::Minus,
        Self::DUp,
        Self::DDown,
        Self::DLeft,
        Self::DRight,
        Self::LStick,
        Self::RStick,
        Self::SL,
        Self::SR,
        Self::NavUp,
        Self::NavDown,
        Self::NavLeft,
        Self::NavRight,
    ];
    pub const fn bit(self) -> u32 {
        1 << self as u8
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::L => "L",
            Self::R => "R",
            Self::ZL => "ZL",
            Self::ZR => "ZR",
            Self::Plus => "Plus",
            Self::Minus => "Minus",
            Self::DUp => "DUp",
            Self::DDown => "DDown",
            Self::DLeft => "DLeft",
            Self::DRight => "DRight",
            Self::LStick => "LStick",
            Self::RStick => "RStick",
            Self::SL => "SL",
            Self::SR => "SR",
            Self::NavUp => "NavUp",
            Self::NavDown => "NavDown",
            Self::NavLeft => "NavLeft",
            Self::NavRight => "NavRight",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }
    /// The button's symbol in the system's shared NintendoExt font (private use area).
    pub fn glyph(self) -> &'static str {
        match self {
            Self::A => "\u{E0E0}",
            Self::B => "\u{E0E1}",
            Self::X => "\u{E0E2}",
            Self::Y => "\u{E0E3}",
            Self::L => "\u{E0E4}",
            Self::R => "\u{E0E5}",
            Self::ZL => "\u{E0E6}",
            Self::ZR => "\u{E0E7}",
            Self::SL => "\u{E0E8}",
            Self::SR => "\u{E0E9}",
            Self::DUp => "\u{E0EB}",
            Self::DDown => "\u{E0EC}",
            Self::DLeft => "\u{E0ED}",
            Self::DRight => "\u{E0EE}",
            Self::Plus => "\u{E0EF}",
            Self::Minus => "\u{E0F0}",
            Self::LStick => "\u{E104}",
            Self::RStick => "\u{E105}",
            Self::NavUp | Self::NavDown | Self::NavLeft | Self::NavRight => "\u{E101}",
        }
    }
    /// A plain-text label, for when the shared font is unavailable.
    pub fn label(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "−",
            Self::DUp => "十字↑",
            Self::DDown => "十字↓",
            Self::DLeft => "十字←",
            Self::DRight => "十字→",
            Self::LStick => "L摇杆按下",
            Self::RStick => "R摇杆按下",
            Self::NavUp => "摇杆↑",
            Self::NavDown => "摇杆↓",
            Self::NavLeft => "摇杆←",
            Self::NavRight => "摇杆→",
            other => other.name(),
        }
    }
    /// A compact plain-text symbol that renders in any font (no private-use area).
    /// Used for all on-screen hints so nothing shows as a missing-glyph box.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "-",
            Self::DUp => "↑",
            Self::DDown => "↓",
            Self::DLeft => "←",
            Self::DRight => "→",
            Self::LStick => "L3",
            Self::RStick => "R3",
            Self::NavUp | Self::NavDown | Self::NavLeft | Self::NavRight => "摇杆",
            other => other.name(),
        }
    }
    fn lowest(mask: u32) -> Option<Self> {
        (mask != 0).then(|| Self::ALL[mask.trailing_zeros() as usize])
    }
}

pub const NAV: u32 = Button::NavUp.bit()
    | Button::NavDown.bit()
    | Button::NavLeft.bit()
    | Button::NavRight.bit();

/// What the player can do with the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Action {
    /// Advance the text / confirm.
    Confirm,
    /// Back / cancel; opens the pause menu while playing.
    Back,
    /// The pause menu.
    Menu,
    /// Hide the text box.
    HideUi,
    /// The backlog (history).
    Backlog,
    /// Rewind one line.
    Rewind,
    /// Fast-forward while held.
    FastForward,
    /// Auto mode on / off.
    Auto,
    /// Quick save (tap).
    QuickSave,
    /// The remap overlay (long press).
    Remap,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// One event on press.
    Press,
    /// Active for as long as it is held.
    Hold,
    /// Press, then repeats after a delay (navigation).
    Repeat,
    /// Fires on release when released before [`LONG_PRESS_MS`].
    Tap,
    /// Fires once after [`LONG_PRESS_MS`] held.
    LongPress,
}

pub const LONG_PRESS_MS: u64 = 800;
/// Hold + and − together this long to restore the default controls. Not remappable.
pub const EMERGENCY_HOLD_MS: u64 = 3000;
pub const EMERGENCY_BUTTONS: u32 = Button::Plus.bit() | Button::Minus.bit();

impl Action {
    pub const ALL: [Self; 14] = [
        Self::Confirm,
        Self::Back,
        Self::Menu,
        Self::HideUi,
        Self::Backlog,
        Self::Rewind,
        Self::FastForward,
        Self::Auto,
        Self::QuickSave,
        Self::Remap,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];
    /// Actions that must keep a button, or the player could lock themselves out of menus.
    pub const ESSENTIAL: [Self; 2] = [Self::Confirm, Self::Back];
    pub fn mode(self) -> Mode {
        match self {
            Self::FastForward => Mode::Hold,
            Self::Up | Self::Down | Self::Left | Self::Right => Mode::Repeat,
            Self::QuickSave => Mode::Tap,
            Self::Remap => Mode::LongPress,
            _ => Mode::Press,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Back => "back",
            Self::Menu => "menu",
            Self::HideUi => "hide_ui",
            Self::Backlog => "backlog",
            Self::Rewind => "rewind",
            Self::FastForward => "fast_forward",
            Self::Auto => "auto",
            Self::QuickSave => "quick_save",
            Self::Remap => "remap",
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Confirm => "确认 / 推进对话",
            Self::Back => "返回 / 取消",
            Self::Menu => "菜单",
            Self::HideUi => "隐藏对话框",
            Self::Backlog => "对话记录",
            Self::Rewind => "回退一句",
            Self::FastForward => "按住快进",
            Self::Auto => "自动模式",
            Self::QuickSave => "快速存档（短按）",
            Self::Remap => "按键设置（长按）",
            Self::Up => "上",
            Self::Down => "下",
            Self::Left => "左",
            Self::Right => "右",
        }
    }
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// A confirm, B back, X hide, Y auto, L backlog, ZL rewind, R/ZR fast-forward, + menu.
    Default,
    /// The shoulder actions mirrored for the left hand.
    LeftHanded,
    /// One Joy-Con held sideways: its four buttons, SL and SR.
    SingleJoycon,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Default, Self::LeftHanded, Self::SingleJoycon];
    pub fn title(self) -> &'static str {
        match self {
            Self::Default => "标准",
            Self::LeftHanded => "左手",
            Self::SingleJoycon => "单 Joy-Con（横握）",
        }
    }
    fn bindings(self) -> [u32; Action::ALL.len()] {
        use Button as B;
        let dirs = [
            B::DUp.bit() | B::NavUp.bit(),
            B::DDown.bit() | B::NavDown.bit(),
            B::DLeft.bit() | B::NavLeft.bit(),
            B::DRight.bit() | B::NavRight.bit(),
        ];
        let (backlog, rewind, ff, extra) = match self {
            Self::Default => (B::L.bit(), B::ZL.bit(), B::R.bit() | B::ZR.bit(), 0),
            Self::LeftHanded => (B::R.bit(), B::ZR.bit(), B::L.bit() | B::ZL.bit(), 0),
            // A sideways Joy-Con has SL/SR (reported as L/R by `Raw::from_hid`) and no ZL/ZR.
            Self::SingleJoycon => (B::L.bit(), 0, B::R.bit(), B::LStick.bit()),
        };
        let mut out = [0; Action::ALL.len()];
        for action in Action::ALL {
            out[action as usize] = match action {
                Action::Confirm => B::A.bit(),
                Action::Back => B::B.bit(),
                Action::Menu => B::Plus.bit() | extra,
                Action::HideUi => B::X.bit(),
                Action::Backlog => backlog,
                Action::Rewind => rewind,
                Action::FastForward => ff,
                Action::Auto => B::Y.bit(),
                Action::QuickSave | Action::Remap => B::Minus.bit(),
                Action::Up => dirs[0],
                Action::Down => dirs[1],
                Action::Left => dirs[2],
                Action::Right => dirs[3],
            };
        }
        out
    }
}

/// Where confirm and back sit: Nintendo (A right / B bottom) or Xbox (bottom confirms).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Nintendo,
    Xbox,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub bindings: [u32; Action::ALL.len()],
    pub preset: Preset,
    pub layout: Layout,
    /// Radial, on the normalised stick, 0.05..0.6.
    pub deadzone: f32,
    pub repeat_delay_ms: u64,
    pub repeat_interval_ms: u64,
    /// Backlog / menu lines per second with the right stick fully tilted.
    pub scroll_speed: f32,
    /// A short HD Rumble pulse when choices appear.
    pub rumble: bool,
    /// Render 1920x1080 when docked (from the next launch).
    pub docked_1080p: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self::preset(Preset::Default)
    }
}

pub const FORMAT: &str = "clannad-remake/controller";
pub const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    #[serde(default)]
    preset: Option<Preset>,
    #[serde(default)]
    layout: Option<Layout>,
    #[serde(default)]
    bindings: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    deadzone: Option<f32>,
    #[serde(default)]
    repeat_delay_ms: Option<u64>,
    #[serde(default)]
    repeat_interval_ms: Option<u64>,
    #[serde(default)]
    scroll_speed: Option<f32>,
    #[serde(default)]
    rumble: Option<bool>,
    #[serde(default)]
    docked_1080p: Option<bool>,
}

impl Config {
    pub fn preset(preset: Preset) -> Self {
        Self {
            bindings: preset.bindings(),
            preset,
            layout: Layout::Nintendo,
            deadzone: 0.2,
            repeat_delay_ms: 400,
            repeat_interval_ms: 110,
            scroll_speed: 12.,
            rumble: true,
            docked_1080p: false,
        }
    }
    /// Applies a preset's bindings, keeping the layout and the other options.
    pub fn apply_preset(&mut self, preset: Preset) {
        self.bindings = preset.bindings();
        self.preset = preset;
        if self.layout == Layout::Xbox {
            self.swap_face();
        }
    }
    pub fn set_layout(&mut self, layout: Layout) {
        if layout != self.layout {
            self.layout = layout;
            self.swap_face();
        }
    }
    /// A and B trade places in every binding.
    fn swap_face(&mut self) {
        let (a, b) = (Button::A.bit(), Button::B.bit());
        for mask in &mut self.bindings {
            let has_a = *mask & a != 0;
            let has_b = *mask & b != 0;
            *mask &= !(a | b);
            if has_a {
                *mask |= b;
            }
            if has_b {
                *mask |= a;
            }
        }
    }
    pub fn binding(&self, action: Action) -> u32 {
        self.bindings[action as usize]
    }
    /// Clamps the numbers; false if anything had to change.
    pub fn sanitize(&mut self) -> bool {
        let before = self.clone();
        if !self.deadzone.is_finite() {
            self.deadzone = 0.2;
        }
        self.deadzone = self.deadzone.clamp(0.05, 0.6);
        self.repeat_delay_ms = self.repeat_delay_ms.clamp(150, 1500);
        self.repeat_interval_ms = self.repeat_interval_ms.clamp(30, 500);
        if !self.scroll_speed.is_finite() {
            self.scroll_speed = 12.;
        }
        self.scroll_speed = self.scroll_speed.clamp(2., 40.);
        let all = (1u32 << Button::ALL.len()) - 1;
        for mask in &mut self.bindings {
            *mask &= all;
        }
        *self != before
    }
    /// The first essential action without a button.
    pub fn unbound_essential(&self) -> Option<Action> {
        Action::ESSENTIAL.into_iter().find(|&a| self.binding(a) == 0)
    }
    /// Actions sharing a button with another action. A tap and a long press on the same
    /// button do not conflict: they are told apart by how long it is held.
    pub fn conflicts(&self) -> Vec<(Action, Action, Button)> {
        let mut out = Vec::new();
        for (i, &a) in Action::ALL.iter().enumerate() {
            for &b in &Action::ALL[i + 1..] {
                let shared = self.binding(a) & self.binding(b);
                if shared != 0 && !compatible(a, b) {
                    out.push((a, b, Button::lowest(shared).unwrap()));
                }
            }
        }
        out
    }
    /// Other actions that would conflict if `button` were bound to `action`.
    pub fn conflicts_with(&self, action: Action, button: Button) -> Vec<Action> {
        Action::ALL
            .into_iter()
            .filter(|&other| {
                other != action
                    && self.binding(other) & button.bit() != 0
                    && !compatible(action, other)
            })
            .collect()
    }
    /// Makes `button` the binding of `action` (directions keep the stick). With `force`, the
    /// button is taken from conflicting actions; refused (Err) when that would leave an
    /// essential action without a button. Without `force`, a conflict is returned unchanged.
    pub fn bind(&mut self, action: Action, button: Button, force: bool) -> Result<(), BindError> {
        let others = self.conflicts_with(action, button);
        if !others.is_empty() && !force {
            return Err(BindError::Conflict(others));
        }
        let mut next = self.clone();
        let keep = match action {
            Action::Up | Action::Down | Action::Left | Action::Right => next.binding(action) & NAV,
            _ => 0,
        };
        next.bindings[action as usize] = button.bit() | keep;
        for other in others {
            next.bindings[other as usize] &= !button.bit();
        }
        if let Some(lost) = next.unbound_essential() {
            return Err(BindError::Essential(lost));
        }
        *self = next;
        Ok(())
    }
    /// Removes every button from `action`, unless it is essential.
    pub fn clear(&mut self, action: Action) -> Result<(), BindError> {
        if Action::ESSENTIAL.contains(&action) {
            return Err(BindError::Essential(action));
        }
        self.bindings[action as usize] = 0;
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let bindings = Action::ALL
            .into_iter()
            .map(|a| {
                let names = Button::ALL
                    .into_iter()
                    .filter(|b| self.binding(a) & b.bit() != 0)
                    .map(|b| b.name().to_owned())
                    .collect();
                (a.key().to_owned(), names)
            })
            .collect();
        let file = File {
            format: FORMAT.into(),
            version: VERSION,
            preset: Some(self.preset),
            layout: Some(self.layout),
            bindings,
            deadzone: Some((self.deadzone * 1000.).round() / 1000.),
            repeat_delay_ms: Some(self.repeat_delay_ms),
            repeat_interval_ms: Some(self.repeat_interval_ms),
            scroll_speed: Some(self.scroll_speed),
            rumble: Some(self.rumble),
            docked_1080p: Some(self.docked_1080p),
        };
        serde_json::to_string_pretty(&file).expect("controller config serializes")
    }
    pub fn from_json(text: &str) -> Result<Self, String> {
        let file: File = serde_json::from_str(text).map_err(|e| format!("JSON 无效：{e}"))?;
        if file.format != FORMAT {
            return Err(format!("format 必须是 \"{FORMAT}\""));
        }
        if file.version == 0 || file.version > VERSION {
            return Err(format!("不支持的版本 {}", file.version));
        }
        let preset = file.preset.unwrap_or(Preset::Default);
        let mut cfg = Self::preset(preset);
        // Actions missing from the file keep the preset's buttons (Nintendo layout first).
        for (key, names) in &file.bindings {
            let action = Action::from_key(key).ok_or_else(|| format!("未知动作 \"{key}\""))?;
            let mut mask = 0;
            for name in names {
                mask |= Button::from_name(name)
                    .ok_or_else(|| format!("\"{key}\" 中有未知按键 \"{name}\""))?
                    .bit();
            }
            cfg.bindings[action as usize] = mask;
        }
        // Bindings in the file are physical labels already: record the layout without swapping.
        cfg.layout = file.layout.unwrap_or(Layout::Nintendo);
        if file.layout == Some(Layout::Xbox) && file.bindings.is_empty() {
            cfg.swap_face();
        }
        cfg.deadzone = file.deadzone.unwrap_or(cfg.deadzone);
        cfg.repeat_delay_ms = file.repeat_delay_ms.unwrap_or(cfg.repeat_delay_ms);
        cfg.repeat_interval_ms = file.repeat_interval_ms.unwrap_or(cfg.repeat_interval_ms);
        cfg.scroll_speed = file.scroll_speed.unwrap_or(cfg.scroll_speed);
        cfg.rumble = file.rumble.unwrap_or(cfg.rumble);
        cfg.docked_1080p = file.docked_1080p.unwrap_or(cfg.docked_1080p);
        cfg.sanitize();
        if let Some(action) = cfg.unbound_essential() {
            return Err(format!("必需动作「{}」没有按键", action.title()));
        }
        Ok(cfg)
    }
    /// Reads `path`, falling back to `path.bak`, then to the defaults. The message says what
    /// was wrong, for a notice.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let bak = backup_path(path);
        let first = match std::fs::read_to_string(path) {
            Ok(text) => Self::from_json(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => Err(e.to_string()),
        };
        match first {
            Ok(cfg) => (cfg, None),
            Err(error) => match std::fs::read_to_string(&bak).map_err(|e| e.to_string()) {
                Ok(text) => match Self::from_json(&text) {
                    Ok(cfg) => (cfg, Some(format!("按键设置损坏（{error}），已使用备份"))),
                    Err(_) => (Self::default(), Some(format!("按键设置损坏（{error}），已恢复默认"))),
                },
                Err(_) => (Self::default(), Some(format!("按键设置损坏（{error}），已恢复默认"))),
            },
        }
    }
    /// Writes `path` through a temporary file, keeping the previous version as `path.bak`.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if path.exists() {
            std::fs::copy(path, backup_path(path))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, path)
    }
}

pub fn backup_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

fn compatible(a: Action, b: Action) -> bool {
    matches!(
        (a.mode(), b.mode()),
        (Mode::Tap, Mode::LongPress) | (Mode::LongPress, Mode::Tap)
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum BindError {
    Conflict(Vec<Action>),
    Essential(Action),
}

/// One frame of physical input, already in Nintendo labels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raw {
    pub buttons: u32,
    /// -1..1, +y up.
    pub left: (f32, f32),
    pub right: (f32, f32),
}

/// libnx `HidNpadButton` bits and `HidNpadStyleTag` bits used by [`Raw::from_hid`].
pub mod hid {
    pub const A: u64 = 1 << 0;
    pub const B: u64 = 1 << 1;
    pub const X: u64 = 1 << 2;
    pub const Y: u64 = 1 << 3;
    pub const STICK_L: u64 = 1 << 4;
    pub const STICK_R: u64 = 1 << 5;
    pub const L: u64 = 1 << 6;
    pub const R: u64 = 1 << 7;
    pub const ZL: u64 = 1 << 8;
    pub const ZR: u64 = 1 << 9;
    pub const PLUS: u64 = 1 << 10;
    pub const MINUS: u64 = 1 << 11;
    pub const LEFT: u64 = 1 << 12;
    pub const UP: u64 = 1 << 13;
    pub const RIGHT: u64 = 1 << 14;
    pub const DOWN: u64 = 1 << 15;
    pub const LEFT_SL: u64 = 1 << 24;
    pub const LEFT_SR: u64 = 1 << 25;
    pub const RIGHT_SL: u64 = 1 << 26;
    pub const RIGHT_SR: u64 = 1 << 27;
    pub const STYLE_FULL_KEY: u32 = 1 << 0;
    pub const STYLE_HANDHELD: u32 = 1 << 1;
    pub const STYLE_JOY_DUAL: u32 = 1 << 2;
    pub const STYLE_JOY_LEFT: u32 = 1 << 3;
    pub const STYLE_JOY_RIGHT: u32 = 1 << 4;
}

impl Raw {
    /// Converts libnx pad state. A lone Joy-Con held sideways (style JoyLeft / JoyRight) has
    /// its four buttons rotated so the one on the right acts as A, and SL / SR become L / R.
    /// Sticks are -32767..32767.
    pub fn from_hid(buttons: u64, style: u32, left: (i32, i32), right: (i32, i32)) -> Self {
        let pairs: &[(u64, Button)] = &[
            (hid::A, Button::A),
            (hid::B, Button::B),
            (hid::X, Button::X),
            (hid::Y, Button::Y),
            (hid::STICK_L, Button::LStick),
            (hid::STICK_R, Button::RStick),
            (hid::L, Button::L),
            (hid::R, Button::R),
            (hid::ZL, Button::ZL),
            (hid::ZR, Button::ZR),
            (hid::PLUS, Button::Plus),
            (hid::MINUS, Button::Minus),
            (hid::LEFT, Button::DLeft),
            (hid::UP, Button::DUp),
            (hid::RIGHT, Button::DRight),
            (hid::DOWN, Button::DDown),
            (hid::LEFT_SL | hid::RIGHT_SL, Button::SL),
            (hid::LEFT_SR | hid::RIGHT_SR, Button::SR),
        ];
        let single_left = style & hid::STYLE_JOY_LEFT != 0 && style & !hid::STYLE_JOY_LEFT == 0;
        let single_right = style & hid::STYLE_JOY_RIGHT != 0 && style & !hid::STYLE_JOY_RIGHT == 0;
        let rotate = |b: Button| -> Button {
            if single_left {
                // Rail up, stick on the left: Down is the right-hand button.
                match b {
                    Button::DDown => Button::A,
                    Button::DLeft => Button::B,
                    Button::DRight => Button::X,
                    Button::DUp => Button::Y,
                    Button::SL => Button::L,
                    Button::SR => Button::R,
                    other => other,
                }
            } else if single_right {
                match b {
                    Button::B => Button::A,
                    Button::Y => Button::B,
                    Button::A => Button::X,
                    Button::X => Button::Y,
                    Button::SL => Button::L,
                    Button::SR => Button::R,
                    Button::RStick => Button::LStick,
                    other => other,
                }
            } else {
                b
            }
        };
        let mut mask = 0;
        for &(bits, button) in pairs {
            if buttons & bits != 0 {
                mask |= rotate(button).bit();
            }
        }
        let norm = |(x, y): (i32, i32)| (x as f32 / 32767., y as f32 / 32767.);
        let (left, right) = if single_right {
            // A lone right Joy-Con's only stick drives navigation.
            (norm(right), (0., 0.))
        } else {
            (norm(left), norm(right))
        };
        Self {
            buttons: mask,
            left,
            right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Down(Action),
    Up(Action),
    Repeat(Action),
    /// Lines to scroll (positive = up, like a mouse wheel), from the right stick.
    Scroll(f32),
    /// The emergency combination fired: the defaults are in effect (not yet saved).
    Emergency,
}

/// Turns frames of [`Raw`] input into action events.
#[derive(Clone, Debug)]
pub struct Mapper {
    pub cfg: Config,
    /// Effective buttons held last frame (with the stick's virtual directions).
    held: u32,
    /// Newly pressed this frame, for remap capture.
    pub pressed: u32,
    active: [bool; Action::ALL.len()],
    since: [u64; Action::ALL.len()],
    next_repeat: [u64; Action::ALL.len()],
    long_fired: [bool; Action::ALL.len()],
    cancelled: [bool; Action::ALL.len()],
    /// Held across a reset: ignored until released.
    blocked: u32,
    emergency_since: Option<u64>,
    emergency_fired: bool,
    scroll: f32,
    last_ms: Option<u64>,
}

impl Mapper {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg,
            held: 0,
            pressed: 0,
            active: [false; Action::ALL.len()],
            since: [0; Action::ALL.len()],
            next_repeat: [0; Action::ALL.len()],
            long_fired: [false; Action::ALL.len()],
            cancelled: [false; Action::ALL.len()],
            blocked: 0,
            emergency_since: None,
            emergency_fired: false,
            scroll: 0.,
            last_ms: None,
        }
    }
    /// Drops held state (focus loss, resume, overlay closed): nothing stays stuck, and buttons
    /// still down count again only after they are released. Returns Up events for actions
    /// that were active.
    pub fn reset(&mut self, currently_held: u32) -> Vec<Event> {
        let ups = Action::ALL
            .into_iter()
            .filter(|&a| self.active[a as usize] && a.mode() != Mode::Tap && a.mode() != Mode::LongPress)
            .map(Event::Up)
            .collect();
        self.active = [false; Action::ALL.len()];
        self.long_fired = [false; Action::ALL.len()];
        self.cancelled = [false; Action::ALL.len()];
        self.blocked = currently_held;
        self.held = currently_held;
        self.pressed = 0;
        self.scroll = 0.;
        self.emergency_since = None;
        self.emergency_fired = false;
        ups
    }
    pub fn is_active(&self, action: Action) -> bool {
        self.active[action as usize]
    }
    /// The left stick as virtual direction buttons, after the deadzone.
    fn nav_bits(&self, (x, y): (f32, f32)) -> u32 {
        let (x, y) = deadzone((x, y), self.cfg.deadzone);
        let mut bits = 0;
        if x.abs() >= 0.5 || y.abs() >= 0.5 {
            if y.abs() >= x.abs() {
                bits |= if y > 0. { Button::NavUp.bit() } else { Button::NavDown.bit() };
            } else {
                bits |= if x > 0. { Button::NavRight.bit() } else { Button::NavLeft.bit() };
            }
        }
        bits
    }

    pub fn update(&mut self, raw: &Raw, now_ms: u64) -> Vec<Event> {
        let mut events = Vec::new();
        let dt = self
            .last_ms
            .map_or(0., |last| now_ms.saturating_sub(last) as f32 / 1000.)
            .min(0.1);
        self.last_ms = Some(now_ms);

        let now = raw.buttons | self.nav_bits(raw.left);
        self.blocked &= now;
        // Emergency reset first, on physical buttons, before any mapping.
        if raw.buttons & !self.blocked & EMERGENCY_BUTTONS == EMERGENCY_BUTTONS {
            let since = *self.emergency_since.get_or_insert(now_ms);
            // Neither + nor − does its usual thing during the combination.
            for action in Action::ALL {
                if self.cfg.binding(action) & EMERGENCY_BUTTONS != 0
                    && matches!(action.mode(), Mode::Tap | Mode::LongPress)
                {
                    self.cancelled[action as usize] = true;
                }
            }
            if !self.emergency_fired && now_ms.saturating_sub(since) >= EMERGENCY_HOLD_MS {
                self.emergency_fired = true;
                let layout_free = Config::default();
                let keep = (self.cfg.rumble, self.cfg.docked_1080p);
                self.cfg = layout_free;
                (self.cfg.rumble, self.cfg.docked_1080p) = keep;
                events.extend(self.reset(now));
                events.push(Event::Emergency);
                return events;
            }
        } else {
            self.emergency_since = None;
            self.emergency_fired = false;
        }

        let effective = now & !self.blocked;
        self.pressed = effective & !self.held;
        self.held = effective;

        for action in Action::ALL {
            let i = action as usize;
            let mask = self.cfg.binding(action);
            let down = effective & mask != 0;
            let was = self.active[i];
            match action.mode() {
                Mode::Press | Mode::Hold => {
                    if down && !was {
                        events.push(Event::Down(action));
                    } else if !down && was {
                        events.push(Event::Up(action));
                    }
                }
                Mode::Repeat => {
                    if down && !was {
                        events.push(Event::Down(action));
                        self.next_repeat[i] = now_ms + self.cfg.repeat_delay_ms;
                    } else if down && now_ms >= self.next_repeat[i] {
                        events.push(Event::Repeat(action));
                        self.next_repeat[i] = now_ms + self.cfg.repeat_interval_ms;
                    } else if !down && was {
                        events.push(Event::Up(action));
                    }
                }
                Mode::Tap => {
                    if down && !was {
                        self.since[i] = now_ms;
                    } else if !down && was {
                        if !self.cancelled[i]
                            && now_ms.saturating_sub(self.since[i]) < LONG_PRESS_MS
                        {
                            events.push(Event::Down(action));
                        }
                        self.cancelled[i] = false;
                    }
                }
                Mode::LongPress => {
                    if down && !was {
                        self.since[i] = now_ms;
                        self.long_fired[i] = false;
                    } else if down
                        && !self.long_fired[i]
                        && !self.cancelled[i]
                        && now_ms.saturating_sub(self.since[i]) >= LONG_PRESS_MS
                    {
                        self.long_fired[i] = true;
                        events.push(Event::Down(action));
                        // The tap sharing this button must not fire on release.
                        for other in Action::ALL {
                            if other.mode() == Mode::Tap && self.cfg.binding(other) & effective & mask != 0 {
                                self.cancelled[other as usize] = true;
                            }
                        }
                    } else if !down && was {
                        self.cancelled[i] = false;
                    }
                }
            }
            self.active[i] = down;
        }

        // The right stick scrolls like a mouse wheel.
        let (_, y) = deadzone(raw.right, self.cfg.deadzone);
        if y == 0. {
            self.scroll = 0.;
        } else {
            self.scroll += y * self.cfg.scroll_speed * dt;
            let whole = self.scroll.trunc();
            if whole != 0. {
                self.scroll -= whole;
                events.push(Event::Scroll(whole));
            }
        }
        events
    }
}

/// Radial deadzone with rescaling, so movement starts at zero just outside it.
pub fn deadzone((x, y): (f32, f32), zone: f32) -> (f32, f32) {
    let magnitude = x.hypot(y);
    if magnitude <= zone || magnitude == 0. {
        return (0., 0.);
    }
    let scaled = ((magnitude - zone) / (1. - zone)).min(1.);
    (x / magnitude * scaled, y / magnitude * scaled)
}

/// The remap overlay's state: a list of actions and options, navigated with the d-pad and
/// operated with fixed physical buttons (A choose, X clear, B / + close), so it works whatever
/// the bindings are.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub row: usize,
    /// Waiting for the button for this action, since this time.
    pub capturing: Option<(Action, u64)>,
    /// A conflicting capture waiting for confirmation (A) or cancel (B).
    pub conflict: Option<(Action, Button, Vec<Action>)>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Action(Action),
    Preset,
    Layout,
    Deadzone,
    Rumble,
    Docked1080p,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayResult {
    Stay,
    /// Close; save if the config changed.
    Close,
}

pub const CAPTURE_TIMEOUT_MS: u64 = 5000;

impl Overlay {
    pub fn rows() -> Vec<Row> {
        let mut rows = vec![Row::Preset, Row::Layout];
        rows.extend(Action::ALL.into_iter().map(Row::Action));
        rows.extend([Row::Deadzone, Row::Rumble, Row::Docked1080p]);
        rows
    }
    pub fn new() -> Self {
        Self {
            message: format!(
                "{}{} 选择  {}{} 调整  {} 清除  {} 关闭并保存",
                Button::DUp.symbol(),
                Button::DDown.symbol(),
                Button::A.symbol(),
                Button::DRight.symbol(),
                Button::X.symbol(),
                Button::B.symbol()
            ),
            ..Self::default()
        }
    }
    /// Handles one frame's newly pressed physical buttons (`Mapper::pressed`).
    pub fn handle(&mut self, cfg: &mut Config, pressed: u32, now_ms: u64) -> OverlayResult {
        use Button as B;
        if let Some((action, since)) = self.capturing {
            if let Some(button) = Button::lowest(pressed & !NAV) {
                self.capturing = None;
                match cfg.bind(action, button, false) {
                    Ok(()) => {
                        cfg.preset_changed();
                        self.message = format!("「{}」→ {}", action.title(), button.symbol());
                    }
                    Err(BindError::Conflict(others)) => {
                        let names: Vec<_> = others.iter().map(|a| a.title()).collect();
                        self.message = format!(
                            "{} 已用于「{}」：{} 替换  {} 取消",
                            button.symbol(),
                            names.join("、"),
                            B::A.symbol(),
                            B::B.symbol()
                        );
                        self.conflict = Some((action, button, others));
                    }
                    Err(BindError::Essential(lost)) => {
                        self.message = format!("「{}」必须保留按键", lost.title());
                    }
                }
            } else if now_ms.saturating_sub(since) >= CAPTURE_TIMEOUT_MS {
                self.capturing = None;
                self.message = "已取消".into();
            }
            return OverlayResult::Stay;
        }
        if let Some((action, button, _)) = self.conflict.clone() {
            if pressed & B::A.bit() != 0 {
                self.conflict = None;
                self.message = match cfg.bind(action, button, true) {
                    Ok(()) => {
                        cfg.preset_changed();
                        format!("「{}」→ {}", action.title(), button.symbol())
                    }
                    Err(BindError::Essential(lost)) => format!("「{}」必须保留按键", lost.title()),
                    Err(BindError::Conflict(_)) => unreachable!(),
                };
            } else if pressed & B::B.bit() != 0 {
                self.conflict = None;
                self.message = "已取消".into();
            }
            return OverlayResult::Stay;
        }
        let rows = Self::rows();
        if pressed & (B::B.bit() | B::Plus.bit()) != 0 {
            return OverlayResult::Close;
        }
        if pressed & (B::DUp.bit() | B::NavUp.bit()) != 0 {
            self.row = (self.row + rows.len() - 1) % rows.len();
        }
        if pressed & (B::DDown.bit() | B::NavDown.bit()) != 0 {
            self.row = (self.row + 1) % rows.len();
        }
        let step = if pressed & (B::DRight.bit() | B::NavRight.bit() | B::A.bit()) != 0 {
            1
        } else if pressed & (B::DLeft.bit() | B::NavLeft.bit()) != 0 {
            -1
        } else {
            0
        };
        match rows[self.row] {
            Row::Action(action) => {
                if pressed & B::A.bit() != 0 {
                    self.capturing = Some((action, now_ms));
                    self.message = format!("按下「{}」要用的按键（5 秒后取消）", action.title());
                } else if pressed & B::X.bit() != 0 {
                    self.message = match cfg.clear(action) {
                        Ok(()) => {
                            cfg.preset_changed();
                            format!("已清除「{}」", action.title())
                        }
                        Err(_) => format!("「{}」必须保留按键", action.title()),
                    };
                }
            }
            Row::Preset if step != 0 => {
                let i = Preset::ALL.iter().position(|&p| p == cfg.preset).unwrap_or(0) as i32;
                let next = Preset::ALL[(i + step).rem_euclid(Preset::ALL.len() as i32) as usize];
                cfg.apply_preset(next);
                self.message = format!("预设：{}", next.title());
            }
            Row::Layout if step != 0 => {
                cfg.set_layout(match cfg.layout {
                    Layout::Nintendo => Layout::Xbox,
                    Layout::Xbox => Layout::Nintendo,
                });
            }
            Row::Deadzone if step != 0 => {
                cfg.deadzone = (cfg.deadzone + 0.05 * step as f32).clamp(0.05, 0.6);
            }
            Row::Rumble if step != 0 => cfg.rumble = !cfg.rumble,
            Row::Docked1080p if step != 0 => {
                cfg.docked_1080p = !cfg.docked_1080p;
                self.message = "主机模式分辨率在下次启动时生效".into();
            }
            _ => {}
        }
        OverlayResult::Stay
    }
    /// (label, value, selected) for each row.
    pub fn lines(&self, cfg: &Config) -> Vec<(String, String, bool)> {
        let conflicts = cfg.conflicts();
        Self::rows()
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (label, value) = match row {
                    Row::Action(action) => {
                        let mut value = glyphs(cfg.binding(action));
                        if self.capturing.is_some_and(|(a, _)| a == action) {
                            value = "…".into();
                        } else if value.is_empty() {
                            value = "（未设置）".into();
                        }
                        if conflicts.iter().any(|&(a, b, _)| a == action || b == action) {
                            value.push_str("（冲突）");
                        }
                        (action.title().to_owned(), value)
                    }
                    Row::Preset => ("预设".into(), cfg.preset.title().into()),
                    Row::Layout => (
                        "确认键位置".into(),
                        match cfg.layout {
                            Layout::Nintendo => format!("任天堂（{} 确认）", Button::A.symbol()),
                            Layout::Xbox => format!("Xbox（{} 确认）", Button::B.symbol()),
                        },
                    ),
                    Row::Deadzone => ("摇杆死区".into(), format!("{:.0}%", cfg.deadzone * 100.)),
                    Row::Rumble => ("手柄震动".into(), on_off(cfg.rumble)),
                    Row::Docked1080p => ("主机模式 1080p".into(), on_off(cfg.docked_1080p)),
                };
                (label, value, i == self.row)
            })
            .collect()
    }
}

impl Config {
    /// Hand edits keep the preset name but are no longer exactly it; nothing to do yet beyond
    /// keeping the hook in one place for the overlay.
    fn preset_changed(&mut self) {}
}

fn on_off(value: bool) -> String {
    if value { "开" } else { "关" }.into()
}

/// The plain-text symbols of every physical button in `mask` (stick directions shown once).
pub fn glyphs(mask: u32) -> String {
    let mut out = String::new();
    for button in Button::ALL {
        if mask & button.bit() == 0 {
            continue;
        }
        if matches!(button, Button::NavDown | Button::NavLeft | Button::NavRight)
            && mask & Button::NavUp.bit() != 0
        {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(button.symbol());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(buttons: &[Button]) -> Raw {
        Raw {
            buttons: buttons.iter().fold(0, |m, b| m | b.bit()),
            ..Raw::default()
        }
    }

    #[test]
    fn defaults_have_no_conflicts_and_keep_essentials() {
        for preset in Preset::ALL {
            let cfg = Config::preset(preset);
            assert!(cfg.conflicts().is_empty(), "{preset:?}: {:?}", cfg.conflicts());
            assert_eq!(cfg.unbound_essential(), None);
        }
    }

    #[test]
    fn json_round_trip_and_errors() {
        let mut cfg = Config::default();
        cfg.set_layout(Layout::Xbox);
        cfg.deadzone = 0.3;
        cfg.rumble = false;
        let back = Config::from_json(&cfg.to_json()).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.binding(Action::Confirm), Button::B.bit());
        assert!(Config::from_json("{}").is_err());
        let text = cfg.to_json().replace("\"confirm\": [\n      \"B\"\n    ]", "\"confirm\": []");
        assert!(Config::from_json(&text).unwrap_err().contains("必需"));
    }

    #[test]
    fn bind_detects_conflicts_and_protects_essentials() {
        let mut cfg = Config::default();
        assert_eq!(
            cfg.bind(Action::Auto, Button::A, false),
            Err(BindError::Conflict(vec![Action::Confirm]))
        );
        assert_eq!(
            cfg.bind(Action::Auto, Button::A, true),
            Err(BindError::Essential(Action::Confirm))
        );
        cfg.bind(Action::Auto, Button::X, true).unwrap();
        assert_eq!(cfg.binding(Action::HideUi), 0);
        assert_eq!(cfg.binding(Action::Auto), Button::X.bit());
        cfg.bind(Action::Up, Button::ZL, true).unwrap();
        assert_eq!(cfg.binding(Action::Up), Button::ZL.bit() | Button::NavUp.bit());
        assert!(cfg.clear(Action::Back).is_err());
    }

    #[test]
    fn modes_press_hold_repeat_tap_long() {
        let mut m = Mapper::new(Config::default());
        assert_eq!(m.update(&raw(&[Button::A]), 0), vec![Event::Down(Action::Confirm)]);
        assert_eq!(m.update(&raw(&[]), 16), vec![Event::Up(Action::Confirm)]);
        assert_eq!(m.update(&raw(&[Button::DDown]), 100), vec![Event::Down(Action::Down)]);
        assert!(m.update(&raw(&[Button::DDown]), 300).is_empty());
        assert_eq!(m.update(&raw(&[Button::DDown]), 500), vec![Event::Repeat(Action::Down)]);
        assert_eq!(m.update(&raw(&[Button::DDown]), 610), vec![Event::Repeat(Action::Down)]);
        m.update(&raw(&[]), 620);
        // Tap: − quick-saves on a short press.
        assert!(m.update(&raw(&[Button::Minus]), 1000).is_empty());
        assert_eq!(m.update(&raw(&[]), 1200), vec![Event::Down(Action::QuickSave)]);
        // Long press: − opens the remap overlay, and the release does not quick-save.
        m.update(&raw(&[Button::Minus]), 2000);
        assert_eq!(m.update(&raw(&[Button::Minus]), 2900), vec![Event::Down(Action::Remap)]);
        assert!(m.update(&raw(&[]), 3000).is_empty());
        // Hold for fast-forward.
        assert_eq!(m.update(&raw(&[Button::ZR]), 4000), vec![Event::Down(Action::FastForward)]);
        assert!(m.update(&raw(&[Button::ZR]), 5000).is_empty());
        assert_eq!(m.update(&raw(&[]), 5100), vec![Event::Up(Action::FastForward)]);
    }

    #[test]
    fn emergency_reset_after_three_seconds_and_blocks_held_buttons() {
        let mut cfg = Config::default();
        cfg.bind(Action::Confirm, Button::Y, true).unwrap();
        let mut m = Mapper::new(cfg);
        let both = raw(&[Button::Plus, Button::Minus]);
        m.update(&both, 0);
        assert!(!m.update(&both, 2000).contains(&Event::Emergency));
        assert!(m.update(&both, 3000).contains(&Event::Emergency));
        assert_eq!(m.cfg.binding(Action::Confirm), Button::A.bit());
        // Neither the long press nor the tap on − fires afterwards.
        assert!(m.update(&both, 3100).is_empty());
        assert!(m.update(&raw(&[]), 3200).is_empty());
    }

    #[test]
    fn stick_navigation_and_scroll() {
        let mut m = Mapper::new(Config::default());
        let up = Raw { left: (0., 0.9), ..Raw::default() };
        assert_eq!(m.update(&up, 0), vec![Event::Down(Action::Up)]);
        let small = Raw { left: (0., 0.1), ..Raw::default() };
        assert_eq!(m.update(&small, 16), vec![Event::Up(Action::Up)]);
        let mut lines = 0.;
        for t in 1..=60 {
            let tilt = Raw { right: (0., 1.), ..Raw::default() };
            for e in m.update(&tilt, 16 + t * 16) {
                if let Event::Scroll(n) = e {
                    lines += n;
                }
            }
        }
        assert!((9. ..=12.).contains(&lines), "{lines}");
    }

    #[test]
    fn sideways_joycons_rotate() {
        let r = Raw::from_hid(hid::DOWN | hid::LEFT_SL, hid::STYLE_JOY_LEFT, (0, 0), (0, 0));
        assert_eq!(r.buttons, Button::A.bit() | Button::L.bit());
        let r = Raw::from_hid(hid::B | hid::RIGHT_SR, hid::STYLE_JOY_RIGHT, (0, 0), (0, 32767));
        assert_eq!(r.buttons, Button::A.bit() | Button::R.bit());
        assert_eq!(r.left, (0., 1.));
        let r = Raw::from_hid(hid::B, hid::STYLE_HANDHELD, (0, 0), (0, 0));
        assert_eq!(r.buttons, Button::B.bit());
    }

    #[test]
    fn overlay_capture_conflict_and_layout() {
        let mut cfg = Config::default();
        let mut o = Overlay::new();
        let rows = Overlay::rows();
        o.row = rows.iter().position(|r| *r == Row::Action(Action::Auto)).unwrap();
        o.handle(&mut cfg, Button::A.bit(), 0);
        assert!(o.capturing.is_some());
        o.handle(&mut cfg, Button::X.bit(), 100);
        assert!(o.conflict.is_some());
        o.handle(&mut cfg, Button::A.bit(), 200);
        assert_eq!(cfg.binding(Action::Auto), Button::X.bit());
        o.row = rows.iter().position(|r| *r == Row::Layout).unwrap();
        o.handle(&mut cfg, Button::DRight.bit(), 300);
        assert_eq!(cfg.layout, Layout::Xbox);
        assert_eq!(cfg.binding(Action::Confirm), Button::B.bit());
        assert_eq!(o.handle(&mut cfg, Button::Plus.bit(), 400), OverlayResult::Close);
        assert_eq!(o.lines(&cfg).len(), rows.len());
    }

    #[test]
    fn save_keeps_backup_and_load_falls_back() {
        let dir = std::env::temp_dir().join(format!("gamepad-test-{}", std::process::id()));
        let path = dir.join("controller.json");
        let mut cfg = Config::default();
        cfg.save(&path).unwrap();
        cfg.rumble = false;
        cfg.save(&path).unwrap();
        assert!(backup_path(&path).exists());
        std::fs::write(&path, "garbage").unwrap();
        let (loaded, note) = Config::load(&path);
        assert!(loaded.rumble && note.unwrap().contains("备份"));
        std::fs::remove_dir_all(dir).ok();
    }
}
