//! The title and the collection share one grove throughout the paper transition.
use super::settings_design::{color, line, rounded_all_corners};
use super::*;
use crate::{
    fonts::TITLE_MENU_FACE,
    render::{TITLE_BACKGROUND_TEXTURE, TITLE_WORDMARK_TEXTURE, UiIcon, scene_texture},
};
use winit::keyboard::{Key, NamedKey};

pub(super) const SERIF: &str = "Noto Serif CJK SC";
pub(super) const ROMAN: &str = "EB Garamond";
pub(super) const GREEN: [u8; 3] = [38, 72, 62];
pub(super) const MUTED_GREEN: [u8; 3] = [85, 108, 93];
const EDGE: f32 = 716.8;
const ROW_HEIGHT: f32 = 60.;
const ROW_TOP: f32 = 312.;
const ENTRIES: [(Action, Option<&str>, &str, &str); 6] = [
    (Action::Open(View::MusicRoom), Some("音乐鉴赏"), "Music Room", "BG303"),
    (Action::Open(View::CgGallery), Some("CG 鉴赏"), "CG Gallery", "FGKT01A"),
    (Action::Open(View::AfterStoryConfirm), None, "After Story", "BG315"),
    (Action::Open(View::Credits), Some("制作人员"), "Staff", "uphill"),
    (Action::Open(View::Achievements), Some("本地成就"), "Achievements", "grove"),
    (Action::Open(View::LegacyImport), Some("存档管理"), "Save Data", "uphill"),
];

fn row(index: usize) -> Rect {
    [782., ROW_TOP + index as f32 * ROW_HEIGHT, 432., ROW_HEIGHT]
}

#[derive(Default)]
pub(super) struct State {
    pub progress: f32,
    focus: Option<usize>,
    scenery: [f32; ENTRIES.len()],
}

