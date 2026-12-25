//! A single sheet over the invoking view. All coordinates, including hit areas,
//! use the same logical viewport as the rest of the game.
use super::*;
use crate::render::{CONFIRM_TEXTURE, SAVE_BOOKS_TEXTURE, UiIcon};
use crate::ui::{
    confirm::paper::label_at,
    settings_design::{color, line, rounded_all_corners as rounded},
};

type Rgb = [u8; 3];
const INK: Rgb = [35, 63, 59];
const PINE: Rgb = [40, 104, 83];
const MUTED: Rgb = [83, 107, 98];
const FAINT: Rgb = [117, 130, 122];
const ALERT: Rgb = [146, 80, 36];
const WHITE: Rgb = [255, 255, 251];
const FULL: Rect = [0., 0., 1280., 720.];
pub(super) const EXIT_MS: u128 = 160;

#[derive(Default)]
pub(super) struct Motion {
    opened: Option<Instant>,
    changed: Option<Instant>,
    from: [f32; 2],
    target: [f32; 2],
    pub(super) closing: Option<Instant>,
}

fn ease(elapsed: f32, duration: f32) -> f32 {
    1. - (1. - elapsed / duration).clamp(0., 1.).powi(3)
}

impl Motion {
    fn size(&self) -> [f32; 2] {
        let t = self
            .changed
            .map_or(1., |start| ease(start.elapsed().as_secs_f32(), 0.24));
        std::array::from_fn(|i| self.from[i] + (self.target[i] - self.from[i]) * t)
    }

    fn sample(&mut self, size: [f32; 2], animate: bool) -> (Rect, f32, f32) {
        if size != self.target {
            self.from = self.size();
            self.target = size;
            self.changed = (animate && self.opened.is_some()).then(Instant::now);
        }
        let elapsed = self
            .opened
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let mut alpha = if animate { ease(elapsed, 0.25) } else { 1. };
        if let Some(t) = self.closing {
            alpha *= 1. - extras::smooth(t.elapsed().as_secs_f32() * 1000. / EXIT_MS as f32);
        }
        let content = if animate {
            self.changed.map_or(1., |start| {
                extras::smooth((start.elapsed().as_secs_f32() - 0.09) / 0.16)
            })
        } else {
            1.
        };
        let [w, h] = if animate { self.size() } else { size };
        ([640. - w / 2., 360. - h / 2., w, h], alpha, alpha * content)
    }
}

impl State {
    pub(in crate::ui) fn reset_motion(&mut self) {
        self.motion = Motion::default();
    }

    pub(super) fn layout(&self) -> (&'static str, [f32; 2]) {
        if self.analysis.is_some() {
            return ("导入存档", [448., 192.]);
        }
        match &self.stage {
            Stage::Home => ("存档管理", [448., 268.]),
            Stage::Editing => (
                if self.first_run {
                    "游戏存档导入"
                } else {
                    "导入存档"
                },
                [552., 336.],
            ),
            Stage::Installation => ("选择原版存档来源", [552., 336.]),
            Stage::Preview(p) => (
                if p.retry {
                    "重试导入"
                } else {
                    "导入存档"
                },
                [552., 584.],
            ),
            Stage::Export(_) => ("导出存档", [552., 584.]),
            Stage::Preparing(_) | Stage::Writing(_) => ("导出存档", [448., 192.]),
            Stage::Running(_) => ("导入存档", [448., 192.]),
            Stage::Done { .. } if self.undo_confirm => ("撤销导入", [480., 316.]),
            Stage::Done { failures, .. } if !failures.is_empty() => ("导入结果", [552., 496.]),
            Stage::Done { .. } => ("导入结果", [480., 316.]),
            Stage::Exported(..) => ("导出完成", [480., 336.]),
        }
    }
}

struct Sheet<'a> {
    f: &'a mut Frame,
    buttons: &'a mut Vec<Button>,
    cursor: (f32, f32),
    card: Rect,
    text_index: usize,
}

