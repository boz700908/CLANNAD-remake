//! The HD artwork row has one entry point until a pack is available.
use super::settings::SettingChange;
use super::settings_design::{ACCENT, color, line, rounded_all_corners};
use super::{Action, Button, Frame, TextStyle, Ui};
use glyphon::Weight;

pub(super) fn busy() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::render::hd_art::android::busy()
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prompt {
    Install,
    Supplement,
    Upgrade,
    Ready,
}

impl Prompt {
    #[cfg(target_os = "android")]
    pub(super) fn current() -> Self {
        use crate::render::hd_art;
        match hd_art::installed_scale() {
            None => Self::Install,
            Some(_) if hd_art::needs_supplement() => Self::Supplement,
            Some(2) => Self::Upgrade,
            Some(_) => Self::Ready,
        }
    }
}

impl Ui {
    pub(super) fn open_hd_prompt(&mut self, prompt: Prompt) {
        if self.view != super::View::Settings
            || self.settings_tab != 0
            || self.settings.original_art
            || self.artwork.busy()
            || busy()
            || self.panel.overlay_open()
        {
            return;
        }
        self.confirmation.begin_overlay();
        self.panel.hd_prompt = Some(prompt);
        self.panel.focus = None;
        self.buttons.clear();
    }

    pub(super) fn close_hd_prompt(&mut self, pick: bool) {
        let Some(prompt) = self.panel.hd_prompt.take() else {
            return;
        };
        self.panel.focus = None;
        self.buttons.clear();
        #[cfg(target_os = "android")]
        if pick
            && let Err(error) =
                crate::render::hd_art::android::request_import(prompt == Prompt::Supplement)
        {
            self.notify(format!("无法打开文件选择器：{error}"));
        }
        #[cfg(not(target_os = "android"))]
        let _ = (prompt, pick);
    }

    pub(super) fn hd_install_button(&mut self, f: &mut Frame, y: f32, action: Action) {
        let rect = [375., y, 216., 40.];
        let (_, _, lift) = self.settings_hover_style(rect);
        let top = y - lift;
        let paper = [375., top, 216., 40.];
        rounded_all_corners(
            f,
            paper,
            color([244, 255, 237], 0.62 + lift * 0.13),
            20.,
            0.,
        );
        rounded_all_corners(f, paper, color([47, 114, 86], 0.25), 20., 1.);
        let tint = color([23, 79, 62], 1.);
        line(f, [420., top + 19.5], [434., top + 19.5], tint);
        line(f, [427.5, top + 13.], [427.5, top + 27.], tint);
        f.styled_text(
            "hd_import",
            "导入高清素材",
            [443., top + 8., 130., 29.],
            17.5,
            [23, 79, 62, 255],
            TextStyle {
                weight: Weight::SEMIBOLD,
                ..Default::default()
            },
        );
        self.buttons.push(Button::named("hd/import","导入高清素材",rect,action));
    }

    pub(super) fn hd_status_button(
        &mut self,
        f: &mut Frame,
        y: f32,
        label: &str,
        incomplete: bool,
        action: Action,
    ) {
        let enabled = self.settings.hd_art;
        self.labeled_settings_toggle(
            f,
            "hd_art",
            [375., y, 96., 40.],
            if enabled { "开启" } else { "关闭" },
            enabled,
            Action::Setting(SettingChange::HdArt),
        );
        // Leave separate focus targets for toggling artwork and managing its source.
        let width: f32 = label
            .chars()
            .map(|c| match c {
                ' ' => 4.,
                '×' => 12.,
                '%' => 15.,
                '·' => 10.,
                c if c.is_ascii_digit() => 10.,
                _ => 17.,
            })
            .sum();
        let rect = [472., y, width + 48., 40.];
        let (_, _, lift) = self.settings_hover_style(rect);
        let ink = if incomplete {
            [102, 73, 31, 255]
        } else {
            ACCENT
        };
        f.rect([471., y + 12., 1., 16.], color([51, 101, 76], 0.29));
        f.styled_text(
            "hd_status",
            label,
            [488., y + 9. - lift, width + 12., 28.],
            16.5,
            ink,
            TextStyle {
                weight: Weight::MEDIUM,
                ..Default::default()
            },
        );
        let x = 497. + width + lift;
        let middle = y + 19.5 - lift;
        let tint = color([ink[0], ink[1], ink[2]], 1.);
        line(f, [x, middle - 5.], [x + 5., middle], tint);
        line(f, [x + 5., middle], [x, middle + 5.], tint);
        self.buttons.push(Button::named("hd/manage",format!("管理高清素材，{label}"),rect,action));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{View, tests::temporary_ui};
    use super::*;
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn hd_prompt_uses_safe_defaults_and_consumes_back() {
        let (mut ui, path) = temporary_ui("android-hd-dialog");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.settings.original_art = false;
        ui.menu.tick(1000, false);
        for prompt in [
            Prompt::Install,
            Prompt::Supplement,
            Prompt::Upgrade,
            Prompt::Ready,
        ] {
            ui.open_hd_prompt(prompt);
            let frame = ui.frame();
            assert_eq!(ui.buttons.len(), 2);
            assert!(
                ui.buttons
                    .iter()
                    .any(|b| matches!(b.action, Action::Back) && ui.panel.focus == Some(b.rect))
            );
            assert_eq!(
                frame.text.iter().any(|t| t.value == "完成"),
                prompt == Prompt::Ready
            );
            ui.perform(Action::SettingsTab(3));
            assert_eq!(ui.settings_tab, 0);
            ui.settings_key(&Key::Named(NamedKey::Enter));
            assert!(ui.panel.hd_prompt.is_none());
            assert_eq!(ui.view, View::Settings);
        }
        ui.open_hd_prompt(Prompt::Ready);
        ui.settings_key(&Key::Named(NamedKey::Escape));
        assert!(ui.panel.hd_prompt.is_none());
        assert_eq!(ui.view, View::Settings);
        ui.settings.original_art = true;
        ui.open_hd_prompt(Prompt::Ready);
        assert!(ui.panel.hd_prompt.is_none());
        let _ = std::fs::remove_dir_all(path);
    }
}
