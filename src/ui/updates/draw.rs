use super::{Control, Installed, Kind, Pane, Ui, installed, newer, updates};
use crate::fonts::FontTarget;
use crate::ui::{
    Action, Button, Frame, Rect, TextStyle,
    confirm::{
        Layout,
        paper::{Paper, label_at},
    },
    contains,
    settings_design::{ACCENT, INK, MUTED, color, line, rounded_all_corners as rounded},
};
use glyphon::Weight;

pub(super) const ENTRY: Rect = [788., 624., 184., 38.];
const SCREEN: Rect = [0., 0., 1280., 720.];

fn stamp(day: u32) -> String {
    format!("{}.{:02}.{:02}", day / 10000, day / 100 % 100, day % 100)
}
fn refresh_icon(f: &mut Frame, x: f32, y: f32) {
    let tint = color([40, 99, 76], 1.);
    for s in [-1., 1.] {
        let point = |a: f32, b: f32| [x + s * a, y + s * b];
        for i in 0..10 {
            let angle = |i: i32| {
                let a = 0.12 + i as f32 * 0.253;
                point(7. * a.cos(), 7. * a.sin())
            };
            line(f, angle(i), angle(i + 1), tint);
        }
        line(f, point(-6., 8.), point(-6., 3.), tint);
        line(f, point(-6., 3.), point(-1., 3.), tint);
    }
}

impl Ui {
    fn update_button(&mut self, f: &mut Frame, rect: Rect, control: Control, captions: &[&str]) {
        let id = control.id();
        let mut button: Option<Button> = None;
        for text in f.text.iter_mut().filter(|text| captions.contains(&text.id.as_str())) {
            if let Some(button) = &mut button { button.add_caption(text); }
            else { button = Some(Button::captioned(id.clone(), rect, Action::Update(control), text)); }
        }
        if let Some(button) = button { self.buttons.push(button); }
    }
    fn update_selected(&self, rect: Rect, control: Control) -> bool {
        if self.menu.keyboard {
            self.updates.focus == Some(control)
        } else {
            contains(rect, self.update_pointer(self.cursor))
        }
    }

    pub(in crate::ui) fn draw_update_entry(&mut self, f: &mut Frame) {
        let (_, _, lift) = self.settings_hover_style(ENTRY);
        if self.updates.open() || contains(ENTRY, self.update_pointer(self.cursor)) {
            rounded(f, ENTRY, color([250, 255, 240], 0.46), 6., 0.);
        }
        refresh_icon(f, 808., 643. - lift);
        f.text(
            "check_updates",
            "检查更新",
            [825., 631. - lift, 78., 26.],
            16.,
            INK,
        );
        f.text(
            "current_version",
            format!("v{}", updates::VERSION),
            [905., 633. - lift, 62., 23.],
            14.,
            MUTED,
        );
        self.update_button(f, ENTRY, Control::Check, &["check_updates", "current_version"]);
    }

    pub(in crate::ui) fn draw_update_overlay(&mut self, f: &mut Frame) {
        let Some(pane) = self.updates.pane else {
            return;
        };
        self.buttons.clear();
        self.panel.sliders.clear();
        f.begin_modal();
        let start = (f.quads.len(), f.text.len());
        self.buttons.push(Button::pointer_area(SCREEN, Action::Update(Control::Close)));
        match pane {
            Pane::Menu => self.draw_update_menu(f),
            Pane::Detail(kind) => self.draw_update_detail(f, kind),
        }
        if !self.settings.no_window_animation
            && let Some(since) = self.updates.opened
        {
            let t = (since.elapsed().as_secs_f32() / 0.18).min(1.);
            let alpha = 1. - (1. - t).powi(3);
            for quad in &mut f.quads[start.0..] {
                quad.tint[3] *= alpha;
                quad.bottom_tint[3] *= alpha;
            }
            for text in &mut f.text[start.1..] {
                text.color[3] = (text.color[3] as f32 * alpha) as u8;
            }
        }
    }

