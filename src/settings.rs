use crate::audio::AudioSettings;
use crate::fonts::TextMode;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, io::Write, path::Path};

/// 副屏纸面的取色方式。
///
/// <p>只影响下屏那层纸，不动上屏演出一根线。`Auto` 从当前场景的主色相里取
/// 一点点染上去——明度和对比度都锁死，所以「染色」不会把纸变成糖纸；
/// `Classic` 是本体那张雾蓝卡片的颜色，色弱或单纯不喜欢动态色时用它；
/// `Night` 是深色页，正文反色，留给玩家自己选。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubscreenTheme {
    #[default]
    Auto,
    Classic,
    Night,
}

impl SubscreenTheme {
    /// 顶栏那个小色块点一下走到的下一个。顺序固定，玩家按两下就能回到原处。
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Classic,
            Self::Classic => Self::Night,
            Self::Night => Self::Auto,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Classic => "classic",
            Self::Night => "night",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub text_speed: f32,
    pub instant_text: bool,
    pub text_mode: TextMode,
    /// Original presets: 140/600 ms, 70/300 ms, 0/100 ms.
    pub auto_speed: usize,
    /// Original scene/window animation timing: normal, half, disabled.
    pub transition_speed: usize,
    pub no_transition_animation: bool,
    pub no_window_animation: bool,
    pub window_opacity: f32,
    pub show_date: bool,
    pub clean_reading: bool,
    /// 掌机双屏：副屏接管阅读（对白、选项、工具栏）时，上屏只留演出。
    /// 副屏没挂上、或这里关掉，上屏照旧画完整的对白框——单屏机永远走这条。
    pub subscreen_reader: bool,
    pub accessibility_reader_handoff: bool,
    /// Preserve the original voice before narrating the displayed dialogue.
    pub accessibility_wait_for_voice: bool,
    /// 副屏纸面的取色方式，见 [`SubscreenTheme`]。
    pub subscreen_theme: SubscreenTheme,
    pub skip_unread: bool,
    pub mark_choices: bool,
    pub hide_spoilers: bool,
    pub wheel_advance: bool,
    pub bindings: crate::bindings::Bindings,
    pub gamepad: clannad_remake::gamepad::Config,
    pub click_skip_transitions: bool,
    pub reduce_cpu: bool,
    pub hd_art: bool,
    pub original_art: bool,
    pub fullscreen: bool,
    pub window_size: usize,
    pub audio: AudioSettings,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            text_speed: 27.,
            instant_text: false,
            text_mode: TextMode::Chinese,
            auto_speed: 1,
            transition_speed: 0,
            no_transition_animation: false,
            no_window_animation: false,
            window_opacity: 0.86,
            show_date: true,
            clean_reading: false,
            subscreen_reader: true,
            accessibility_reader_handoff:true,
            accessibility_wait_for_voice: true,
            subscreen_theme: SubscreenTheme::Auto,
            skip_unread: false,
            mark_choices: true,
            hide_spoilers: true,
            wheel_advance: true,
            bindings: Default::default(),
            gamepad: Default::default(),
            click_skip_transitions: false,
            reduce_cpu: false,
            hd_art: true,
            original_art: false,
            fullscreen: false,
            window_size: 1,
            audio: AudioSettings::default(),
        }
    }
}
pub const WINDOW_SIZES: [(u32, u32); 4] = [(960, 540), (1280, 720), (1600, 900), (1920, 1080)];

impl Settings {
    pub fn normalize(&mut self) {
        self.text_speed = finite_clamp(self.text_speed, 10., 120., 27.);
        self.window_opacity = finite_clamp(self.window_opacity, 0., 1., 0.86);
        self.auto_speed = self.auto_speed.min(2);
        self.transition_speed = self.transition_speed.min(2);
        // Old preset 2 disabled both kinds of animation. Preserve that result
        // while migrating to independently editable scene/window switches.
        if self.transition_speed == 2 {
            self.transition_speed = 0;
            self.no_transition_animation = true;
            self.no_window_animation = true;
        }
        self.window_size = self.window_size.min(WINDOW_SIZES.len() - 1);
        self.audio.normalize();
        self.bindings.normalize();
        self.gamepad.normalize();
    }
    pub fn auto_wait_ms(&self, characters: usize) -> u64 {
        let (per_char, minimum) = [(140, 600), (70, 300), (0, 100)][self.auto_speed.min(2)];
        (characters as u64).saturating_mul(per_char).max(minimum)
    }
    pub fn load(path: &Path) -> Result<Self> {
        let mut settings: Self = read_json(path)?.unwrap_or_default();
        settings.normalize();
        Ok(settings)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        write_json(path, self)
    }
}

pub fn finite_clamp(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .context("设置文件损坏"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("无法读取设置"),
    }
}
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(path.parent().context("设置路径无效")?)?;
    let temporary = path.with_extension("tmp");
    let mut file = fs::File::create(&temporary).context("无法创建设置文件")?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path).context("无法保存设置")
}

/// Separate from saves so loading/rolling back a game cannot erase the read log.
#[derive(Default, Serialize, Deserialize)]
pub struct ReadProgress {
    #[serde(default)]
    pub nodes: BTreeSet<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voice_wait_setting_migrates_and_round_trips_without_losing_opt_out() {
        let default: Settings = serde_json::from_str("{}").unwrap();
        assert!(default.accessibility_wait_for_voice);
        let settings: Settings = serde_json::from_str(r#"{"accessibility_wait_for_voice":false}"#).unwrap();
        let restored: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(!restored.accessibility_wait_for_voice);
    }
    #[test]
    fn spoiler_protection_defaults_on_and_respects_explicit_opt_out() {
        assert!(Settings::default().hide_spoilers);
        assert!(serde_json::from_str::<Settings>("{}").unwrap().hide_spoilers);
        let saved: Settings = serde_json::from_str(r#"{"hide_spoilers":false}"#).unwrap();
        assert!(!saved.hide_spoilers);
    }

    #[test]
    fn legacy_instant_animation_preset_migrates_without_changing_appearance() {
        let mut settings: Settings = serde_json::from_str(r#"{"transition_speed":2}"#).unwrap();
        settings.normalize();
        assert_eq!(settings.transition_speed, 0);
        assert!(settings.no_transition_animation && settings.no_window_animation);
        settings.no_window_animation = false;
        settings.normalize();
        assert!(!settings.no_window_animation);
        assert!(settings.no_transition_animation);
    }

    #[test]
    fn automatic_presets_use_the_original_maximum_wait_rule() {
        let mut settings = Settings::default();
        assert_eq!(settings.auto_wait_ms(1), 300);
        assert_eq!(settings.auto_wait_ms(20), 1400);
        settings.auto_speed = 0;
        assert_eq!(settings.auto_wait_ms(20), 2800);
        settings.auto_speed = 2;
        assert_eq!(settings.auto_wait_ms(20), 100);
    }
    #[test]
    fn settings_normalize_and_round_trip_without_affecting_fonts_or_progress() {
        let path = std::env::temp_dir().join(format!(
            "clannad-settings-{}/settings.json",
            std::process::id()
        ));
        let mut settings = Settings::default();
        settings.text_speed = 900.;
        settings.window_opacity = -1.;
        settings.auto_speed = 99;
        settings.normalize();
        assert_eq!(settings.text_speed, 120.);
        assert_eq!(settings.window_opacity, 0.);
        assert_eq!(settings.auto_speed, 2);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
