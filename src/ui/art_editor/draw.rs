use super::super::{
    confirm::paper::label_at,
    menu::portrait_bounds,
    settings_design::{color, line, rounded_all_corners as rounded},
};
use super::*;
use crate::render::{CONFIRM_TEXTURE, EDIT_PREVIEW_TEXTURE, UiIcon};

mod settings;
mod widgets;
use widgets::Icon;

pub(super) const LINES: usize = 5;
type Rgb = [u8; 3];
const INK: Rgb = [39, 62, 68];
const PINE: Rgb = [48, 109, 99];
const MUTED: Rgb = [88, 111, 112];
const AMBER: Rgb = [135, 76, 21];
const PAPER: Rgb = [255, 252, 246];
const WHITE: Rgb = [255; 3];
const FULL: Rect = [0., 0., 1., 1.];

struct Canvas<'a> {
    f: &'a mut Frame,
    buttons: &'a mut Vec<Button>,
    cursor: (f32, f32),
    focus: Option<Control>,
    hover: Option<(Control, Instant)>,
    hovered: Option<Control>,
    animate: bool,
}
fn shorten(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(n - 1).collect::<String>())
    }
}
fn contain([x, y, w, h]: Rect, [a, b]: [f32; 2]) -> Rect {
    let s = (w / a).min(h / b);
    [x + (w - a * s) * 0.5, y + (h - b * s) * 0.5, a * s, b * s]
}
fn kind(a: Asset) -> &'static str {
    if a.resource.starts_with("CG") {
        "立绘"
    } else if a.resource.starts_with("BG") {
        "背景"
    } else {
        "CG"
    }
}
fn dimensions(a: Asset) -> String {
    format!("{:.0} × {:.0} px", a.size[0], a.size[1])
}