pub(super) fn label(
    f: &mut Frame,
    id: &str,
    value: &str,
    rect: Rect,
    size: f32,
    face: &'static str,
    rgb: [u8; 3],
    alpha: f32,
) {
    ui_label(f, id, value, rect, size, rgb, alpha);
    f.text.last_mut().unwrap().set_fixed_font(face);
}
fn ui_label(f: &mut Frame, id: &str, value: &str, rect: Rect, size: f32, rgb: [u8; 3], alpha: f32) {
    f.text(
        id,
        value,
        rect,
        size,
        [rgb[0], rgb[1], rgb[2], (alpha * 255.) as u8],
    );
}
pub(super) fn cover(f: &mut Frame, resource: &str, rect: Rect, anchor: f32, alpha: f32) {
    if alpha <= 0. {
        return;
    }
    // Opening shots use built-in scene textures, outside the chapter art index.
    let size = [1672., 941.];
    let grove = (TITLE_BACKGROUND_TEXTURE, size);
    let (texture, size) = match resource {
        "grove" => grove,
        "uphill" => (scene_texture(Scene::Uphill), size),
        "nagisa-a" => (scene_texture(Scene::NagisaA), size),
        id => clannad_remake::assets::art(id).map_or(grove, |art| (art.texture, art.size)),
    };
    let scale = (rect[2] / size[0]).max(rect[3] / size[1]);
    let w = rect[2] / (scale * size[0]);
    let h = rect[3] / (scale * size[1]);
    f.image(rect, texture, alpha);
    f.quads.last_mut().unwrap().uv = [(1. - w) * anchor, (1. - h) * 0.5, w, h];
}
pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Ui {
    pub(super) fn collection_page(&self) -> Option<crate::render::CollectionPage> {
        use crate::render::CollectionPage;
        // Both overlays animate over Extras without a full-page dissolve.
        if self.settings.no_window_animation || matches!(self.view, View::AfterStoryConfirm | View::LegacyImport) {
            return None;
        }
        if self.view == View::Extras {
            return Some(CollectionPage::Index);
        }
        // Some of these pages can also open from the story or first-run setup.
        if self.navigation.last() == Some(&View::Extras)
            && ENTRIES.iter().any(|(action, ..)| matches!(action, Action::Open(v) if *v == self.view))
        {
            return Some(CollectionPage::Detail);
        }
        None
    }

    pub(super) fn collection_view_changed(&mut self, before: View) {
        if before == View::MusicRoom {
            self.leave_music_room();
        }
        match self.view {
            View::Extras => {
                if before == View::Title {
                    self.extras = State::default();
                    if self.settings.no_window_animation {
                        self.extras.progress = 1.;
                    }
                } else {
                    self.extras.progress = 1.;
                    self.extras.focus = ENTRIES.iter().position(
                        |(action, ..)| matches!(action, Action::Open(view) if *view == before),
                    );
                }
            }
            View::LegacyImport if before == View::Extras => self.extras.progress = 1.,
            View::MusicRoom => self.enter_music_room(),
            View::CgGallery => self.enter_cg_gallery(),
            View::Title if matches!(before, View::Extras | View::Timeline) => {
                self.focus_title_view(before);
                if self.settings.no_window_animation {
                    self.extras.progress = 0.;
                }
            }
            _ => self.extras.progress = 0.,
        }
    }
    pub(super) fn tick_collection(&mut self, elapsed: u64) {
        if self.view == View::CgGallery {
            self.cg_gallery
                .tick(elapsed, !self.settings.no_window_animation);
            return;
        }
        if self.view == View::MusicRoom {
            self.tick_music_room(elapsed);
            return;
        }
        let opening = self.view == View::Extras;
        if !opening && !(self.view == View::Title && self.extras.progress > 0.) {
            return;
        }
        let step = if self.settings.no_window_animation {
            1.
        } else {
            elapsed as f32 / if opening { 600. } else { 350. }
        };
        self.extras.progress =
            (self.extras.progress + if opening { step } else { -step }).clamp(0., 1.);
        for (i, alpha) in self.extras.scenery.iter_mut().enumerate() {
            let target = f32::from(opening && self.extras.focus == Some(i));
            let delta = if self.settings.no_window_animation {
                1.
            } else {
                elapsed as f32 / 550.
            };
            *alpha += (target - *alpha).clamp(-delta, delta);
        }
    }
    pub(super) fn collection_pointer(&mut self, pointer: (f32, f32)) {
        if self.view == View::Extras && self.extras.progress >= 1. {
            self.extras.focus = (0..ENTRIES.len()).find(|&index| contains(row(index), pointer));
        } else if self.view == View::MusicRoom {
            self.music_drag(pointer);
        }
    }
    pub(super) fn collection_key(&mut self, key: &Key) -> Option<Signal> {
        if self.view == View::CgGallery {
            return self.gallery_key(key);
        }
        if self.view == View::MusicRoom {
            return self.music_key(key);
        }
        if self.view == View::Achievements {
            return self.achievement_key(key);
        }
        if self.view == View::Title && self.extras.progress > 0. {
            return Some(Signal::None);
        }
        if self.view != View::Extras {
            return None;
        }
        if self.extras.progress < 1. && !matches!(key, Key::Named(NamedKey::Escape)) {
            return Some(Signal::None);
        }
        match key {
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                let up = matches!(key, Key::Named(NamedKey::ArrowUp));
                let len = ENTRIES.len();
                self.extras.focus = Some(match (self.extras.focus, up) {
                    (None, false) => 0,
                    (None, true) => len - 1,
                    (Some(i), false) => (i + 1) % len,
                    (Some(i), true) => (i + len - 1) % len,
                });
                Some(Signal::None)
            }
            Key::Named(NamedKey::Space | NamedKey::Enter) => {
                Some(self.perform(ENTRIES[self.extras.focus.unwrap_or(0)].0.clone()))
            }
            _ => None,
        }
    }
    pub(super) fn draw_extras(&mut self, f: &mut Frame) {
        use crate::render::layout::Placement;
        let t = self.extras.progress;
        let opening = self.view == View::Extras;
        let pan = smooth(t);
        let edge = 1280. - (1280. - EDGE) * pan;
        let [left, top, width, height] = self.surface_bounds;
        let right = left + width;
        let bottom = top + height;
        self.draw_title_background(f);
        for q in &mut f.quads {
            q.rect[0] -= 0.35 * (1280. - edge);
        }
        let scenery_start = f.quads.len();
        for (i, &(_, _, _, resource)) in ENTRIES.iter().enumerate() {
            cover(
                f,
                resource,
                [left, top, edge - left, height],
                0.5,
                self.extras.scenery[i] * pan,
            );
        }
        f.vertical_gradient(
            [left, 525., edge - left, bottom - 525.],
            color([21, 57, 52], 0.),
            color([21, 57, 52], 0.55 * pan),
        );
        for q in &mut f.quads[scenery_start..] {
            q.placement = Placement::Surface;
        }
        f.canvas_image([53., 642., 163., 37.], TITLE_WORDMARK_TEXTURE, pan);
        let logo = f.quads.last_mut().unwrap();
        logo.overlay_tint = color([251, 248, 231], 1.);
        logo.bottom_overlay_tint = logo.overlay_tint;
        if t < 1. {
            let chrome = if opening {
                1. - smooth(t / 0.25)
            } else {
                1. - smooth(t / 0.47)
            };
            let choice = if opening {
                1. - smooth((t - 0.1) / 0.25)
            } else {
                chrome
            };
            self.title_layers(f, chrome, choice, false);
        }
        let x = edge - EDGE;
        let paper_start = f.quads.len();
        f.horizontal_gradient(
            [edge, top, right.max(1280.) - EDGE, height],
            color([228, 234, 216], 1.),
            color([250, 249, 239], 1.),
        );
        f.rect([edge, top, 4., height], color([66, 91, 73], 1.));
        f.rect([edge + 5., top, 1., height], color([181, 157, 105], 1.));
        f.rect([782. + x, top, 21., 36. - top], color([112, 136, 118], 1.));
        for q in &mut f.quads[paper_start..] {
            q.placement = Placement::Surface;
        }
        let ink = if opening {
            smooth((t - 0.58) / 0.42)
        } else {
            smooth((t - 0.72) / 0.28)
        };
        if ink <= 0. {
            return;
        }
        let dx = x + 9. * (1. - ink);
        ui_label(
            f,
            "extras.back",
            "←  返回标题",
            [1128. + x, 38., 132., 40.],
            16.,
            MUTED_GREEN,
            ink,
        );
        label(
            f,
            "extras.heading",
            "Extras",
            [781. + dx, 141., 450., 142.],
            99.,
            TITLE_MENU_FACE,
            GREEN,
            ink,
        );
        ui_label(
            f,
            "extras.cn",
            "特别收录",
            [785. + dx, 268., 170., 40.],
            24.,
            GREEN,
            ink,
        );
        f.rect([902. + dx, 287., 45., 1.], color([155, 129, 76], ink));
        for (i, (action, cn, en, _)) in ENTRIES.into_iter().enumerate() {
            let r = row(i);
            let y = r[1] - 4.;
            let tint = color(MUTED_GREEN, ink);
            f.rect([r[0] + dx, r[1], r[2], 1.], color([197, 207, 185], ink));
            if i == 0 {
                for diameter in [31., 12., 3.] {
                    rounded_all_corners(
                        f,
                        [
                            802. + dx - diameter / 2.,
                            y + 39. - diameter / 2.,
                            diameter,
                            diameter,
                        ],
                        tint,
                        diameter / 2.,
                        1.4,
                    );
                }
            } else if matches!(action, Action::Open(View::CgGallery)) {
                let x = 786. + dx;
                f.rect([x, y + 27., 32., 1.], tint);
                f.rect([x, y + 27., 1., 23.], tint);
                f.rect([x, y + 50., 32., 1.], tint);
                f.rect([x + 32., y + 27., 1., 24.], tint);
                line(f, [x + 3., y + 46.], [x + 13., y + 36.], tint);
                line(f, [x + 13., y + 36.], [x + 22., y + 45.], tint);
            } else if matches!(action, Action::Open(View::AfterStoryConfirm)) {
                let x = 791. + dx;
                line(f, [x, y + 25.], [x, y + 51.], tint);
                line(f, [x, y + 25.], [x + 23., y + 38.], tint);
                line(f, [x + 23., y + 38.], [x, y + 51.], tint);
            } else if matches!(action, Action::Open(View::Achievements)) {
                achievements::icon(f, "light", [785. + dx, y + 22., 34., 34.], tint);
            } else if matches!(action, Action::Open(View::LegacyImport)) {
                f.icon([783. + dx, y + 20., 38., 38.], UiIcon::ImportSaves, tint);
            } else {
                for side in [0., 1.] {
                    let left = 786. + dx + side * 15.;
                    for (a, b) in [
                        ([left, y + 27.], [left + 15., y + 28.]),
                        ([left, y + 46.], [left + 15., y + 47.]),
                        ([left, y + 27.], [left, y + 46.]),
                        ([left + 15., y + 28.], [left + 15., y + 47.]),
                    ] {
                        line(f, a, b, tint);
                    }
                }
            }
            let tx = 843. + dx + 4. * self.extras.scenery[i];
            if let Some(cn) = cn {
                ui_label(
                    f,
                    &format!("extras.cn{i}"),
                    cn,
                    [tx, y + 8., 300., 41.],
                    25.,
                    GREEN,
                    ink,
                );
                ui_label(
                    f,
                    &format!("extras.en{i}"),
                    en,
                    [tx, y + 40., 300., 23.],
                    18.,
                    MUTED_GREEN,
                    ink,
                );
            } else {
                let size = 32.;
                let height = size * 1.5;
                label(
                    f,
                    &format!("extras.title{i}"),
                    en,
                    [tx, r[1] + (r[3] - height) / 2., 300., height],
                    size,
                    ROMAN,
                    GREEN,
                    ink,
                );
            }
            line(f, [1200. + dx, y + 34.], [1205. + dx, y + 39.], tint);
            line(f, [1205. + dx, y + 39.], [1200. + dx, y + 44.], tint);
            if opening && t >= 1. {
                self.buttons.push(Button::named(
                    format!("extras/{i}"),
                    cn.unwrap_or(en),
                    r,
                    action,
                ));
            }
        }
        f.rect(
            [
                782. + dx,
                ROW_TOP + ENTRIES.len() as f32 * ROW_HEIGHT,
                432.,
                1.,
            ],
            color([197, 207, 185], ink),
        );
        if opening && t >= 1. {
            self.buttons.push(Button::named(
                "extras/back",
                "返回标题",
                [1112., 25., 149., 55.],
                Action::Back,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_extras_and_full_pages_take_part_in_the_dissolve() {
        use crate::render::CollectionPage;
        let (mut ui, directory) = super::super::tests::temporary_ui("extras-navigation");
        ui.settings.no_window_animation = false;
        assert_eq!(ui.frame().collection_page, None);
        ui.perform(Action::Open(View::Extras));
        ui.tick_collection(600);
        for target in [
            View::MusicRoom,
            View::CgGallery,
            View::Credits,
            View::Achievements,
        ] {
            assert_eq!(ui.frame().collection_page, Some(CollectionPage::Index));
            ui.perform(Action::Open(target));
            assert_eq!(ui.frame().collection_page, Some(CollectionPage::Detail));
            ui.perform(Action::Back);
            assert_eq!(ui.view, View::Extras);
        }
        ui.perform(Action::Open(View::AfterStoryConfirm));
        assert_eq!(ui.view, View::AfterStoryConfirm);
        assert_eq!(ui.frame().collection_page, None);
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::Extras);
        ui.perform(Action::Open(View::LegacyImport));
        let frame = ui.frame();
        assert_eq!(frame.collection_page, None);
        assert!(frame.frost.is_some());
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::Extras);
        ui.settings.no_window_animation = true;
        assert_eq!(ui.frame().collection_page, None);
        ui.perform(Action::Open(View::LegacyImport));
        assert_eq!(ui.frame().collection_page, None);
        ui.perform(Action::Back);
        ui.perform(Action::Back);
        ui.settings.no_window_animation = false;
        ui.perform(Action::Open(View::LegacyImport));
        assert_eq!(ui.frame().collection_page, None);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn missing_catalog_cover_uses_the_grove() {
        let mut frame = Frame::default();
        cover(&mut frame, "missing-cover", [0., 0., 128., 72.], 0.5, 1.);
        assert_eq!(frame.quads[0].texture, TITLE_BACKGROUND_TEXTURE);
    }

    #[test]
    fn extras_uses_a_single_centered_after_story_title_and_localized_ui_labels() {
        let (mut ui, directory) = super::super::tests::temporary_ui("extras-ui-font");
        ui.settings.no_window_animation = true;
        ui.font_preferences.ui = "Noto Sans CJK SC".into();
        ui.font_preferences.ui_size = 18;
        ui.perform(Action::Open(View::Extras));
        ui.extras.progress = 1.;
        let frame = ui.frame();
        let after = ui
            .buttons
            .iter()
            .find(|button| matches!(button.action, Action::Open(View::AfterStoryConfirm)))
            .unwrap()
            .rect;
        let mut titles = frame
            .text
            .iter()
            .filter(|text| contains(after, (text.rect[0], text.rect[1])));
        let title = titles.next().unwrap();
        assert_eq!(title.value, "After Story");
        assert!(titles.next().is_none());
        assert_eq!(title.effective_size(&frame.fonts), title.size);
        assert_eq!(title.rect[1] + title.rect[3] / 2., after[1] + after[3] / 2.);
        let first = frame
            .text
            .iter()
            .find(|text| text.id == "extras.cn0")
            .unwrap();
        assert_eq!(title.rect[0], first.rect[0]);
        assert!(title.size > first.size);
        for text in frame.text.iter().filter(|text| {
            text.id.starts_with("extras.cn")
                || text.id.starts_with("extras.en")
                || text.id == "extras.back"
        }) {
            assert_eq!(text.font, crate::fonts::FontTarget::Ui);
            assert!(
                (text.effective_size(&frame.fonts) - text.size * 0.9).abs() < 0.001,
                "{} must follow the UI size instead of a fixed design font",
                text.id
            );
        }
        let mut icon = Frame::default();
        icon.icon([0., 0., 38., 38.], UiIcon::ImportSaves, [1.; 4]);
        assert!(
            frame
                .quads
                .iter()
                .any(|quad| quad.texture == icon.quads[0].texture && quad.uv == icon.quads[0].uv)
        );
        assert!(
            ui.buttons
                .iter()
                .any(|button| matches!(button.action, Action::Open(View::LegacyImport)))
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