impl Ui {
    pub(in crate::ui) fn draw_legacy_import(&mut self, f: &mut Frame) {
        if self.navigation.last() == Some(&View::Extras) {
            self.draw_extras(f);
        } else {
            self.draw_title_background(f);
            self.title_layers(f, 1., 1., false);
        }
        self.buttons.clear();
        f.begin_modal();
        let state = &mut self.legacy_import;
        let (heading, size) = state.layout();
        let (paper, alpha, ink) = state
            .motion
            .sample(size, !self.settings.no_window_animation);
        f.frost = Some((f.quads.len(), f.text.len(), alpha));
        f.rect(FULL, color([17, 32, 44], 0.46 * alpha));
        let start = f.quads.len();
        let mut p = Sheet {
            f,
            buttons: &mut self.buttons,
            cursor: self.cursor,
            card: [640. - size[0] / 2., 360. - size[1] / 2., size[0], size[1]],
            text_index: 0,
        };
        p.paper(paper);
        let body = p.f.quads.len();
        let text = p.f.text.len();
        let home = matches!(state.stage, Stage::Home);
        p.header(heading, home, !state.first_run, !state.running());
        if state.analysis.is_some() {
            p.waiting("正在核对存档与剧情位置…", None);
        } else {
            match &state.stage {
                Stage::Home => p.home(state.home_focus),
                Stage::Editing | Stage::Installation => p.source(state),
                Stage::Preparing(_) => p.waiting("正在核对存档与剧情位置…", None),
                Stage::Writing(_) => p.waiting("正在导出并回读检查…", None),
                Stage::Running(run) => {
                    let n = run.preview.selected.len();
                    let done = n - run.queue.len();
                    if n == 0 {
                        p.waiting("正在导入游戏进度…", None);
                    } else {
                        p.waiting(
                            &format!("正在导入存档  {done} / {n}"),
                            Some(done as f32 / n as f32),
                        );
                    }
                }
                Stage::Preview(plan) => p.import(state, plan, &self.engine, &self.archive),
                Stage::Export(data) => p.export(state, data),
                Stage::Exported(path, n) => p.exported(path, *n),
                Stage::Done { failures, scroll } => p.done(state, failures, *scroll),
            }
        }
        let dy = 11. * (1. - alpha);
        for (index, q) in p.f.quads.iter_mut().enumerate().skip(start) {
            let a = if index < body { alpha } else { ink };
            q.rect[1] += dy;
            q.pivot[1] += dy;
            q.tint[3] *= a;
            q.bottom_tint[3] *= a;
        }
        for t in &mut p.f.text[text..] {
            t.rect[1] += dy;
            t.color[3] = (t.color[3] as f32 * ink) as u8;
        }
        if state.running() || state.motion.closing.is_some() || state.native_window_open() {
            p.buttons.clear();
        } else {
            for button in p.buttons.iter_mut().skip(1) {
                button.rect[1] += dy;
            }
        }
    }
}

