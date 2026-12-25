//! Keep optional pack management behind a single, quiet settings row.
use super::hd_import::{Control, Status, Tier};
use super::settings_design::{MUTED, color, line, rounded_all_corners};
use super::{Action, Button, Frame, Ui};

impl Ui {
    pub(super) fn draw_hd_entry(&mut self, f: &mut Frame, y: f32, status: Status) {
        let enabled = self.settings.hd_art;
        // Fit the hit area to the current value and arrow. The title and note are passive.
        let width = match (enabled, status) {
            (false, _) | (_, Status::Empty) => 44.,
            (_, Status::Partial(Tier::Mixed) | Status::Complete(Tier::Mixed)) => 138.,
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
            status.label(enabled),
            [text_x, y + 8., width, 28.],
            17.5,
            MUTED,
        );
        if enabled && matches!(status, Status::Partial(_)) {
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
        let quality = f.text.iter().position(|text| text.id == "hd_quality").unwrap();
        let title = f.text.iter().position(|text| text.id == "hd_art_label");
        let mut button = Button::captioned(
            "hd/open", rect, Action::Hd(Control::Open), &mut f.text[title.unwrap_or(quality)],
        );
        button.add_caption(&mut f.text[quality]);
        if let Some(note) = f.text.iter_mut().find(|text| text.id == "hd_incomplete") {
            button.add_caption(note);
        }
        self.buttons.push(button);
    }
}