impl Canvas<'_> {
    fn text(&mut self, r: Rect, s: impl Into<String>, size: f32, rgb: Rgb, left: bool) {
        let [x, y, w, h] = r;
        let height = size * 1.55;
        label_at(
            self.f,
            format!("art_{}", self.f.text.len()),
            s,
            [x, y + (h - height) * 0.5, w, height],
            size,
            rgb,
            size > 19.,
        );
        self.f.text.last_mut().unwrap().style.centered = !left;
    }
    fn target(&mut self, r: Rect, c: Control) -> f32 {
        let caption = match c {
            Control::Back => "返回",
            Control::Close => "关闭",
            Control::More => "更多",
            Control::Step(d) => if d < 0 { "上一项" } else { "下一项" },
            _ => "",
        };
        let button = if caption.is_empty() { Button::new(r, Action::Customize(c)) }
            else { Button::named(format!("art/{c:?}"), caption, r, Action::Customize(c)) };
        self.buttons.push(button);
        if !self
            .focus
            .map_or_else(|| contains(r, self.cursor), |f| f == c)
        {
            return 0.;
        }
        self.hovered = Some(c);
        if !self.animate {
            return 1.;
        }
        let elapsed = self
            .hover
            .filter(|(prev, _)| *prev == c)
            .map_or(0., |(_, since)| since.elapsed().as_secs_f32());
        1. - 0.85 * (1. - elapsed / 0.16).max(0.).powi(3)
    }
    fn bind_caption(&mut self, control: Control) {
        let id = format!("art/{control:?}");
        let end = self.f.text.len().saturating_sub(1);
        let bound = self.f.text[..end].iter().any(|text| text.accessible_owner.as_deref() == Some(&id));
        let text = self.f.text.last_mut().expect("art control caption");
        if let Some(button) = self.buttons.iter_mut().rev().find(|button| {
            matches!(button.action, Action::Customize(c) if c == control)
        }) {
            if bound { button.add_caption(text); }
            else { *button = Button::captioned(id, button.rect, button.action.clone(), text); }
        }
    }
    fn card(&mut self, r: Rect) {
        self.buttons.clear();
        self.f.begin_modal();
        self.buttons.push(Button::pointer_area([0., 0., 1280., 720.], Action::Back));
        self.buttons.push(Button::pointer_area(r, Action::Ignore));
        let [x, y, w, h] = r;
        for (d, a) in [(12., 0.035), (6., 0.06), (2., 0.08)] {
            rounded(
                self.f,
                [x - d, y + 5. - d, w + 2. * d, h + 2. * d],
                color([13, 44, 35], a),
                9. + d,
                0.,
            );
        }
        rounded(self.f, r, color(PAPER, 0.99), 9., 0.);
        self.f.quads.last_mut().unwrap().bottom_tint = color([246, 250, 245], 0.99);
        rounded(self.f, r, color(WHITE, 0.88), 9., 1.);
    }
    fn image(&mut self, r: Rect, texture: usize, uv: Rect) {
        self.f.image(r, texture, 1.);
        let q = self.f.quads.last_mut().unwrap();
        q.standard_art = true;
        q.uv = uv;
    }
    fn checker(&mut self, [x, y, w, h]: Rect) {
        self.f.rect([x, y, w, h], color([246, 248, 245], 1.));
        let tile = 14.;
        for j in 0..(h / tile).ceil() as usize {
            for i in ((j % 2)..(w / tile).ceil() as usize).step_by(2) {
                let (u, v) = (tile * i as f32, tile * j as f32);
                self.f.rect(
                    [x + u, y + v, tile.min(w - u), tile.min(h - v)],
                    color([231, 237, 233], 1.),
                );
            }
        }
    }
    fn crop(&mut self, a: Asset, mut dest: Rect, index: usize) {
        let [sw, sh] = a.size;
        let ratio = dest[2] / dest[3];
        let uv = if let Some([sx, sy, bw, bh]) = portrait_bounds(a.resource) {
            let pastel = if index % 2 == 0 {
                [255, 232, 219]
            } else {
                [239, 232, 245]
            };
            rounded(self.f, dest, color(pastel, 1.), 4., 0.);
            // Frame the face by height. A wider tile must not crop the chin
            // (or even the eyes) on a tall, transparent portrait canvas.
            let h = (bh * 0.62).max(bw * 0.70).min(sh);
            let w = (h * ratio).min(sw);
            dest = contain(dest, [w, h]);
            [
                (sx + bw * 0.5 - w * 0.5).clamp(0., sw - w) / sw,
                (sy + bh * 0.13).clamp(0., (sh - h).max(0.)) / sh,
                w / sw,
                h / sh,
            ]
        } else {
            let w = (sh * ratio / sw).min(1.);
            let h = (sw / ratio / sh).min(1.);
            [(1. - w) * 0.5, (1. - h) * 0.5, w, h]
        };
        self.image(dest, a.texture, uv);
        let q = self.f.quads.last_mut().unwrap();
        q.shape = 4.;
        q.rounding = [4., 0.];
    }
    fn thumb(&mut self, a: Asset, r: Rect, index: usize, selected: bool, changed: bool) {
        let [x, y, w, h] = r;
        let hot = self.target(r, Control::Select(index));
        self.buttons.last_mut().unwrap().semantic = Some((format!("art/{:?}", Control::Select(index)),
            format!("{}，{}{}{}", name(a), a.resource,
                if selected { "，已选中" } else { "" },
                if changed { "，已自定义" } else { "" })));
        self.crop(a, r, index);
        if !selected {
            rounded(self.f, r, color(PAPER, 0.20 * (1. - hot)), 4., 0.);
        }
        rounded(self.f, r, color(INK, 0.08 + 0.25 * hot), 4., 1.);
        if changed {
            self.circle(x + 20., y + 20., 13., PAPER, 0.97);
            self.icon(Icon::Brush, x + 20., y + 20., 16., PINE);
        }
        if selected && hot > 0. {
            let (cx, cy) = (x + w - 25., y + h - 25.);
            self.circle(cx, cy, 16., INK, 0.63 * hot);
            self.icon(Icon::Expand, cx, cy, 18., WHITE);
        }
    }
}

