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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::View;

    #[test]
    fn hd_row_uses_its_rendered_title_quality_and_note_as_one_stop() {
        let (mut ui, path) = crate::ui::tests::temporary_ui("hd-row-caption-ownership");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.settings.original_art = false;
        let baseline = ui.frame();
        let title = baseline.text.iter().find(|text| text.id == "hd_art_label").unwrap().clone();
        let row_y = ui.buttons.iter().find(|button|
            matches!(button.action, Action::Hd(Control::Open))).unwrap().rect[1];
        for enabled in [false, true] {
            ui.settings.hd_art = enabled;
            for status in [Status::Empty, Status::Partial(Tier::Double),
                           Status::Partial(Tier::Mixed), Status::Partial(Tier::Quad),
                           Status::Complete(Tier::Double), Status::Complete(Tier::Mixed),
                           Status::Complete(Tier::Quad)] {
                let mut frame = Frame::default();
                frame.text.push(title.clone());
                ui.buttons.clear();
                ui.panel.sliders.clear();
                ui.accessibility.choice_groups.clear();
                ui.draw_hd_entry(&mut frame, row_y, status);
                assert_eq!(ui.buttons.len(), 1);
                let button = &ui.buttons[0];
                assert!(matches!(button.action, Action::Hd(Control::Open)));
                let (id, name) = button.semantic.as_ref().unwrap();
                assert_eq!(id, "hd/open");
                let expected = frame.text.iter().map(|text| text.value.clone()).collect::<Vec<_>>().join("，");
                assert_eq!(name, &expected);
                assert!(frame.text.iter().all(|text| text.accessible_owner.as_deref() == Some(id.as_str())));
                if cfg!(feature = "accessibility") {
                    ui.accessibility_frame(&mut frame);
                    assert_eq!(ui.accessibility.targets().len(), 1,
                        "a rendered row caption became an unrelated focus stop");
                    assert_eq!(ui.accessibility.targets()[0].id, "hd/open");
                    assert_eq!(ui.accessibility.targets()[0].name, expected);
                }
            }
        }
        std::fs::remove_dir_all(path).unwrap();
    }
}
