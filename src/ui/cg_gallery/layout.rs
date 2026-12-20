mod controls;
use super::*;
use crate::render::{CG_THUMBNAILS_TEXTURE, TITLE_WORDMARK_TEXTURE};
use crate::ui::settings_design::{color, line};

pub(super) const RAIL: f32 = 266.;
const SCREEN: Rect = [0., 0., 1280., 720.];

struct Palette {
    ink: [u8; 3],
    soft: [u8; 3],
    paper: [u8; 3],
    accent: [u8; 3],
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: [255, 249, 242],
                soft: [237, 222, 217],
                paper: [31, 25, 34],
                accent: [255, 218, 197],
            }
        } else {
            Self {
                ink: [42, 35, 42],
                soft: [78, 62, 72],
                paper: [253, 250, 246],
                accent: [93, 57, 76],
            }
        }
    }
    fn rule(&self) -> [f32; 4] {
        color(self.ink, 0.23)
    }
}
fn word(f: &mut Frame, id: &str, value: &str, r: Rect, size: f32, ink: [u8; 3]) {
    f.text(id, value, r, size, [ink[0], ink[1], ink[2], 255]);
}
fn hot(buttons: &mut Vec<Button>, rect: Rect, c: Control) {
    buttons.push(Button::new(rect, Action::Gallery(c)));
}
fn fit(r: Rect, size: [f32; 2]) -> Rect {
    let scale = (r[2] / size[0]).min(r[3] / size[1]);
    let w = size[0] * scale;
    let h = size[1] * scale;
    [r[0] + (r[2] - w) * 0.5, r[1] + (r[3] - h) * 0.5, w, h]
}
fn thumb(f: &mut Frame, id: &str, r: Rect, alpha: f32) {
    let tile = ALBUM.pictures[id].tile;
    let rows = ALBUM.pictures.len().div_ceil(12);
    f.image(r, CG_THUMBNAILS_TEXTURE, alpha);
    // Inset half a texel so linear filtering cannot bleed in a neighboring print.
    f.quads.last_mut().unwrap().uv = [
        ((tile % 12 * 128) as f32 + 0.5) / (12. * 128.),
        ((tile / 12 * 72) as f32 + 0.5) / (rows as f32 * 72.),
        127. / (12. * 128.),
        71. / (rows as f32 * 72.),
    ];
}
fn arrow(f: &mut Frame, x: f32, y: f32, dir: f32, ink: [u8; 3]) {
    let c = color(ink, 1.);
    f.rect([x - 8., y - 0.7, 16., 1.4], c);
    // Use the antialiased icon for the arrowhead so its two strokes join cleanly.
    let cx = x + 5.5 * dir;
    f.icon(
        [cx - 10., y - 10., 20., 20.],
        crate::render::UiIcon::ChevronDown,
        c,
    );
    let quad = f.quads.last_mut().unwrap();
    quad.rotation = -dir * std::f32::consts::FRAC_PI_2;
    quad.pivot = [cx, y];
}
fn back_button(f: &mut Frame, buttons: &mut Vec<Button>, p: &Palette, full: bool) {
    arrow(f, 1125., 28., -1., p.ink);
    let caption = if full { "返回相簿" } else { "返回特别收录" };
    word(
        f,
        "album.back",
        caption,
        [1145., 16., 125., 32.],
        17.,
        p.ink,
    );
    buttons.push(Button::named("back", caption, [1100., 3., 175., 50.], Action::Back));
}