impl Editor {
    pub(in crate::ui) fn draw(
        &mut self,
        f: &mut Frame,
        buttons: &mut Vec<Button>,
        cursor: (f32, f32),
        animate: bool,
    ) {
        let (q, t) = (f.quads.len(), f.text.len());
        let mut p = Canvas {
            f,
            buttons,
            cursor,
            focus: self.focus,
            hover: self.hover,
            hovered: None,
            animate,
        };
        self.slider = None;
        if self.items.is_empty() && !self.from_settings {
            p.card([404., 250., 472., 220.]);
            p.icon(Icon::Lock, 640., 288., 26., PINE);
            p.text([420., 310., 440., 40.], "美术自定义", 21., INK, false);
        p.f.text.last_mut().unwrap().accessible_heading = Some(0);
            let msg = if self.original {
                "原版画面不提供导出或替换，请先切换到重制画面。"
            } else {
                "当前画面没有可编辑的重制素材。"
            };
            p.text([415., 356., 450., 32.], msg, 16., MUTED, false);
            p.link(
                [580., 404., 120., 43.],
                Control::Close,
                "返回菜单",
                Some(Icon::Back),
                false,
            );
        } else {
            match self.page {
                Page::Select if self.from_settings => self.settings_import(&mut p),
                Page::Select => self.select(&mut p, custom::changed),
                Page::Inspect(mode) => self.inspect(&mut p, mode),
                Page::Import(batch) => self.import(&mut p, batch),
                Page::Compare => self.compare(&mut p),
                Page::Reset(all) => self.reset(&mut p, all),
            }
        }
        if let Some((status, _)) = &self.job {
            p.buttons.clear();
            self.slider = None;
            p.f.begin_modal();
            p.f.rect([0., 0., 1280., 720.], color(INK, 0.22));
            rounded(p.f, [515., 330., 250., 60.], color(PAPER, 1.), 8., 0.);
            p.text([525., 330., 230., 60.], *status, 18., PINE, false);
            p.f.announce_last_text();
        } else if !self.error.is_empty()
            && !matches!(self.page, Page::Import(_))
            && !(self.from_settings && self.page == Page::Select)
        {
            p.f.begin_overlay();
            rounded(
                p.f,
                [245., 660., 790., 46.],
                color([255, 244, 221], 1.),
                5.,
                0.,
            );
            p.text(
                [255., 660., 770., 46.],
                shorten(&self.error, 45),
                16.,
                AMBER,
                false,
            );
        }
        if self.hover.map(|(c, _)| c) != p.hovered {
            self.hover = p.hovered.map(|c| (c, Instant::now()));
        }
        if animate {
            let ease = |since: Instant, length: f32| {
                1. - (1. - since.elapsed().as_secs_f32() / length)
                    .clamp(0., 1.)
                    .powi(3)
            };
            let opacity = ease(self.opened, 0.24).min(ease(self.changed, 0.16));
            let dy = 9. * (1. - opacity);
            for quad in &mut p.f.quads[q..] {
                quad.rect[1] += dy;
                quad.pivot[1] += dy;
                quad.tint[3] *= opacity;
                quad.bottom_tint[3] *= opacity;
            }
            for text in &mut p.f.text[t..] {
                text.rect[1] += dy;
                text.color[3] = (opacity * text.color[3] as f32) as u8;
            }
            for b in p.buttons.iter_mut().skip(1) {
                b.rect[1] += dy;
            }
            if let Some(r) = &mut self.slider {
                r[1] += dy;
            }
        }
    }
    fn select(&self, p: &mut Canvas, changed: impl Fn(usize) -> bool) {
        let a = self.items[self.selected];
        let single = self.items.len() == 1;
        // Reserve the status line for the whole scene. Changing selection must
        // never move the sheet or its hit targets under the pointer.
        let footer = self.items.iter().any(|a| changed(a.texture));
        let base = if single { 423. } else { 302. };
        let height = base + if footer { 54. } else { 0. };
        let y = (720. - height) * 0.5;
        p.card([384., y, 512., height]);
        let cursor = p.cursor;
        if self.more {
            p.cursor = (-1., -1.);
        }
        p.image(
            [401., y + 15., 45., 37.],
            CONFIRM_TEXTURE,
            [0., 0., 160. / 384., 130. / 144.],
        );
        p.text([454., y + 12., 130., 42.], "美术自定义", 20., INK, true);
        p.f.text.last_mut().unwrap().accessible_heading = Some(0);
        p.rule(587., y + 33., 794.);
        let t = p.target([796., y + 12., 42., 42.], Control::More);
        p.circle(
            817.,
            y + 33.,
            20.,
            PINE,
            if self.more { 0.12 } else { 0.09 * t },
        );
        for x in [810., 817., 824.] {
            p.circle(x, y + 33., 1.6, INK, 0.88);
        }
        let t = p.target([841., y + 12., 42., 42.], Control::Close);
        p.circle(862., y + 33., 20., PINE, 0.09 * t);
        p.f.icon([852., y + 23., 20., 20.], UiIcon::Close, color(INK, 0.94));
        let n = self.items.len().min(3);
        let w = (464. - 13. * (n - 1) as f32) / n as f32;
        let h = if single { 261. } else { 133. };
        for i in 0..n {
            let index = self.first + i;
            let thumb = self.items[index];
            let x = 408. + (w + 13.) * i as f32;
            let active = index == self.selected;
            p.thumb(
                thumb,
                [x, y + 68., w, h],
                index,
                active,
                changed(thumb.texture),
            );
            if active && !single {
                p.f.rect([x, y + 74. + h, w, 2.], color(PINE, 1.));
            }
        }
        if self.items.len() > 3 {
            p.arrow(385., y + 134., -1, true);
            p.arrow(895., y + 134., 1, true);
        }
        let baseline = y + base;
        p.text(
            [410., baseline - 76., 211., 36.],
            shorten(name(a), 8),
            22.,
            INK,
            true,
        );
        p.text([410., baseline - 40., 35., 24.], kind(a), 14., MUTED, true);
        p.f.rect(
            [449., baseline - 28., 19., 1.],
            color([190, 145, 107], 0.95),
        );
        p.text(
            [479., baseline - 40., 143., 24.],
            a.resource,
            14.,
            MUTED,
            true,
        );
        p.commands(882., baseline - 68., false);
        if footer {
            let active = changed(a.texture);
            p.f.rect([408., baseline, 464., 1.], color(PINE, 0.20));
            p.diamond(
                416.,
                baseline + 27.,
                7.,
                if active { [111, 165, 132] } else { MUTED },
                !active,
            );
            p.text(
                [430., baseline + 6., 180., 42.],
                if active {
                    "已自定义"
                } else {
                    "默认图片"
                },
                15.,
                if active { PINE } else { MUTED },
                true,
            );
            if active {
                p.link(
                    [773., baseline + 6., 109., 42.],
                    Control::Reset(false),
                    "恢复默认",
                    Some(Icon::Restore),
                    false,
                );
            } else {
                let disabled = [149, 165, 160];
                p.icon(Icon::Restore, 792., baseline + 27., 19., disabled);
                p.text(
                    [809., baseline + 6., 70., 42.],
                    "恢复默认",
                    16.,
                    disabled,
                    true,
                );
                let mut button = Button::captioned("art/Reset(false)",
                    [773., baseline + 6., 109., 42.], Action::Ignore,
                    p.f.text.last_mut().unwrap());
                button.enabled = false;
                p.buttons.push(button);
            }
        }
        if self.more {
            p.f.begin_overlay();
            p.cursor = cursor;
            p.hovered = None;
            let reset = !custom::changes().is_empty();
            p.card([606., y + 56., 230., if reset { 144. } else { 100. }]);
            p.link(
                [615., y + 62., 212., 44.],
                Control::Export(true),
                "导出本场景全部图片",
                Some(Icon::Export),
                false,
            );
            p.link(
                [615., y + 106., 212., 44.],
                Control::Import(true),
                "批量导入",
                Some(Icon::Layers),
                false,
            );
            if reset {
                p.link(
                    [615., y + 150., 212., 44.],
                    Control::Reset(true),
                    "全部恢复默认",
                    Some(Icon::Restore),
                    false,
                );
            }
        }
    }
    fn inspect(&self, p: &mut Canvas, mode: usize) {
        let a = self.items[self.selected];
        let card = [256., 88., 768., 544.];
        p.card(card);
        p.heading(card, &shorten(name(a), 9), true);
        let area = [280., 156., 720., 405.];
        let portrait = kind(a) == "立绘";
        if mode == 2 {
            p.checker(area);
        } else {
            p.f.rect(area, color([231, 235, 229], 1.));
        }
        if mode == 1 {
            let [x, y, w, _] = contain(area, [1280., 720.]);
            let scale = w / 1280.;
            let end = p.f.frost.map_or(0, |v| v.0);
            for i in 0..end {
                let mut layer = p.f.quads[i].clone();
                if !self.items.iter().any(|a| a.texture == layer.texture) {
                    continue;
                }
                let [l, t, width, height] = layer.rect;
                if width <= 0. || height <= 0. {
                    continue;
                }
                let (l0, t0) = (l.max(0.), t.max(0.));
                let (dw, dh) = ((l + width).min(1280.) - l0, (t + height).min(720.) - t0);
                if dw <= 0. || dh <= 0. {
                    continue;
                }
                let [u, v, uw, vh] = layer.uv;
                layer.rect = [x + l0 * scale, y + t0 * scale, dw * scale, dh * scale];
                layer.uv = [
                    u + (l0 - l) * uw / width,
                    v + (t0 - t) * vh / height,
                    dw * uw / width,
                    dh * vh / height,
                ];
                layer.standard_art = true;
                layer.rotation = 0.;
                p.f.quads.push(layer);
            }
        } else {
            if portrait
                && mode == 0
                && let Some(bg) = self.items.iter().find(|b| b.resource.starts_with("BG"))
            {
                p.image(contain(area, bg.size), bg.texture, FULL);
            }
            p.image(contain(area, a.size), a.texture, FULL);
        }
        p.text(
            [280., 575., 229., 43.],
            format!("{}    {}", a.resource, dimensions(a)),
            14.,
            MUTED,
            true,
        );
        if portrait {
            for (i, s) in ["单独查看", "场景预览", "透明底"].iter().enumerate() {
                p.link(
                    [513. + 96. * i as f32, 575., 92., 43.],
                    Control::Inspect(i),
                    s,
                    None,
                    i == mode,
                );
            }
        }
        p.commands(1010., 575., portrait);
    }
    fn import(&self, p: &mut Canvas, batch: bool) {
        let a = self.items[self.selected];
        let card = [404., 166., 472., 388.];
        p.card(card);
        p.heading(
            card,
            if batch {
                "批量导入"
            } else {
                "替换图片"
            },
            true,
        );
        if batch {
            for (i, item) in self.items.iter().take(3).rev().enumerate() {
                let x = 424. + 4. * i as f32;
                let y = 240. + 4. * i as f32;
                rounded(p.f, [x, y, 102., 64.], color(WHITE, 1.), 3., 0.);
                rounded(p.f, [x, y, 102., 64.], color(MUTED, 0.28), 3., 1.);
                p.crop(*item, [x + 4., y + 4., 94., 56.], i);
            }
            p.text([548., 246., 296., 32.], "按图片编号匹配", 18., INK, true);
            p.text(
                [548., 278., 296., 28.],
                "按文件名匹配目录中的所有图片",
                15.,
                MUTED,
                true,
            );
        } else {
            let portrait = kind(a) == "立绘";
            let w = if portrait { 70. } else { 100. };
            p.crop(a, [432., 240., w, 68.], self.selected);
            p.text(
                [448. + w, 242., 398. - w, 32.],
                format!("{}   {}", shorten(name(a), 8), a.resource),
                17.,
                INK,
                true,
            );
            let alpha = if portrait {
                "　保留透明背景"
            } else {
                ""
            };
            p.text(
                [448. + w, 275., 398. - w, 28.],
                format!("{}{alpha}", dimensions(a)),
                15.,
                MUTED,
                true,
            );
        }
        let r = [432., 329., 416., 109.];
        let t = p.target(r, Control::Pick);
        rounded(p.f, r, color([119, 185, 156], 0.065 + 0.10 * t), 5., 0.);
        let ink = color(PINE, 0.44 + 0.35 * t);
        for i in 0..51 {
            for y in [329., 437.] {
                p.f.rect([437. + i as f32 * 8., y, 5., 1.], ink);
            }
        }
        for i in 0..13 {
            for x in [432., 847.] {
                p.f.rect([x, 333. + i as f32 * 8., 1., 5.], ink);
            }
        }
        p.icon(Icon::Folder, 548., 384. - 2. * t, 34., PINE);
        p.text(
            [582., 353., 243., 32.],
            if batch {
                "读取 SD 卡中的所有图片"
            } else {
                "读取 SD 卡"
            },
            19.,
            PINE,
            true,
        );
        p.bind_caption(Control::Pick);
        p.text(
            [578., 386., 271., 28.],
            "请将 PNG、WebP 放入 art-edit/import",
            14.,
            MUTED,
            true,
        );
        p.bind_caption(Control::Pick);
        let hint = if batch {
            "请保留导出时的文件名和尺寸，无法识别的编号会跳过。".into()
        } else {
            format!("请保留文件名 {} 和图片尺寸。", a.resource)
        };
        if self.error.is_empty() {
            p.text([432., 446., 416., 42.], hint, 15., MUTED, true);
        } else {
            let msg = shorten(&self.error, 54);
            let mut chars = msg.chars();
            for i in 0..2 {
                let s: String = chars.by_ref().take(27).collect();
                if !s.is_empty() {
                    p.text(
                        [432., 444. + 22. * i as f32, 416., 22.],
                        s,
                        15.,
                        AMBER,
                        true,
                    );
                }
            }
        }
        p.f.rect([432., 494., 416., 1.], color(PINE, 0.16));
        p.icon(Icon::Info, 441., 522., 16., MUTED);
        p.text(
            [459., 501., 384., 42.],
            "确认预览后才会替换",
            14.,
            MUTED,
            true,
        );
    }
    fn reset(&self, p: &mut Canvas, all: bool) {
        let card = [404., 218., 472., 284.];
        p.card(card);
        p.heading(
            card,
            if all {
                "全部恢复默认"
            } else {
                "恢复默认图片"
            },
            true,
        );
        let (title, detail) = if all {
            p.icon(Icon::Layers, 469., 333., 41., PINE);
            (
                format!("恢复所有场景的 {} 张图片？", custom::changes().len()),
                "所有已自定义的图片都会恢复默认。".into(),
            )
        } else {
            let a = self.items[self.selected];
            p.crop(a, [432., 298., 74., 70.], self.selected);
            (
                format!("恢复「{}」的默认图片？", shorten(name(a), 8)),
                format!("{} 在所有场景中都会恢复。", a.resource),
            )
        };
        p.text([522., 298., 329., 36.], title, 17., INK, true);
        p.text([522., 336., 329., 28.], detail, 14., MUTED, true);
        p.text(
            [432., 378., 421., 40.],
            "游戏自带图片和 SD 卡导入目录中的文件会保留。",
            14.,
            MUTED,
            true,
        );
        p.f.rect([432., 430., 416., 1.], color(PINE, 0.18));
        p.decision(852., 442., "确认恢复", true);
    }
    fn compare(&mut self, p: &mut Canvas) {
        let review = self.review.as_ref().unwrap();
        let item = &review.items[self.index];
        let a = item.art;
        let count = review.items.len();
        let unknown = review.skipped.len();
        let other = review.items.iter().filter(|c| !self.here(c.art)).count();
        let selected = self.items.get(self.selected).copied();
        let mut notice = if self.from_settings {
            let mut message = String::new();
            if self.original {
                message.push_str("切至「重绘」，原版不变。");
            }
            let replaced = review
                .items
                .iter()
                .filter(|c| custom::changed(c.art.texture))
                .count();
            if replaced > 0 {
                message.push_str(&format!("覆盖 {replaced} 张自定义图。"));
            }
            message
        } else if other == 1 && count == 1 {
            format!(
                "{} 不在当前场景，将替换其他场景的「{}」。",
                a.resource,
                shorten(name(a), 8)
            )
        } else if other > 0 {
            format!("有 {other} 个编号不在当前场景，将替换其他场景的素材。")
        } else if let Some(selected) = selected.filter(|b| count == 1 && b.texture != a.texture) {
            format!(
                "编号与所选图片不同，将替换 {}，保留 {}。",
                a.resource, selected.resource
            )
        } else {
            String::new()
        };
        if unknown > 0 {
            notice.push_str(&format!("已跳过 {unknown} 个未知编号。"));
        }
        let warn = !notice.is_empty();
        let batch = count + unknown > 1;
        if !warn && (batch || self.from_settings) {
            notice = format!("将替换 {count} 张图片，所有使用这些图片的场景都会同步更新。");
        }
        let pair = self.use_pair();
        let portrait = kind(a) == "立绘";
        let banner = if notice.is_empty() { 0. } else { 57. };
        let h = if pair && !portrait && !batch {
            202.5
        } else {
            405.
        };
        let top = (720. - h - 139. - banner) * 0.5;
        let card = [256., top, 768., 139. + h + banner];
        p.card(card);
        p.heading(
            card,
            if self.details {
                "导入明细"
            } else {
                "替换预览"
            },
            false,
        );
        let (page, pages) = if self.details {
            (self.detail_page, (count + unknown).div_ceil(LINES))
        } else {
            (self.index, count)
        };
        if !self.details {
            let end = if pages > 1 { 836. } else { 1000. };
            let label = format!(
                "{}    {}    {}",
                shorten(name(a), 8),
                a.resource,
                dimensions(a)
            );
            p.text([end - 344., top + 12., 344., 42.], label, 15., MUTED, false);
        }
        if pages > 1 {
            p.arrow(856., top + 33., -1, false);
            p.text(
                [877., top + 12., 81., 42.],
                format!("{} / {pages}", page + 1),
                15.,
                MUTED,
                false,
            );
            p.arrow(979., top + 33., 1, false);
        }
        if !notice.is_empty() {
            let y = top + 68.;
            let (accent, paper) = if warn {
                (AMBER, [252, 237, 212])
            } else {
                (PINE, [222, 239, 229])
            };
            rounded(p.f, [280., y, 720., 45.], color(paper, 0.78), 4., 0.);
            p.icon(Icon::Info, 302., y + 22., 17., accent);
            p.text(
                [321., y, if batch { 562. } else { 668. }, 45.],
                notice,
                14.,
                accent,
                true,
            );
            if batch {
                p.f.rect([886., y + 11., 1., 23.], color(accent, 0.26));
                p.link(
                    [890., y + 1., 109., 43.],
                    Control::Details,
                    if self.details {
                        "返回对比"
                    } else {
                        "明细"
                    },
                    None,
                    false,
                );
            }
        }
        let y = top + 68. + banner;
        let area = [280., y, 720., h];
        let bottom = y + h + 14.;
        if self.details {
            for j in 0..LINES {
                let i = self.detail_page * LINES + j;
                if i >= count + unknown {
                    break;
                }
                let y = y + 81. * j as f32;
                if let Some(c) = review.items.get(i) {
                    let here = self.here(c.art);
                    let hot = p.target([280., y, 720., 80.], Control::ReviewItem(i));
                    rounded(p.f, [280., y, 720., 80.], color(PINE, hot * 0.075), 4., 0.);
                    p.crop(c.art, [292., y + 13., 64., 54.], i);
                    p.text(
                        [372., y, 384., 80.],
                        format!(
                            "{}    {}    {}",
                            shorten(name(c.art), 8),
                            c.art.resource,
                            dimensions(c.art)
                        ),
                        15.,
                        INK,
                        true,
                    );
                    p.bind_caption(Control::ReviewItem(i));
                    p.text(
                        [831., y, 125., 80.],
                        if self.from_settings {
                            if custom::changed(c.art.texture) {
                                "覆盖自定义"
                            } else {
                                kind(c.art)
                            }
                        } else if here {
                            "当前场景"
                        } else {
                            "其他场景"
                        },
                        15.,
                        if self.from_settings || here {
                            PINE
                        } else {
                            AMBER
                        },
                        false,
                    );
                    p.bind_caption(Control::ReviewItem(i));
                    p.chevron(974. + 2. * hot, y + 40., 1, MUTED);
                } else {
                    let rose = [155, 80, 80];
                    p.icon(Icon::Info, 324., y + 40., 18., rose);
                    p.text(
                        [372., y, 434., 80.],
                        shorten(&review.skipped[i - count], 27),
                        15.,
                        rose,
                        true,
                    );
                    p.text([816., y, 176., 80.], "未知编号，已跳过", 15., rose, false);
                }
                p.f.rect([280., y + 80., 720., 1.], color(PINE, 0.15));
            }
        } else {
            p.f.edit_preview = Some(item.preview.clone());
            if portrait {
                p.checker(area);
            } else {
                rounded(p.f, area, color(INK, 0.05), 4., 0.);
            }
            let before = if self.from_settings && self.original {
                "重绘版"
            } else {
                "替换前"
            };
            if pair {
                for (i, tex) in [a.texture, EDIT_PREVIEW_TEXTURE].into_iter().enumerate() {
                    let mut r = [280. + 360. * i as f32, y, 360., h];
                    let mut uv = FULL;
                    if kind(a) == "立绘"
                        && let Some([x, _, w, _]) = portrait_bounds(a.resource)
                    {
                        let width = (a.size[1] * r[2] / r[3]).max(w).min(a.size[0]);
                        uv[0] =
                            (x + w * 0.5 - width * 0.5).clamp(0., a.size[0] - width) / a.size[0];
                        uv[2] = width / a.size[0];
                        r = contain(r, [width, a.size[1]]);
                    } else {
                        r = contain(r, a.size)
                    }
                    p.image(r, tex, uv);
                }
                p.f.rect([639., y, 1., h], color(PINE, 0.3));
            } else {
                let r = contain(area, a.size);
                self.slider = Some(r);
                let [x, y, w, h] = r;
                let s = self.split;
                let percent = (s * 100.).round() as u32;
                p.buttons.push(Button::named("art/comparison",
                    format!("图片对比，{before}{percent}%，替换后{}%", 100 - percent), r,
                    Action::Slider(super::super::settings_input::SliderTarget::ArtComparison)));
                if s > 0. {
                    p.image([x, y, w * s, h], a.texture, [0., 0., s, 1.]);
                }
                if s < 1. {
                    p.image(
                        [x + w * s, y, w * (1. - s), h],
                        EDIT_PREVIEW_TEXTURE,
                        [s, 0., 1. - s, 1.],
                    );
                }
                let mid = x + w * s;
                p.f.rect([mid - 1., y, 2., h], color(WHITE, 1.));
                let cy = y + h * 0.76;
                p.circle(mid, cy + 1., 20., INK, 0.18);
                p.circle(mid, cy, 19., PAPER, 1.);
                p.icon(Icon::Grip, mid, cy, 21., PINE);
            }
            for (x, label) in [(292., before), (if pair { 652. } else { 920. }, "替换后")] {
                let r = [x, y + 12., 68., 30.];
                rounded(p.f, r, color(PAPER, 0.94), 4., 0.);
                p.text(r, label, 14., INK, false);
                if !pair { p.f.text.last_mut().unwrap().accessible_owner = Some("art/comparison".into()); }
            }
            let (label, icon) = if pair {
                ("滑动对比", Icon::Split)
            } else {
                ("并排对比", Icon::Pair)
            };
            p.link(
                [270., bottom, 118., 42.],
                Control::Compare,
                label,
                Some(icon),
                false,
            );
        }
        let label = if self.from_settings && self.original {
            "切换并应用".into()
        } else if count == 1 {
            "确认替换".into()
        } else {
            format!("确认替换 {count} 张")
        };
        p.decision(1000., bottom, &label, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clannad_remake::assets::art;

    #[test]
    fn art_editor_selection_keeps_sheet_and_commands_stationary() {
        let mut stage = Frame::default();
        for id in ["CGNG10", "CGKY10", "CGRY10", "BG044"] {
            let a = art(id).unwrap();
            stage.image(a.sprite_rect, a.texture, 1.);
        }
        let mut e = Editor::new(&stage, false);
        assert_eq!(e.items.len(), 4);
        let changed = e.items[0].texture;
        let layout = |e: &Editor| {
            let mut f = Frame::default();
            let mut buttons = vec![];
            e.select(
                &mut Canvas {
                    f: &mut f,
                    buttons: &mut buttons,
                    cursor: (-1., -1.),
                    focus: None,
                    hover: None,
                    hovered: None,
                    animate: false,
                },
                |id| id == changed,
            );
            let active = e.selected == 0;
            let status = if active {
                "已自定义"
            } else {
                "默认图片"
            };
            assert!(f.text.iter().any(|t| t.value == status));
            assert_eq!(
                buttons
                    .iter()
                    .any(|b| matches!(b.action, Action::Customize(Control::Reset(false)))),
                active
            );
            buttons
                .iter()
                .map(|b| b.rect)
                .collect::<Vec<_>>()
        };
        let initial = layout(&e);
        e.control(Control::Select(1));
        assert_eq!(layout(&e), initial);
        e.step(1);
        e.step(1);
        assert_eq!((e.first, e.selected), (1, 3));
        assert_eq!(layout(&e), initial);
        e.step(1);
        assert_eq!((e.first, e.selected), (0, 0));
        assert_eq!(layout(&e), initial);
    }
}