impl Sheet<'_> {
    fn text_id(&mut self) -> String {
        let id = format!("save.sheet.{}", self.text_index);
        self.text_index += 1;
        id
    }
    fn hit(&mut self, rect: Rect, action: Action) -> bool {
        let button = match action {
            Action::Ignore => Button::pointer_area(rect, action),
            Action::LegacyImport(Control::Close) => Button::named("legacy/close", "关闭存档管理", rect, action),
            Action::LegacyImport(Control::Global) => Button::named("import.global", "", rect, action),
            Action::LegacyImport(Control::Read) => Button::named("import.read", "", rect, action),
            Action::Back => Button::named("back", "返回", rect, action),
            _ => Button::new(rect, action),
        };
        self.buttons.push(button);
        contains(rect, self.cursor)
    }

    fn captions(&mut self, button: usize, start: usize) {
        let Some(button) = self.buttons.get_mut(button) else { return };
        if matches!(button.action, Action::Back)
            && let Some(text) = self.f.text.get_mut(start)
        {
            let id = button.semantic.as_ref().map_or_else(|| "back".into(), |(id, _)| id.clone());
            *button = Button::captioned(id, button.rect, button.action.clone(), text);
        }
        for text in &mut self.f.text[start..] {
            if button.semantic.as_ref().is_none_or(|(_, name)| name.is_empty()) {
                let id = button.semantic.as_ref()
                    .map_or_else(|| format!("legacy/{:?}", button.action), |(id, _)| id.clone());
                *button = Button::captioned(
                    id, button.rect, button.action.clone(), text,
                );
            } else {
                button.add_caption(text);
            }
        }
    }

    fn text(&mut self, rect: Rect, s: impl Into<String>, size: f32, ink: Rgb, center: bool) {
        let [x, y, w, h] = rect;
        let height = size * 1.58;
        let id = self.text_id();
        label_at(
            self.f,
            id,
            s,
            [x, y + (h - height) / 2., w, height],
            size,
            ink,
            size >= 17.,
        );
        self.f.text.last_mut().unwrap().style.centered = center;
    }

    fn rule(&mut self, y: f32) {
        let [x, _, w, _] = self.card;
        self.f.rect([x + 28., y, w - 56., 1.], color(PINE, 0.19));
    }

    fn paper(&mut self, r: Rect) {
        self.buttons.push(Button::pointer_area(FULL, Action::LegacyImport(Control::Close)));
        self.hit(self.card, Action::Ignore);
        let [x, y, w, h] = r;
        for (d, a) in [(13., 0.035), (6., 0.06), (2., 0.08)] {
            rounded(
                self.f,
                [x - d, y + 5. - d, w + 2. * d, h + 2. * d],
                color([13, 44, 35], a),
                11. + d,
                0.,
            );
        }
        rounded(self.f, r, color([254, 245, 241], 1.), 11., 0.);
        self.f.quads.last_mut().unwrap().bottom_tint = color([247, 249, 242], 1.);
        self.f
            .horizontal_gradient(r, color([253, 251, 245], 0.), color([245, 251, 245], 0.58));
        let q = self.f.quads.last_mut().unwrap();
        q.shape = 4.;
        q.rounding = [11., 0.];
        rounded(self.f, r, color(WHITE, 0.84), 11., 1.);
    }

    fn header(&mut self, title: &str, home: bool, back: bool, interactive: bool) {
        let [x, y, w, _] = self.card;
        let cy = y + 38.;
        let tx = if home {
            self.f
                .image([x + 18., cy - 20., 50., 41.], CONFIRM_TEXTURE, 1.);
            self.f.quads.last_mut().unwrap().uv = [0., 0., 160. / 384., 130. / 144.];
            x + 81.
        } else if back && interactive {
            let cx = x + 37.;
            let r = [cx - 21., cy - 21., 42., 42.];
            if self.hit(r, Action::Back) {
                rounded(self.f, r, color(PINE, 0.08), 21., 0.);
            }
            for point in [[cx + 9., cy], [cx - 1., cy - 8.], [cx - 1., cy + 8.]] {
                line(self.f, [cx - 9., cy], point, color(INK, 1.));
            }
            x + 67.
        } else {
            x + 28.
        };
        let tw = title.chars().count() as f32 * 26.;
        self.text([tx, y + 15., tw + 8., 46.], title, 23., INK, false);
        self.f.text.last_mut().unwrap().id = "import.heading".into();
        self.f.text.last_mut().unwrap().accessible_heading = Some(0);
        let dx = tx + tw + 17.;
        self.f.horizontal_gradient(
            [dx, cy, x + w - 73. - dx, 1.],
            color([192, 161, 141], 0.53),
            color(PINE, 0.),
        );
        self.f
            .rect([dx - 3., cy - 3., 6., 6.], color([193, 159, 136], 0.95));
        let q = self.f.quads.last_mut().unwrap();
        q.pivot = [dx, cy];
        q.rotation = std::f32::consts::FRAC_PI_4;
        if interactive {
            let cx = x + w - 36.;
            let r = [cx - 21., cy - 21., 42., 42.];
            if self.hit(r, Action::LegacyImport(Control::Close)) {
                rounded(self.f, r, color(PINE, 0.09), 21., 0.);
            }
            self.f.icon(
                [cx - 12., cy - 12., 24., 24.],
                UiIcon::Close,
                color(INK, 1.),
            );
        }
    }

    fn home(&mut self, focus: Option<bool>) {
        let [x, y, w, _] = self.card;
        let rows = [
            ("导入存档", "从原版游戏或其他设备继续", Control::Import),
            ("导出存档", "将本机进度保存为原版存档", Control::Export),
        ];
        let hover = contains([x + 22., y + 75., w - 44., 172.], self.cursor);
        for (i, (title, hint, control)) in rows.into_iter().enumerate() {
            let top = y + 75. + 86. * i as f32;
            let r = [x + 22., top, w - 44., 86.];
            let button = self.buttons.len();
            let pointed = self.hit(r, Action::LegacyImport(control));
            let hot = if cfg!(target_os = "horizon") {
                focus.unwrap_or(false) == (i == 1)
            } else {
                pointed || (!hover && focus == Some(i == 1))
            };
            if hot {
                rounded(self.f, r, color([136, 194, 167], 0.15), 6., 0.);
            }
            self.f.image(
                [x + 36., top + 12. - if hot { 2. } else { 0. }, 70., 61.25],
                SAVE_BOOKS_TEXTURE,
                1.,
            );
            self.f.quads.last_mut().unwrap().uv = [0.5 * i as f32, 0., 0.5, 1.];
            self.text([x + 127., top + 13., 242., 32.], title, 20., INK, false);
            self.text([x + 127., top + 45., 247., 27.], hint, 15., MUTED, false);
            let text_start = self.f.text.len() - 2;
            self.captions(button, text_start);
            let cx = x + w - if hot { 45. } else { 49. };
            let cy = top + 43.;
            self.f.icon(
                [cx - 9., cy - 9., 18., 18.],
                UiIcon::ChevronDown,
                color(PINE, 0.87),
            );
            let q = self.f.quads.last_mut().unwrap();
            q.rotation = -std::f32::consts::FRAC_PI_2;
            q.pivot = [cx, cy];
        }
        self.rule(y + 161.);
    }

    fn link(&mut self, r: Rect, s: &str, action: Control) {
        let button = self.buttons.len();
        if self.hit(r, Action::LegacyImport(action)) {
            rounded(self.f, r, color(PINE, 0.08), 5., 0.);
        }
        self.text(r, s, 15., PINE, true);
        self.captions(button, self.f.text.len() - 1);
    }

    fn pill(&mut self, r: Rect, s: &str, action: Option<Action>, primary: bool) {
        let button = self.buttons.len();
        let active = action.is_some();
        let hover = action.is_some_and(|a| self.hit(r, a));
        if !active {
            self.buttons.push(Button::disabled(format!("legacy/unavailable/{}/{}", r[0], r[1]), s, r));
        }
        if primary {
            let tint = if hover { [31, 82, 65] } else { [48, 107, 88] };
            rounded(
                self.f,
                r,
                color(tint, if active { 1. } else { 0.46 }),
                r[3] / 2.,
                0.,
            );
        } else {
            rounded(
                self.f,
                r,
                if hover {
                    color(PINE, 0.09)
                } else {
                    color(WHITE, 0.70)
                },
                r[3] / 2.,
                0.,
            );
            rounded(self.f, r, color([129, 167, 151], 0.93), r[3] / 2., 1.);
        }
        self.text(r, s, 16., if primary { WHITE } else { PINE }, true);
        self.captions(button, self.f.text.len() - 1);
    }

    fn footer(&mut self, title: &str, action: Control, enabled: bool, skip: bool) {
        let [x, y, w, h] = self.card;
        let top = y + h - 62.;
        let right = x + w - 28.;
        self.rule(top - 14.);
        let width = if skip { 109. } else { 82. };
        self.pill(
            [right - 141. - width, top, width, 42.],
            if skip { "暂时跳过" } else { "取消" },
            Some(Action::Back),
            false,
        );
        self.pill(
            [right - 128., top, 128., 42.],
            title,
            enabled.then_some(Action::LegacyImport(action)),
            true,
        );
    }

    fn field(&mut self, state: &State, title: &str, output: bool) {
        let [x, y, w, _] = self.card;
        let left = x + 28.;
        let right = x + w - 28.;
        let top = y + 106.;
        self.text([left, y + 68., 240., 32.], title, 17., INK, false);
        let title_index = self.f.text.len() - 1;
        if !output {
            self.link(
                [right - 85., y + 63., 92., 40.],
                "自动查找",
                Control::Detect,
            );
            self.f.icon(
                [right - 98., y + 74., 17., 17.],
                UiIcon::Search,
                color(PINE, 1.),
            );
        }
        let outer = [left, top, w - 56., 45.];
        #[cfg(target_os = "horizon")]
        if output {
            rounded(self.f, outer, color(WHITE, 0.73), 5., 0.);
            rounded(self.f, outer, color(PINE, 0.34), 5., 1.);
            self.text(
                [left + 12., top, w - 80., 45.],
                fit(&state.root, 30, true),
                15.,
                INK,
                false,
            );
            return;
        }
        let focus = [left, top, w - 182., 45.];
        let browse = [right - 126., top, 126., 45.];
        let input_index = self.buttons.len();
        let hover = self.hit(focus, Action::LegacyImport(Control::Focus));
        let browse_index = self.buttons.len();
        let pick = self.hit(browse, Action::LegacyImport(Control::Browse));
        rounded(self.f, outer, color(WHITE, 0.73), 5., 0.);
        rounded(
            self.f,
            browse,
            color(PINE, if pick { 0.12 } else { 0.06 }),
            5.,
            0.,
        );
        rounded(
            self.f,
            outer,
            color(
                PINE,
                if state.input_focused || hover {
                    0.86
                } else {
                    0.34
                },
            ),
            5.,
            1.,
        );
        self.f.rect([right - 126., top, 1., 45.], color(PINE, 0.22));
        let empty = state.root.is_empty();
        let mut text = if empty {
            if cfg!(target_os = "horizon") {
                "读取 SD 卡上的存档"
            } else if output {
                "选择文件夹或粘贴保存路径"
            } else {
                "输入或粘贴游戏目录或存档目录"
            }
            .to_owned()
        } else {
            fit(&state.root, 21, true)
        };
        if state.input_focused {
            if empty {
                text.clear();
            }
            text.push('│');
        }
        self.text(
            [left + 12., top, w - 204., 45.],
            text,
            15.,
            if empty { MUTED } else { INK },
            false,
        );
        let value_index = self.f.text.len() - 1;
        self.buttons[input_index] = Button::captioned(
            if output { "transfer/path" } else { "import/source" },
            [focus[0], y + 68., focus[2], focus[1] + focus[3] - (y + 68.)],
            Action::LegacyImport(Control::Focus), &mut self.f.text[title_index],
        );
        self.buttons[input_index].add_caption(&mut self.f.text[value_index]);
        let a = right - 110.;
        let b = top + 15.;
        let path = [
            [0., 14.],
            [0., 0.],
            [6., 0.],
            [8., 3.],
            [16., 3.],
            [16., 6.],
            [4., 6.],
            [0., 14.],
            [15., 14.],
            [19., 6.],
            [16., 6.],
        ];
        for edge in path.windows(2) {
            line(
                self.f,
                [a + edge[0][0], b + edge[0][1]],
                [a + edge[1][0], b + edge[1][1]],
                color(PINE, 1.),
            );
        }
        self.text(
            [right - 83., top, 81., 45.],
            if cfg!(target_os = "horizon") {
                "读取 SD 卡"
            } else {
                "选择文件夹"
            },
            15.,
            PINE,
            false,
        );
        self.captions(browse_index, self.f.text.len() - 1);
    }

    fn source(&mut self, state: &State) {
        let template = matches!(state.stage, Stage::Installation);
        self.field(
            state,
            if template {
                "游戏或存档目录"
            } else {
                "原存档位置"
            },
            false,
        );
        let hint = if cfg!(target_os = "horizon") {
            "按左右键或点「读取 SD 卡」切换 original 与 import/savedata_zh。"
        } else if template {
            "选择 Steam 中文版目录或含普通存档的 savedata_zh 文件夹。"
        } else if state.first_run && !state.root.is_empty() {
            "已沿用刚才选择的原版游戏目录，也可稍后从「特别收录」导入。"
        } else {
            "可选择原版游戏目录或其他设备的存档文件夹。原版存档仅用于读取。"
        };
        self.message([392., self.card[1] + 168., 496., 68.], hint, &state.note);
        let (title, action) = if template {
            ("预览导出", Control::Prepare)
        } else {
            ("预览导入", Control::Analyse)
        };
        self.footer(
            title,
            action,
            !state.root.trim().is_empty(),
            state.first_run,
        );
    }

    fn message(&mut self, r: Rect, hint: &str, warning: &str) {
        let (s, ink) = if warning.is_empty() {
            (hint, MUTED)
        } else {
            (warning, ALERT)
        };
        let max = (r[2] / 15.) as usize * (r[3] / 22.).floor() as usize;
        let id = self.text_id();
        label_at(
            self.f,
            id,
            fit(s, max, false),
            r,
            14.,
            ink,
            false,
        );
        let label = self.f.text.last_mut().unwrap();
        label.style.centered = false;
        label.clip = Some(r);
        if !warning.is_empty() { self.f.announce_last_text(); }
    }

    fn check(&mut self, x: f32, y: f32, checked: bool, enabled: bool) {
        let alpha = if enabled { 1. } else { 0.46 };
        if checked {
            rounded(
                self.f,
                [x, y, 16., 16.],
                color([56, 118, 96], alpha),
                3.,
                0.,
            );
            line(
                self.f,
                [x + 3., y + 8.],
                [x + 7., y + 12.],
                color(WHITE, 1.),
            );
            line(
                self.f,
                [x + 7., y + 12.],
                [x + 13., y + 4.],
                color(WHITE, 1.),
            );
        } else {
            rounded(
                self.f,
                [x, y, 16., 16.],
                color([118, 147, 131], alpha),
                3.,
                1.,
            );
        }
    }

    fn option(&mut self, x: f32, w: f32, s: &str, checked: bool, action: Option<Control>) {
        let rect = [x, 468., w, 39.];
        let button = self.buttons.len();
        let enabled = action.is_some();
        if let Some(control) = action
            && self.hit(rect, Action::LegacyImport(control))
        {
            rounded(self.f, rect, color(PINE, 0.07), 4., 0.);
        }
        if !enabled {
            self.buttons.push(Button::disabled(format!("legacy/required/{x}"), s, rect));
        }
        self.check(x + 6., 479., checked, enabled);
        self.text([x + 31., 468., w - 31., 39.], s, 15., INK, false);
        self.captions(button, self.f.text.len() - 1);
        if let Some((_, name)) = &mut self.buttons[button].semantic {
            name.push_str(if checked { "，已选中" } else { "，未选中" });
        }
    }

    fn list_header(&mut self, title: &str, selected: usize, available: usize, template: bool) {
        self.text([392., 223., 130., 39.], title, 17., INK, false);
        self.text(
            [482., 223., 200., 39.],
            format!("已选 {selected} 个"),
            14.,
            MUTED,
            false,
        );
        if template {
            self.link([804., 223., 90., 39.], "选择模板", Control::Template);
        } else if available > 0 {
            self.link(
                [804., 223., 90., 39.],
                if selected == available {
                    "取消全选"
                } else {
                    "全选档位"
                },
                Control::All,
            );
        }
        self.rule(PLAN_ROWS[1] + PLAN_ROWS[3]);
    }

    fn slot(
        &mut self,
        id: String,
        index: usize,
        scroll: usize,
        focus: Option<usize>,
        desc: &str,
        status: &str,
        checked: bool,
        available: bool,
    ) {
        let [x, y, w, _] = PLAN_ROWS;
        let y = y + (index - scroll) as f32 * ROW_HEIGHT;
        let rect = [x, y, w - 9., ROW_HEIGHT];
        self.rule(y);
        let button = self.buttons.len();
        let state = if checked { "已选中" } else { "未选中" };
        let target = if available {
            Button::named(id, state, rect, Action::LegacyImport(Control::Toggle(index)))
        } else {
            Button::disabled(id, state, rect)
        };
        self.buttons.push(target);
        if available && (contains(rect, self.cursor) || focus == Some(index)) {
            self.f.rect(rect, color(PINE, 0.075));
        }
        self.check(x + 6., y + 11., checked, available);
        let ink = if !available {
            FAINT
        } else if checked {
            INK
        } else {
            MUTED
        };
        let start = self.f.text.len();
        self.text(
            [x + 33., y, 324., ROW_HEIGHT],
            fit(desc, 20, false),
            15.,
            ink,
            false,
        );
        let mark = if status.starts_with("转入") {
            ALERT
        } else if available {
            MUTED
        } else {
            FAINT
        };
        self.text(
            [x + w - 139., y, 124., ROW_HEIGHT],
            status,
            14.,
            mark,
            false,
        );
        self.f.text.last_mut().unwrap().style.right_aligned = true;
        self.captions(button, start);
    }

    fn scrollbar(&mut self, [x, y, w, h]: Rect, count: usize, scroll: usize) {
        if count <= VISIBLE_ROWS {
            return;
        }
        let thumb = (h * VISIBLE_ROWS as f32 / count as f32).max(22.);
        let dy = (h - thumb) * scroll as f32 / (count - VISIBLE_ROWS) as f32;
        self.f.rect([x + w - 4., y, 4., h], color(PINE, 0.1));
        rounded(
            self.f,
            [x + w - 4., y + dy, 4., thumb],
            color(PINE, 0.49),
            2.,
            0.,
        );
    }

    fn import(&mut self, state: &State, p: &Preview, engine: &Engine, archive: &archive::Archive) {
        let slots = &p.plan.slots;
        if p.retry {
            self.message(
                [392., 164., 496., 51.],
                "仅重试导入失败的存档，已导入的进度保持不变。",
                "",
            );
        } else {
            self.field(state, "原存档位置", false);
        }
        self.list_header(
            "原版存档",
            p.selected.len(),
            slots.iter().filter(|s| s.selectable()).count(),
            false,
        );
        for (i, slot) in slots.iter().enumerate().skip(p.scroll).take(VISIBLE_ROWS) {
            let check = p.selected.contains(&i);
            let date = slot.day.map_or_else(
                || slot.scene.clone(),
                |d| format!("{}月{}日", d / 100, d % 100),
            );
            let scene = slot
                .node_id
                .as_deref()
                .and_then(|id| engine.node_by_id(id))
                .and_then(|node| archive.scene_title(node))
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("{:04}.sav", slot.source_index), str::to_owned);
            let n = slot.source_index as usize + 1;
            let status = if !slot.selectable() || check && !slot.importable() {
                if slot.blocked.as_deref() == Some("已有相同存档") {
                    "已有相同存档"
                } else if slot.scene.is_empty() {
                    "无法读取存档"
                } else if slot.node_id.is_some() {
                    "无法分配档位"
                } else {
                    "找不到剧情位置"
                }
                .to_owned()
            } else if !check {
                "跳过".to_owned()
            } else if slot.target_slot == n {
                "保留编号".to_owned()
            } else {
                format!("转入空位 {:02}", slot.target_slot)
            };
            self.slot(
                format!("import/slot/{}", slot.source_index),
                i,
                p.scroll,
                p.focused,
                &format!("{n:02}　{date}　{scene}"),
                &status,
                check,
                slot.selectable(),
            );
        }
        if slots.is_empty() {
            let tip = if p.retry {
                "原版文件夹里已找不到这些存档。"
            } else {
                "没有可导入的存档位，可单独导入进度。"
            };
            self.text(PLAN_ROWS, tip, 16., MUTED, true);
        }
        self.scrollbar(PLAN_ROWS, slots.len(), p.scroll);
        let progress = &p.plan.progress;
        let has_read = !progress.read_nodes.is_empty();
        if !p.retry {
            self.option(
                392.,
                131.,
                "全局进度",
                state.include_global,
                Some(Control::Global),
            );
            if has_read {
                self.option(
                    535.,
                    246.,
                    &format!("已读记录  {}", progress.read_nodes.len()),
                    state.include_read,
                    Some(Control::Read),
                );
            }
            self.totals(
                progress.cg.len(),
                progress.music.len(),
                progress.achievements.len(),
            );
        }
        self.message(
            [398., 537., 488., 45.],
            "编号冲突时分配空位，保留本机已有存档。此前的分支历史无法恢复。",
            &state.note,
        );
        let active = p.selection_valid()
            && (!p.selected.is_empty()
                || !p.retry && (state.include_global || state.include_read && has_read));
        self.footer(
            if p.selected.is_empty() {
                "仅导入进度"
            } else {
                "确认导入"
            },
            Control::Apply,
            active,
            state.first_run,
        );
    }

    fn totals(&mut self, cg: usize, music: usize, awards: usize) {
        self.text(
            [398., 505., 482., 26.],
            format!("{cg} 张 CG   ·   {music} 首音乐   ·   {awards} 项成就"),
            14.,
            MUTED,
            false,
        );
    }

    fn export(&mut self, state: &State, data: &transfer::Export) {
        self.field(state, "保存位置", true);
        self.list_header(
            "游戏存档",
            data.selected.len(),
            data.rows.iter().filter(|r| r.data.is_ok()).count(),
            data.needs_template(),
        );
        for (i, row) in data
            .rows
            .iter()
            .enumerate()
            .skip(data.scroll)
            .take(VISIBLE_ROWS)
        {
            let checked = data.selected.contains(&i);
            let (desc, status) = match &row.data {
                Ok(pos) => (
                    format!("{}　{}  {}", row.label, pos.title, pos.text),
                    if checked {
                        format!("{:04}.sav", row.slot - 1)
                    } else {
                        "跳过".into()
                    },
                ),
                Err(reason) => (format!("{}　{reason}", row.label), "无法导出".into()),
            };
            self.slot(
                format!("transfer/slot/{i}"),
                i,
                data.scroll,
                data.focus,
                &desc,
                &status,
                checked,
                row.data.is_ok(),
            );
        }
        if data.rows.is_empty() {
            self.text(
                PLAN_ROWS,
                if data.can_write() {
                    "暂无游戏存档，仍可导出全局进度。"
                } else {
                    "暂无可导出内容"
                },
                16.,
                MUTED,
                true,
            );
        }
        self.scrollbar(PLAN_ROWS, data.rows.len(), data.scroll);
        self.option(392., 183., "全局进度（必选）", true, None);
        let p = &data.progress;
        if !p.read.is_empty() {
            if data.read_available {
                self.option(
                    580.,
                    280.,
                    &format!("已读记录  {}", p.read.len()),
                    data.read,
                    Some(Control::Read),
                );
            } else {
                self.text(
                    [580., 468., 305., 39.],
                    "缺少 read.sav，已读记录将跳过",
                    14.,
                    ALERT,
                    false,
                );
            }
        }
        self.totals(p.cg.len(), p.music.len(), p.achievements.len());
        self.message(
            [398., 537., 488., 45.],
            "新建 savedata_zh 文件夹。收藏、回顾和时间线记录仅保留在本机。",
            &state.note,
        );
        self.footer(
            if data.selected.is_empty() {
                "仅导出进度"
            } else {
                "确认导出"
            },
            Control::Write,
            data.can_write() && !state.root.trim().is_empty(),
            false,
        );
    }

    fn waiting(&mut self, text: &str, progress: Option<f32>) {
        let [x, y, w, _] = self.card;
        self.text([x, y + 78., w, 46.], text, 17., MUTED, true);
        self.f.text.last_mut().unwrap().id = "import.note".into();
        self.f.announce_last_text();
        if let Some(t) = progress {
            self.f
                .rect([x + 55., y + 142., w - 110., 3.], color(PINE, 0.12));
            self.f
                .rect([x + 55., y + 142., (w - 110.) * t, 3.], color(PINE, 0.82));
        }
    }

    fn seal(&mut self, ask: bool) {
        let y = self.card[1] + 105.;
        rounded(self.f, [615., y - 25., 50., 50.], color(PINE, 0.1), 25., 0.);
        if ask {
            self.text([615., y - 25., 50., 50.], "?", 23., PINE, true);
        } else {
            line(self.f, [629., y], [637., y + 8.], color(PINE, 1.));
            line(self.f, [637., y + 8.], [651., y - 8.], color(PINE, 1.));
        }
    }

    fn finish(&mut self, undo: bool, retry: bool) {
        let [x, y, w, h] = self.card;
        let top = y + h - 62.;
        self.rule(top - 15.);
        if undo {
            self.link([x + 19., top, 124., 42.], "撤销本次导入", Control::Undo);
        }
        if retry {
            self.link([x + w - 252., top, 108., 42.], "重试失败项", Control::Retry);
        }
        self.pill(
            [
                if undo || retry { x + w - 124. } else { 592. },
                top,
                96.,
                42.,
            ],
            "完成",
            Some(Action::LegacyImport(Control::Close)),
            true,
        );
    }

    fn exported(&mut self, path: &Path, n: usize) {
        self.seal(false);
        let y = self.card[1];
        let summary = if n == 0 {
            "已导出全局进度".into()
        } else {
            format!("已导出 {n} 个存档和游戏进度")
        };
        self.text([425., y + 141., 430., 36.], summary, 18., INK, true);
        self.text(
            [425., y + 182., 430., 30.],
            "在另一台设备上选择此文件夹即可导入。",
            15.,
            MUTED,
            true,
        );
        let path = display_path(path);
        let lines = text::lines(&path, 446., 14.);
        if lines == 1 {
            self.text([417., y + 213., 446., 30.], path, 14., PINE, true);
        } else {
            // Give the timestamped child directory its own line.
            let (parent, child) = path
                .rmatch_indices(['/', '\\'])
                .nth(1)
                .map_or(("", path.as_str()), |(i, _)| path.split_at(i + 1));
            self.text(
                [417., y + 207., 446., 23.],
                fit(parent, 29, true),
                14.,
                PINE,
                true,
            );
            self.text(
                [417., y + 230., 446., 23.],
                fit(child, 29, true),
                14.,
                PINE,
                true,
            );
        }
        self.finish(false, false);
    }

    fn done(&mut self, state: &State, failures: &[(u32, String)], scroll: usize) {
        let [x, y, w, _] = self.card;
        if state.undo_confirm {
            self.seal(true);
            self.text([x, y + 144., w, 32.], "撤销本次导入？", 18., INK, true);
            self.text(
                [x + 14., y + 181., w - 28., 33.],
                "将移除本次导入的存档，恢复导入前的进度。",
                15.,
                MUTED,
                true,
            );
            self.footer("确认撤销", Control::Undo, true, false);
        } else {
            if failures.is_empty() {
                self.seal(false);
            }
            let top = if failures.is_empty() {
                y + 151.
            } else {
                y + 80.
            };
            let r = [x + 28., top, w - 56., 78.];
            let warn = state.note.contains("无法") || !failures.is_empty();
            label_at(
                self.f,
                "save.result",
                fit(&state.note, 70, false),
                r,
                16.,
                if warn { ALERT } else { INK },
                false,
            );
            self.f.text.last_mut().unwrap().clip = Some(r);
            self.f.announce_last_text();
            if !failures.is_empty() {
                let [left, top, width, _] = FAILURE_ROWS;
                for (i, (slot, error)) in
                    failures.iter().skip(scroll).take(VISIBLE_ROWS).enumerate()
                {
                    let row = top + i as f32 * ROW_HEIGHT;
                    self.rule(row);
                    self.text(
                        [left, row, width - 10., ROW_HEIGHT],
                        format!("{slot:04}  {}", fit(error, 26, false)),
                        15.,
                        MUTED,
                        false,
                    );
                    self.f.text.last_mut().unwrap().id = format!("import.failure.{slot}");
                }
                self.scrollbar(FAILURE_ROWS, failures.len(), scroll);
            }
            self.finish(state.undo.is_some(), !failures.is_empty());
        }
    }
}

// Allow more space for Latin filenames. Keep the end of a long directory
// visible while editing, and never cut through a UTF-8 code point.
fn fit(s: &str, units: usize, tail: bool) -> String {
    let mut left = units * 10;
    let mut chars = s.char_indices();
    while let Some((i, c)) = if tail {
        chars.next_back()
    } else {
        chars.next()
    } {
        let width = if c.is_ascii() { 6 } else { 10 };
        if left < width + 10 {
            return if tail {
                format!("…{}", &s[i + c.len_utf8()..])
            } else {
                format!("{}…", &s[..i])
            };
        }
        left -= width;
    }
    s.to_owned()
}
