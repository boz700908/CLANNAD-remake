//! Keep optional pack management behind a single, quiet settings row.
use super::settings_design::{MUTED, color, line, rounded_all_corners};
use super::{Action, Button, Frame, Ui};

#[derive(Clone, Copy)]
pub(super) enum Tier {
    Double,
    Quad,
    Mixed,
}

impl Tier {
    pub(super) fn current() -> Option<Self> {
        crate::render::hd_art::installed_quality().map(|pack| match pack {
            (_, true) => Self::Mixed,
            (2, _) => Self::Double,
            _ => Self::Quad,
        })
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Double => "高清 · 2×",
            Self::Quad => "高清 · 4×",
            Self::Mixed => "高清 · 2× / 4×",
        }
    }
}

impl Ui {
    pub(super) fn open_hd_quality(&mut self) {
        if self.view != super::View::Settings
            || self.settings_tab != 0
            || self.settings.original_art
            || self.artwork.busy()
            || self.panel.overlay_open()
        {
            return;
        }
        let Some(tier) = Tier::current() else { return };
        self.confirmation.begin_overlay();
        self.panel.hd_quality = Some(tier);
        self.panel.focus = None;
        self.buttons.clear();
    }

    pub(super) fn draw_hd_entry(&mut self, f: &mut Frame, y: f32, tier: Tier) {
        let enabled = self.settings.hd_art;
        // Fit the hit area to the current value and arrow. The title and note are passive.
        let width = match (enabled, tier) {
            (false, _) => 44.,
            (_, Tier::Mixed) => 138.,
            _ => 96.,
        };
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
            if enabled { tier.label() } else { "标准" },
            [text_x, y + 8., width, 28.],
            17.5,
            MUTED,
        );
        let middle = y + 20.;
        let tint = color([46, 80, 66], 0.65 + 0.30 * hover);
        line(f, [x, middle - 5.5], [x + 5.5, middle], tint);
        line(f, [x + 5.5, middle], [x, middle + 5.5], tint);
        let value = f.text.last_mut().expect("drawn quality value");
        let mut button = Button::captioned("hd/open", rect, Action::OpenHd, value);
        // Share the actual row caption instead of adding a second spoken label.
        if let Some(label) = f.text.iter_mut().find(|text| text.id == "hd_art_label") {
            let mut labelled = Button::captioned("hd/open", rect, Action::OpenHd, label);
            labelled.add_caption(f.text.last_mut().expect("drawn quality value"));
            button = labelled;
        }
        if let Some(note) = f.text.iter_mut().find(|text| text.id == "hd_incomplete") {
            button.add_caption(note);
        }
        self.buttons.push(button);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{View, tests::temporary_ui};

    #[test]
    fn quality_entry_fits_value_and_dialog_consumes_back() {
        let (mut ui, path) = temporary_ui("hd-quality");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.menu.tick(1000, false);
        ui.settings.original_art = false;
        for (enabled, tier, width) in [
            (false, Tier::Double, 86.),
            (true, Tier::Quad, 138.),
            (true, Tier::Mixed, 180.),
        ] {
            ui.settings.hd_art = enabled;
            ui.draw_hd_entry(&mut Frame::default(), 240., tier);
            assert_eq!(ui.buttons.last().unwrap().rect, [375., 240., width, 40.]);
            ui.panel.hd_quality = Some(tier);
            ui.frame();
            assert_eq!(ui.buttons.len(), 2);
            assert!(ui.buttons.iter().any(|b| matches!(b.action, Action::SetHd(v) if v == enabled)
                && ui.panel.focus == Some(b.rect)));
            ui.perform(Action::SettingsTab(3));
            assert_eq!(ui.settings_tab, 0);
            ui.perform(Action::Back);
            assert!(!ui.panel.overlay_open());
            assert_eq!(ui.view, View::Settings);
            assert_eq!(ui.settings.hd_art, enabled);
        }
        let _ = std::fs::remove_dir_all(path);
    }
}