    fn draw_update_menu(&mut self, f: &mut Frame) {
        let busy = self.updates.request.is_some();
        let failed = self.updates.failed;
        let rows = self.updates.catalogue.len()
            + usize::from(!self.updates.catalogue.contains_key(&Kind::Game))
            + usize::from(busy || failed);
        let h = 12. + 45. * rows as f32;
        let y = 610. - h;
        let bounds = [605., y, 370., h];
        self.buttons.push(Button::pointer_area(bounds, Action::Ignore));
        rounded(
            f,
            [602., y - 1., 376., h + 7.],
            color([20, 75, 50], 0.10),
            14.,
            0.,
        );
        rounded(f, bounds, color([255, 254, 248], 1.), 12., 0.);
        f.quads.last_mut().unwrap().bottom_tint = color([236, 248, 238], 1.);
        rounded(f, bounds, color([152, 198, 173], 1.), 12., 1.);
        for i in 0..7 {
            let size = (7 - i) as f32;
            f.rect(
                [880. - size, 609. + i as f32, size * 2., 1.1],
                color([236, 248, 238], 1.),
            );
        }
        let mut top = y + 6.;
        if !self.updates.catalogue.contains_key(&Kind::Game) {
            f.text(
                "update_local",
                format!("Switch 版 v{}　·　独立发布", updates::VERSION),
                [627., top + 11., 325., 25.],
                15.,
                INK,
            );
            top += 45.;
        }
        for kind in Kind::ALL {
            let Some(item) = self.updates.catalogue.get(&kind) else {
                continue;
            };
            let need = newer(kind, item);
            let status = if need {
                format!(
                    "可更新至 {}",
                    item.pack_date()
                        .map(stamp)
                        .unwrap_or_else(|| item.tag.clone())
                )
            } else if kind == Kind::Game {
                if item.tag == format!("v{}", updates::VERSION) {
                    "已是最新版本"
                } else {
                    "本地版本较新"
                }
                .to_string()
            } else {
                match installed(kind) {
                    Installed::Missing => "未安装".to_string(),
                    Installed::Undated => "已安装 · 版本未知".to_string(),
                    Installed::Dated(date) => format!("已安装 {}", stamp(date)),
                }
            };
            let rect = [621., top, 338., 45.];
            let action = Control::Details(kind);
            if top > y + 6. {
                f.rect([621., top, 338., 1.], color([40, 108, 83], 0.16));
            }
            if self.update_selected(rect, action) {
                rounded(f, rect, color([60, 145, 103], 0.10), 5., 0.)
            }
            f.text(
                format!("update_name_{kind:?}"),
                kind.label(),
                [627., top + 11., 142., 25.],
                15.,
                INK,
            );
            f.styled_text(
                format!("update_status_{kind:?}"),
                status,
                [764., top + 12., 167., 23.],
                14.,
                if need { ACCENT } else { MUTED },
                TextStyle {
                    right_aligned: true,
                    weight: if need {
                        Weight::SEMIBOLD
                    } else {
                        Weight::NORMAL
                    },
                    ..Default::default()
                },
            );
            for s in [-1., 1.] {
                line(
                    f,
                    [948., top + 22.],
                    [943., top + 22. + s * 5.],
                    color([57, 110, 84], 0.9),
                );
            }
            self.update_button(f, rect, action, &[&format!("update_name_{kind:?}"), &format!("update_status_{kind:?}")]);
            top += 45.;
        }
        if busy || failed {
            if top > y + 6. {
                f.rect([621., top, 338., 1.], color([40, 108, 83], 0.16));
            }
            f.text(
                "update_message",
                if busy {
                    "正在读取 SD 卡版本清单…"
                } else {
                    "请检查游戏目录下的 updates.json。"
                },
                [627., top + 12., 265., 25.],
                14.,
                MUTED,
            );
            f.announce_last_text();
            if failed {
                let rect = [887., top + 4., 67., 36.];
                if self.update_selected(rect, Control::Check) {
                    rounded(f, rect, color([60, 145, 103], 0.1), 6., 0.)
                }
                f.text(
                    "update_retry",
                    "重试",
                    [913., top + 12., 42., 25.],
                    15.,
                    ACCENT,
                );
                self.update_button(f, rect, Control::Check, &["update_retry"]);
            }
        }
    }

