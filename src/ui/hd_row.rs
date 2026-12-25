//! Keep optional pack management behind a single, quiet settings row.
use super::settings_design::{MUTED, color, line, rounded_all_corners};
use super::{Action, Button, Frame, Ui};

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
    Supplement(u32),
    Upgrade,
    Ready,
}

impl Prompt {
    pub(super) fn label(self, enabled: bool) -> &'static str {
        match self {
            Self::Install => "标准",
            _ if !enabled => "标准",
            Self::Upgrade | Self::Supplement(2) => "高清 · 2×",
            Self::Ready | Self::Supplement(_) => "高清 · 4×",
        }
    }


    #[cfg(target_os = "android")]
    pub(super) fn current() -> Self {
        use crate::render::hd_art;
        match hd_art::installed_scale() {
            None => Self::Install,
            Some(scale) if hd_art::needs_supplement() => Self::Supplement(scale),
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
                crate::render::hd_art::android::request_import(matches!(prompt, Prompt::Supplement(_)))
        {
            self.notify(format!("无法打开文件选择器：{error}"));
        }
        #[cfg(not(target_os = "android"))]
        let _ = (prompt, pick);
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn draw_hd_entry(&mut self, f: &mut Frame, y: f32, status: Prompt, action: Action) {
        let enabled = self.settings.hd_art;
        // Fit the hit area to the current value and arrow. The title and note are passive.
        let width = if enabled && status != Prompt::Install { 96. } else { 44. };
        let left = 375.;
        let text_x = left + 15.;
        let x = text_x + width + 6.;
        let rect = [left, y, x + 21. - left, 40.];
        let hover = self.settings_hover_amount(rect);
        if hover > 0. {
            rounded_all_corners(f, rect, color([248, 255, 244], 0.23 * hover), 8., 0.);
        }
        f.text(
            "hd_quality",
            status.label(enabled),
            [text_x, y + 8., width, 28.],
            17.5,
            MUTED,
        );
        if enabled && matches!(status, Prompt::Supplement(_)) {
            f.text(
                "hd_incomplete",
                "部分缺失",
                [x + 30., y + 10., 92., 26.],
                15.5,
                [103, 81, 48, 255],
            );
        }
        let middle = y + 20.;
        let tint = color([46, 80, 66], 0.65 + 0.30 * hover);
        line(f, [x, middle - 5.5], [x + 5.5, middle], tint);
        line(f, [x + 5.5, middle], [x, middle + 5.5], tint);
        let mut captions = f.text.iter_mut().filter(|text| {
            matches!(text.id.as_str(), "hd_art_label" | "hd_quality" | "hd_incomplete")
        });
        let mut button = Button::captioned("hd/open", rect, action, captions.next().unwrap());
        for text in captions {
            button.add_caption(text);
        }
        self.buttons.push(button);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{View, tests::temporary_ui};
    use super::*;
    use winit::keyboard::{Key, NamedKey};

    #[test]
    #[cfg(feature = "accessibility")]
    fn accessibility_hd_quality_uses_visible_captions_and_reports_direct_changes() {
        let (mut ui, path) = temporary_ui("hd-quality-accessibility");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.settings.original_art = false;
        for prompt in [Prompt::Supplement(2), Prompt::Supplement(4), Prompt::Upgrade, Prompt::Ready] {
            ui.open_hd_prompt(prompt);
            for enabled in [false, true] {
                ui.settings.hd_art = !enabled;
                ui.frame();
                ui.accessibility_test_complete_speech();
                ui.accessibility.output.take_recorded();
                let available = crate::render::hd_art::available();
                ui.perform(Action::SetHd(enabled));
                let frame = ui.frame();
                let actual = if available { enabled } else { !enabled };
                assert_eq!(ui.settings.hd_art, actual, "missing packs must not bypass the real quality guard");
                let boundary = frame.accessible_modal_start.expect("quality modal");
                for high in [false, true] {
                    let id = format!("hd/quality/{high}");
                    let target = ui.accessibility.targets().iter().find(|t| t.id == id).unwrap();
                    let caption = frame.text[boundary..].iter().find(|t| {
                        t.id == if high { "hd_high" } else { "hd_standard" }
                    }).unwrap();
                    assert_eq!(caption.accessible_owner.as_deref(), Some(id.as_str()));
                    assert_eq!(target.name, format!("{}，{}", caption.value,
                        if high == actual { "已选中" } else { "未选中" }));
                }
                assert!(ui.accessibility.targets().iter().all(|t| {
                    !matches!(t.action, Action::SettingsTab(_) | Action::Slider(_))
                }));
                ui.accessibility_test_complete_speech();
                let speech: Vec<_> = ui.accessibility.output.take_recorded().into_iter().filter_map(|effect| {
                    if let clannad_remake::accessibility::speech::Effect::Speak(text) = effect { Some(text) } else { None }
                }).collect();
                if available {
                    assert_eq!(speech.len(), 1);
                    assert!(speech[0].contains("已选中"));
                } else {
                    assert!(speech.is_empty(), "an unavailable quality change must not report success: {speech:?}");
                }
            }
            ui.perform(Action::Back);
        }
        std::fs::remove_dir_all(path).unwrap();
    }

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
            Prompt::Supplement(2),
            Prompt::Supplement(4),
            Prompt::Upgrade,
            Prompt::Ready,
        ] {
            ui.open_hd_prompt(prompt);
            let frame = ui.frame();
            assert_eq!(ui.buttons.len(), if prompt == Prompt::Install { 2 } else { 4 });
            assert!(
                ui.buttons
                    .iter()
                    .any(|b| matches!(b.action, Action::Back) && ui.panel.focus == Some(b.rect))
            );
            assert_eq!(
                frame.text.iter().any(|t| t.value == "完成"),
                prompt != Prompt::Install
            );
            ui.perform(Action::SettingsTab(3));
            assert_eq!(ui.settings_tab, 0);
            ui.settings_key(&Key::Named(NamedKey::Enter));
            assert!(ui.panel.hd_prompt.is_none());
            assert_eq!(ui.view, View::Settings);
        }
        for (status, width) in [(Prompt::Install, 86.), (Prompt::Supplement(2), 138.)] {
            ui.settings.hd_art = true;
            let mut frame = ui.frame();
            ui.draw_hd_entry(&mut frame, 240., status, Action::Ignore);
            assert_eq!(ui.buttons.last().unwrap().rect, [375., 240., width, 40.]);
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
