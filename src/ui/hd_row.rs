//! The HD artwork row has one entry point until a pack is available.
use super::settings::SettingChange;
use super::settings_design::{ACCENT, color, line, rounded_all_corners};
use super::{Action, Button, Frame, TextStyle, Ui};
use glyphon::Weight;

impl Ui {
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
        self.buttons
            .push(Button::named("hd/import", "导入高清素材", rect, action));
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
        self.buttons.push(Button::named(
            "hd/manage",
            format!("管理高清素材，{label}"),
            rect,
            action,
        ));
    }
}