    fn draw_update_detail(&mut self, f: &mut Frame, kind: Kind) {
        let item = &self.updates.catalogue[&kind];
        let need = newer(kind, item);
        let title = if kind == Kind::Game {
            format!(
                "{} {}",
                if need {
                    "发现新版本"
                } else {
                    "更新记录"
                },
                item.tag
            )
        } else {
            kind.label().into()
        };
        let current = if kind == Kind::Game {
            format!("当前版本 v{}　·　", updates::VERSION)
        } else {
            match installed(kind) {
                Installed::Dated(date) => format!("当前版本 {}　·　", stamp(date)),
                Installed::Undated => "已安装 · 版本未知　·　".into(),
                Installed::Missing => String::new(),
            }
        };
        let info = format!("{current}{} 发布", item.published_at);
        let notes = if kind != Kind::Game {
            vec![format!("本版共 {} 个 ZIP 文件，合计约 {:.1} GB。",item.parts,item.bytes as f64/1e9),
              "在电脑上解压同一版本的全部分包，将 art-upscaled 文件夹合并到 SD 卡的 switch/clannad-remake/assets 目录，重启后在「素材清晰度」中选择高清。".into(),
              "高清素材为可选内容，使用标准画质即可正常游玩。".into()]
        } else if item.notes.is_empty() {
            vec!["请在电脑上查看项目的 Switch 构建说明。".into()]
        } else {
            item.notes.clone()
        };
        let dy = 30.;
        let paper = Paper::new(false);
        let layout = Layout {
            card: [365., 170. + dy, 550., 380. - 2. * dy],
            cancel: [487., 482. + dy, 146., 42.],
            accept: [649., 482. + dy, 146., 42.],
        };
        f.rect(SCREEN, color([18, 36, 30], 0.34));
        paper.draw(f, &layout);
        self.buttons.push(Button::pointer_area(layout.card, Action::Ignore));
        let close = [861., 185. + dy, 36., 36.];
        if self.update_selected(close, Control::Close) {
            rounded(f, close, color(paper.accent, 0.10), 18., 0.);
        }
        for s in [-1., 1.] {
            line(
                f,
                [873., 203. + dy + s * 6.],
                [885., 203. + dy - s * 6.],
                color(paper.muted, 1.),
            )
        }
        self.buttons.push(Button::named("updates/Close", "关闭", close, Action::Update(Control::Close)));
        label_at(
            f,
            "update_subject",
            title,
            [402., 194. + dy, 476., 43.],
            27.,
            paper.ink,
            true,
        );
        f.text.last_mut().unwrap().accessible_heading = Some(0);
        label_at(
            f,
            "update_date",
            info,
            [393., 243. + dy, 494., 26.],
            15.,
            paper.muted,
            false,
        );
        self.draw_update_notes(f, &notes, layout.card[1]);
    }

    fn draw_update_notes(&mut self, f: &mut Frame, notes: &[String], card_top: f32) {
        let track = [873., card_top + 112., 20., 158.];
        self.updates.track = track;
        let size = 16. * f.fonts.size_scale(FontTarget::Ui);
        let clip = [400., track[1], 472., track[3]];
        let heights: Vec<_> = notes
            .iter()
            .map(|s| crate::ui::text::lines(s, 444., size) as f32 * size * 1.5)
            .collect();
        let height = heights.iter().sum::<f32>() + 9. * notes.len().saturating_sub(1) as f32;
        let max = (height - clip[3]).max(0.);
        self.updates.max_offset = max;
        self.updates.offset = self.updates.offset.min(max);
        let mut y = clip[1] - self.updates.offset;
        self.updates.note_bounds.clear();
        for (i, (note, h)) in notes.iter().zip(heights).enumerate() {
            self.updates.note_bounds.push((y + self.updates.offset, h));
            if y + h > clip[1] && y < clip[1] + clip[3] {
                if y + 9. >= clip[1] && y + 16. < clip[1] + clip[3] {
                    f.rect([406., y + 9., 6., 6.], color([90, 155, 137], 1.));
                    let q = f.quads.last_mut().unwrap();
                    q.pivot = [409., y + 12.];
                    q.rotation = std::f32::consts::FRAC_PI_4;
                }
                f.text(
                    format!("update_note_{i}"),
                    note,
                    [423., y, 444., h + 1.],
                    size,
                    [48, 77, 76, 255],
                );
                let text = f.text.last_mut().unwrap();
                text.clip = Some(clip);
                text.font_size_is_final = true;
            }
            y += h + 9.;
        }
        if max > 0. {
            let thumb = (clip[3] * clip[3] / height).max(15.);
            rounded(
                f,
                [881., clip[1], 5., clip[3]],
                color([39, 100, 86], 0.09),
                2.5,
                0.,
            );
            rounded(
                f,
                [
                    881.,
                    clip[1] + (clip[3] - thumb) * self.updates.offset / max,
                    5.,
                    thumb,
                ],
                color([118, 173, 159], 1.),
                2.5,
                0.,
            );
        }
    }
}