impl State {
    fn image(&self, f: &mut Frame, bounds: Rect) -> Rect {
        let id = self.current().frames[self.shown()];
        let pic = &ALBUM.pictures[id];
        let fade = self.fade as f32 / DISSOLVE as f32;
        if let Some(old) = self
            .previous
            .filter(|_| !self.compare_key && !self.compare_mouse)
        {
            let prev = &ALBUM.pictures[old];
            f.gallery_picture_in(old, prev.texture, bounds, prev.size, 1.);
            f.gallery_picture_in(id, pic.texture, bounds, pic.size, fade)
        } else {
            f.gallery_picture_in(id, pic.texture, bounds, pic.size, 1.)
        }
    }
    fn backdrop(&self, f: &mut Frame, p: &Palette) {
        let shown = self.current().frames[self.shown()];
        if let Some(old) = self
            .previous
            .filter(|_| !self.compare_key && !self.compare_mouse)
        {
            thumb(f, old, SCREEN, 1.);
            thumb(f, shown, SCREEN, self.fade as f32 / DISSOLVE as f32);
        } else {
            thumb(f, shown, SCREEN, 1.);
        }
        f.frost = Some((f.quads.len(), 0, 1.));
        f.rect(SCREEN, color(p.paper, 0.27));
        let t = self.clock as f32 / 1000.;
        for i in 0..12 {
            let n = i as f32;
            let phase = t * (0.12 + 0.013 * n) + n * 2.4;
            let x = (47. + n * 317. + 18. * phase.sin()).rem_euclid(1270.);
            let y = (750. + n * 137. - t * (4. + (i % 4) as f32)).rem_euclid(765.) - 21.;
            let d = 5. + (i % 5) as f32 * 2.;
            f.background_glow(
                [x - d, y - d, d * 2., d * 2.],
                color([255, 242, 211], 0.28 + 0.18 * phase.cos()),
                false,
            );
            f.background_glow(
                [x - d * 0.24, y - d * 0.24, d * 0.48, d * 0.48],
                color([255, 255, 241], 0.8),
                false,
            );
        }
    }
    fn strip(&self, f: &mut Frame, buttons: &mut Vec<Button>, p: &Palette, bounds: Rect) {
        let group = self.current();
        let frames = self.visible_frames_of(self.group);
        let n = frames.len();
        if n == 0 {
            return;
        }
        let gap = 5.;
        let width = ((bounds[2] - gap * (n - 1) as f32) / n as f32).min(61.);
        let height = width * 9. / 16.;
        let left = bounds[0] + (bounds[2] - (width + gap) * n as f32 + gap) * 0.5;
        for (i, &raw) in frames.iter().enumerate() {
            let id = group.frames[raw];
            let x = left + i as f32 * (width + gap);
            let y = bounds[1] + (bounds[3] - height) * 0.5;
            let r = [x, y, width, height];
            let active = raw == self.shown();
            if active {
                f.rect(
                    [x - 2., y - 2., width + 4., height + 4.],
                    color(p.accent, 1.),
                );
            }
            thumb(f, id, r, if active { 1. } else { 0.81 });
            if self.favorites.contains(id) {
                let d = height.min(16.).min(width);
                f.rect([x + width - d, y, d, d], color(p.paper, 0.96));
                controls::star(f, [x + width - d, y, d, d], true, p);
            }
            if self.seen.contains(id) {
                f.rect(
                    [x + 2., y + height - 4., 5., 2.],
                    color([255, 252, 237], 1.),
                );
            }
            hot(
                buttons,
                [x - 2., bounds[1], width + 4., bounds[3]],
                Control::Frame(raw),
            );
        }
    }
    fn rail(&self, f: &mut Frame, buttons: &mut Vec<Button>, p: &Palette, mouse: (f32, f32)) {
        f.rect([0., 56., RAIL, 664.], color(p.paper, 0.78));
        f.rect([RAIL - 1., 56., 1., 664.], p.rule());
        word(
            f,
            "album.directory",
            "场景目录",
            [19., 70., 130., 34.],
            20.,
            p.ink,
        );
        for (i, delta) in [-1isize, 1].into_iter().enumerate() {
            let x = 193. + i as f32 * 31.;
            let next = self.neighbor_group(delta);
            let tint = color(p.ink, if next.is_some() { 0.90 } else { 0.28 });
            let y = 702.;
            let dy = delta as f32 * 4.;
            line(f, [x + 9., y - dy / 2.], [x + 15., y + dy / 2.], tint);
            line(f, [x + 15., y + dy / 2.], [x + 21., y - dy / 2.], tint);
            if let Some(group) = next {
                hot(buttons, [x, 685., 30., 35.], Control::Group(group));
            }
        }
        let groups = self.visible_groups();
        for (position, row) in groups
            .iter()
            .copied()
            .enumerate()
            .skip(self.offset)
            .take(VISIBLE)
        {
            let g = &ALBUM.groups[row];
            let y = 152. + (position - self.offset) as f32 * 76.;
            let r = [0., y, RAIL - 1., 76.];
            let selected = row == self.group;
            if selected || contains(r, mouse) {
                f.rect(r, color(p.paper, if selected { 0.8 } else { 0.36 }));
                if selected {
                    f.rect([0., y + 4., 3., 64.], color(p.accent, 1.));
                }
            }
            f.rect([14., y, RAIL - 28., 1.], p.rule());
            let first = self.visible_frames_of(row).into_iter().next().unwrap_or(0);
            thumb(f, g.frames[first], [16., y + 12., 79., 45.], 1.);
            word(
                f,
                &format!("album.g{row}"),
                g.title,
                [105., y + 10., 155., 28.],
                17.,
                p.ink,
            );
            let visible = self.visible_frames_of(row).len();
            let seen = g
                .frames
                .iter()
                .filter(|id| self.matches(id) && self.seen.contains(**id))
                .count();
            word(
                f,
                &format!("album.s{row}"),
                &format!("{} 张  ·  已看 {}", visible, seen),
                [106., y + 38., 150., 24.],
                13.,
                p.soft,
            );
            hot(buttons, r, Control::Group(row));
        }
        if groups.len() > VISIBLE {
            let top = 152. + self.offset as f32 / groups.len() as f32 * 532.;
            f.rect(
                [
                    RAIL - 3.,
                    top,
                    2.,
                    532. * VISIBLE as f32 / groups.len() as f32,
                ],
                color(p.ink, 0.42),
            );
        }
        word(
            f,
            "album.seen",
            &format!(
                "{} {} 组　{} 张",
                if self.only_favorites { "收藏" } else { "共" },
                groups.len(),
                ALBUM.pictures.keys().filter(|id| self.matches(id)).count()
            ),
            [18., 689., 174., 28.],
            14.,
            p.soft,
        );
    }
    fn page(&self, f: &mut Frame, buttons: &mut Vec<Button>, p: &Palette, mouse: (f32, f32)) {
        f.rect([0., 0., 1280., 56.], color(p.paper, 0.79));
        f.rect([0., 55., 1280., 1.], p.rule());
        f.image([25., 16., 110., 25.], TITLE_WORDMARK_TEXTURE, 0.88);
        let logo = f.quads.last_mut().unwrap();
        logo.overlay_tint = color(p.ink, 1.);
        logo.bottom_overlay_tint = logo.overlay_tint;
        f.rect([151., 14., 1., 29.], p.rule());
        word(
            f,
            "album.name",
            "CG 鉴赏",
            [170., 13., 170., 35.],
            23.,
            p.ink,
        );
        back_button(f, buttons, p, false);
        if !self.has_content() && !self.filtered() {
            return;
        }
        self.rail(f, buttons, p, mouse);
        if !self.has_content() {
            self.no_matches(f, buttons, p, mouse);
            return;
        }
        let frames = self.visible_frames_of(self.group);
        let bounds = [300., 87., 948., 526.];
        let pic = &ALBUM.pictures[self.id()];
        let size = f
            .original_pack
            .as_ref()
            .and_then(|p| p.key(self.id()).and_then(|k| p.size(k)))
            .unwrap_or(pic.size);
        let r = fit(bounds, size);
        f.rect(
            [r[0] - 5., r[1] - 5., r[2] + 10., r[3] + 10.],
            color(p.paper, 0.9),
        );
        self.image(f, bounds);
        hot(buttons, r, Control::Enlarge);
        if contains(r, mouse) {
            let rect = [r[0] + r[2] - 103., r[1] + r[3] - 39., 93., 29.];
            f.rect(rect, color(p.paper, 0.90));
            word(
                f,
                "album.enlarge",
                "查看大图",
                [rect[0] + 12., rect[1] + 3., 83., 25.],
                15.,
                p.ink,
            );
        }
        let g = self.current();
        f.rect([295., 622., 958., 77.], color(p.paper, 0.85));
        word(
            f,
            "album.title",
            g.title,
            [309., 627., 210., 34.],
            22.,
            p.ink,
        );
        word(
            f,
            "album.section",
            g.section,
            [310., 664., 110., 27.],
            15.,
            p.soft,
        );
        self.strip(f, buttons, p, [512., 636., 501., 46.]);
        word(
            f,
            "album.count",
            &format!(
                "差分  {:02} / {:02}",
                self.visible_position().unwrap_or(0) + 1,
                frames.len()
            ),
            [1094., 631., 145., 26.],
            16.,
            p.ink,
        );
        if frames.len() > 1 {
            word(
                f,
                "album.rotate",
                if self.playing {
                    "Ⅱ  暂停轮播"
                } else {
                    "▷  继续轮播"
                },
                [1094., 661., 145., 26.],
                15.,
                p.soft,
            );
            let caption = f.text.last().unwrap().value.clone();
            buttons.push(Button::named(
                "gallery/Rotate",
                format!(
                    "{caption}，轮播{}",
                    if self.playing {
                        "已开启"
                    } else {
                        "已关闭"
                    }
                ),
                [1084., 656., 160., 40.],
                Action::Gallery(Control::Rotate),
            ));
        }
    }
    fn viewer(&self, f: &mut Frame, buttons: &mut Vec<Button>, p: &Palette, surface: Rect) {
        if self.clean {
            f.rect(SCREEN, [0., 0., 0., 1.]);
            let start = f.quads.len();
            self.image(f, surface);
            for quad in &mut f.quads[start..] {
                quad.placement = crate::render::layout::Placement::Surface;
            }
            hot(buttons, surface, Control::Clean);
            return;
        }
        let group = self.current();
        let frames = self.visible_frames_of(self.group);
        f.rect([0., 0., 1280., 55.], color(p.paper, 0.83));
        word(
            f,
            "album.full.title",
            group.title,
            [28., 10., 310., 38.],
            24.,
            p.ink,
        );
        word(
            f,
            "album.full.section",
            group.section,
            [343., 16., 320., 30.],
            17.,
            p.soft,
        );
        back_button(f, buttons, p, true);
        let r = self.image(f, [73., 63., 1134., 568.]);
        hot(buttons, r, Control::Clean);
        if frames.len() > 1 {
            for (x, d) in [(31., -1), (1247., 1)] {
                f.rect([x - 22., 323., 44., 46.], color(p.paper, 0.66));
                arrow(f, x, 346., d as f32, p.ink);
                hot(buttons, [x - 30., 303., 60., 86.], Control::Step(d));
            }
        }
        f.rect([0., 640., 1280., 80.], color(p.paper, 0.83));
        if frames.len() > 1 {
            let ink = if self.last_frame.is_some() {
                p.ink
            } else {
                p.soft
            };
            word(
                f,
                "album.compare",
                if self.compare_key || self.compare_mouse {
                    "对照中"
                } else {
                    if cfg!(any(target_os = "android", target_os = "ios")) {
                        "按住此处对照"
                    } else {
                        "空格  按住对照"
                    }
                },
                [29., 665., 167., 30.],
                16.,
                ink,
            );
        }
        self.strip(f, buttons, p, [240., 652., 670., 55.]);
        word(
            f,
            "album.full.count",
            &format!(
                "{:02}  /  {:02}",
                self.visible_position().unwrap_or(0) + 1,
                frames.len()
            ),
            [1132., 662., 145., 40.],
            23.,
            p.ink,
        );
    }
}

impl Ui {
    pub(in crate::ui) fn draw_cg_gallery(&mut self, f: &mut Frame) {
        let s = &self.cg_gallery;
        let content = s.has_content();
        let p = Palette::new(content && s.current().dark & (1 << s.shown()) != 0);
        if !content && s.filtered() {
            f.rect(SCREEN, color(p.paper, 1.));
        } else if !content {
            s.empty(f, &mut self.buttons, self.cursor);
        } else if !s.clean {
            s.backdrop(f, &p);
        }
        if s.full && content {
            s.viewer(f, &mut self.buttons, &p, self.surface_bounds);
        } else {
            s.page(f, &mut self.buttons, &p, self.cursor);
        }
        if content || s.filtered() {
            s.controls(f, &mut self.buttons, &p, self.cursor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_typography_follows_ui_settings() {
        let path = std::env::temp_dir().join(format!("gallery-font-{}", std::process::id()));
        let mut s = State::load(&path);
        s.show_locked = true;
        for full in [false, true] {
            s.full = full;
            let mut fonts = crate::fonts::FontPreferences::default();
            fonts.ui_size = 18;
            let mut frame = Frame::with_fonts(fonts);
            let mut buttons = Vec::new();
            let palette = Palette::new(false);
            if full {
                s.viewer(&mut frame, &mut buttons, &palette, SCREEN);
            } else {
                s.page(&mut frame, &mut buttons, &palette, (-1., -1.));
            }
            s.picker = Some((Picker::Version, 0));
            s.controls(&mut frame, &mut buttons, &palette, (-1., -1.));
            s.empty(&mut frame, &mut buttons, (-1., -1.));
            assert!(frame.text.iter().any(|text| text.id == "album.original"));
            for text in &frame.text {
                assert_eq!(text.font, crate::fonts::FontTarget::Ui);
                assert!(
                    (text.effective_size(&frame.fonts) - text.size * 0.9).abs() < 0.001,
                    "{} must follow the UI font preferences",
                    text.id
                );
            }
        }
    }

    #[test]
    fn empty_album_and_picker_do_not_activate_underlying_scenes() {
        let (mut ui, path) = super::super::tests::gallery_ui("empty-picker");
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();
        let frame = ui.frame();
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.value == "目前还没有解锁任何 CG。")
        );
        assert!(
            !frame
                .text
                .iter()
                .any(|t| t.id == "album.directory" || t.id == "album.count")
        );
        assert!(ui.buttons.iter().any(|b| matches!(
            b.action,
            Action::Gallery(Control::Choose(Picker::Scope, true))
        )));
        ui.gallery_control(Control::Choose(Picker::Scope, true));
        ui.gallery_control(Control::Open(Picker::Scope));
        let frame = ui.frame();
        assert!(frame.overlay_start.is_some());
        ui.cg_gallery.tick(INTERVAL, true);
        assert_eq!(ui.cg_gallery.frame, 0);
        ui.gallery_key(&Key::Named(NamedKey::Escape));
        assert!(ui.cg_gallery.picker.is_none());
        assert!(ui.cg_gallery.show_locked);
        ui.gallery_control(Control::Open(Picker::Scope));
        ui.gallery_key(&Key::Named(NamedKey::ArrowUp));
        ui.gallery_key(&Key::Named(NamedKey::Enter));
        assert!(!ui.cg_gallery.has_content());
        assert!(ui.cg_gallery.seen.is_empty());
        let _ = std::fs::remove_dir_all(path);
    }
}
