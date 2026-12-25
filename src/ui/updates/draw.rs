use super::{Control, Installed, Kind, Pane, Ui, installed, newer, patch, updates};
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
enum Footer {
    None,
    Pair,
    Triple,
}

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
        for text in f
            .text
            .iter_mut()
            .filter(|text| captions.contains(&text.id.as_str()))
        {
            if let Some(button) = &mut button {
                button.add_caption(text);
            } else {
                button = Some(Button::captioned(
                    id.clone(),
                    rect,
                    Action::Update(control),
                    text,
                ));
            }
        }
        if let Some(button) = button {
            self.buttons.push(button);
        }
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
        self.update_button(
            f,
            ENTRY,
            Control::Check,
            &["check_updates", "current_version"],
        );
    }

    pub(in crate::ui) fn draw_update_overlay(&mut self, f: &mut Frame) {
        let Some(pane) = self.updates.pane else {
            return;
        };
        self.buttons.clear();
        self.panel.sliders.clear();
        f.begin_modal();
        let start = (f.quads.len(), f.text.len());
        self.buttons
            .push(Button::pointer_area(SCREEN, Action::Update(Control::Close)));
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
            + usize::from(!self.updates.catalogue.contains_key(&Kind::Patch))
            + usize::from(busy || failed);
        let h = 12. + 45. * rows as f32;
        let y = 610. - h;
        let bounds = [605., y, 370., h];
        self.buttons
            .push(Button::pointer_area(bounds, Action::Ignore));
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
        for kind in Kind::ALL {
            let (need, status) = if kind == Kind::Patch {
                let revision = patch::revision();
                let latest = self.updates.catalogue.get(&kind).filter(|r| newer(kind, r));
                if self.updates.patch_job.is_some() {
                    (true, "更新中…".into())
                } else if let Some(item) = latest {
                    (true, format!("待更新 {} 个补丁", item.pending.len().max(1)))
                } else if patch::image_count() > 0 {
                    (false, format!("已导入 {} 张图片", patch::image_count()))
                } else if revision > 0 {
                    (false, format!("最高修订 #{revision}"))
                } else {
                    (false, "内置版".into())
                }
            } else {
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
                (need, status)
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
            self.update_button(
                f,
                rect,
                action,
                &[
                    &format!("update_name_{kind:?}"),
                    &format!("update_status_{kind:?}"),
                ],
            );
            top += 45.;
        }
        if busy || failed {
            if top > y + 6. {
                f.rect([621., top, 338., 1.], color([40, 108, 83], 0.16));
            }
            f.text(
                "update_message",
                if busy {
                    "正在检查更新…"
                } else {
                    "暂时无法连接，请稍后再试。"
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

    fn update_card(
        &mut self,
        f: &mut Frame,
        title: String,
        info: String,
        footer: Footer,
    ) -> (Paper, Layout) {
        let dy = if matches!(footer, Footer::None) {
            30.
        } else {
            0.
        };
        let extra = matches!(footer, Footer::Triple);
        let paper = Paper::new(false);
        let layout = Layout {
            card: [365., 170. + dy, 550., 380. - 2. * dy],
            // Paper buttons reserve 21 px at each end. Leave room for “前往 GitHub”
            // in both the manual and retry layouts, including the selected state.
            cancel: [if extra { 527. } else { 452. }, 482. + dy, 180., 42.],
            accept: [if extra { 719. } else { 648. }, 482. + dy, 180., 42.],
        };
        f.rect(SCREEN, color([18, 36, 30], 0.34));
        paper.draw(f, &layout);
        self.buttons.push(Button::pointer_area(layout.card, Action::Ignore));
        let close = [854., 178. + dy, 50., 50.];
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
        self.buttons.push(Button::named(
            "updates/Close",
            "关闭",
            close,
            Action::Update(Control::Close),
        ));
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
        (paper, layout)
    }

    fn draw_patch_detail(&mut self, f: &mut Frame) {
        use std::sync::atomic::Ordering;
        let revision = patch::revision();
        let version = if revision == 0 {
            "内置版".into()
        } else {
            format!("最高修订 #{revision}")
        };
        let latest = self
            .updates
            .catalogue
            .get(&Kind::Patch)
            .filter(|r| newer(Kind::Patch, r));
        let need = latest.is_some();
        let fallback = self.updates.patch_fallback();
        let mut info = format!("游戏 v{}　·　{version}", updates::VERSION);
        let images = patch::image_count();
        if images > 0 {
            info.push_str(&format!("　·　本地 {images} 张"));
        }
        let mut notes = Vec::new();
        if let Some(message) = &self.updates.patch_message {
            notes.push(message.clone());
        }
        let mut progress = None;
        let title = if let Some(job) = &self.updates.patch_job {
            let phase = if job.progress.cancel.load(Ordering::Relaxed) {
                "正在取消"
            } else if job.progress.validating.load(Ordering::Relaxed) {
                "正在校验图片"
            } else if job.online && job.progress.direct.load(Ordering::Relaxed) {
                "GitHub 直连下载"
            } else if job.online {
                "GH-Proxy 加速下载"
            } else {
                "正在导入美术文件"
            };
            let percent = job.progress.percent.load(Ordering::Relaxed);
            progress = Some(percent);
            if job.online && job.progress.direct.load(Ordering::Relaxed) {
                notes.push("加速线路不可用，已切换到 GitHub 重新下载。".into());
            }
            notes.push("可以关闭弹窗，更新完成后会自动应用。".into());
            let count = job.progress.packages.load(Ordering::Relaxed);
            let current = job.progress.package.load(Ordering::Relaxed);
            if count > 1 {
                format!("{phase}　{current}/{count}　{percent}%")
            } else {
                format!("{phase}　{percent}%")
            }
        } else if fallback {
            if let Some(item) = latest {
                if notes.is_empty() {
                    notes.push("加速和直连均失败，请前往 GitHub 下载美术包。".into());
                }
                let failed = self.updates.failed_patch(item).unwrap_or(item);
                notes.push(format!("请选择 clannad-remake-{}.zip。", failed.tag));
            } else {
                notes.push("暂时无法检查更新，可前往 GitHub 查看适用的美术包。".into());
            }
            notes.push("下载后点击「本地导入」选择 ZIP，无需解压。".into());
            "手动更新美术".to_string()
        } else if let Some(item) = latest {
            info.push_str(&format!("　·　{:.1} MB", item.bytes as f64 / 1e6));
            notes.push("优先通过 GH-Proxy 下载，失败后自动直连 GitHub。".into());
            for part in &item.pending {
                notes.push(format!(
                    "补丁 #{}　{:.1} MB",
                    part.revision().unwrap(),
                    part.bytes as f64 / 1e6
                ));
                notes.extend(part.notes.iter().cloned());
            }
            if item.pending.is_empty() {
                notes.push("仅替换有改动的立绘、CG 和背景，更新后立即生效。".into());
            }
            format!("美术更新 · {} 个补丁", item.pending.len().max(1))
        } else {
            if self.updates.failed {
                notes.push("暂时无法连接更新服务，仍可从本地导入。".into());
            } else if self.updates.request.is_some() {
                notes.push("正在检查可用的美术更新…".into());
            } else if notes.is_empty() {
                notes.push("当前游戏版本暂无新的美术更新。".into());
            }
            "美术更新".to_string()
        };
        if progress.is_none() && (!fallback || !need) {
            notes.push("可多选美术补丁 ZIP 或 PNG、WebP 图片，两类不能混选。".into());
            notes.push("图片请保留原编号和尺寸，例如 CGNG10.png。".into());
        }
        let (paper, layout) = self.update_card(
            f,
            title,
            info,
            if fallback && need {
                Footer::Triple
            } else {
                Footer::Pair
            },
        );
        if progress.is_some() {
            f.accessible_status.push("update_subject".into());
            if let Some(text) = f.text.iter_mut().find(|text| text.id == "update_subject") {
                text.accessible_heading = None;
            }
        }
        self.draw_update_notes(f, &notes, layout.card[1]);
        if let Some(percent) = progress {
            rounded(f, [424., 361., 430., 5.], color(paper.accent, 0.15), 2., 0.);
            if percent > 0 {
                rounded(
                    f,
                    [424., 361., 4.3 * percent as f32, 5.],
                    color(paper.accent, 1.),
                    2.,
                    0.,
                );
            }
        }
        let buttons = if progress.is_some() {
            [
                (layout.cancel, Control::CancelPatch, "取消更新"),
                (layout.accept, Control::Close, "后台更新"),
            ]
        } else if fallback {
            if need {
                let rect = [390., 482., 122., 42.];
                let focus = self.update_selected(rect, Control::Download);
                label_at(
                    f,
                    "patch_retry",
                    "重新下载",
                    [390., 491., 122., 28.],
                    15.,
                    if focus { paper.accent } else { paper.muted },
                    focus,
                );
                self.update_button(f, rect, Control::Download, &["patch_retry"]);
            }
            [
                (layout.cancel, Control::ImportPatch, "本地导入"),
                (layout.accept, Control::PatchRelease, "前往 GitHub"),
            ]
        } else if need {
            [
                (layout.cancel, Control::ImportPatch, "本地导入"),
                (layout.accept, Control::Download, "立即更新"),
            ]
        } else {
            [
                (layout.cancel, Control::ImportPatch, "本地导入"),
                (layout.accept, Control::Close, "完成"),
            ]
        };
        for (rect, action, caption) in buttons {
            paper.button(
                f,
                rect,
                caption,
                matches!(
                    action,
                    Control::Download | Control::PatchRelease | Control::Close
                ),
                false,
                self.update_selected(rect, action),
            );
            let text = f.text.last_mut().expect("paper button caption");
            self.buttons.push(Button::captioned(
                format!("updates/{action:?}"),
                rect,
                Action::Update(action),
                text,
            ));
        }
    }

    fn draw_update_detail(&mut self, f: &mut Frame, kind: Kind) {
        if kind == Kind::Patch {
            return self.draw_patch_detail(f);
        }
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
              "下载同一倍率、同一版本的全部分包，然后在「环境设置 → 显示与画面 → 素材清晰度」中一起选择并导入。".into(),
              "高清素材为可选内容，使用标准画质即可正常游玩。".into()]
        } else if item.notes.is_empty() && !need {
            vec!["当前游戏无需更新。".into()]
        } else if item.notes.is_empty() {
            vec!["完整更新内容请查看发布页。".into()]
        } else {
            item.notes.clone()
        };
        let downloadable = self.can_download(kind);
        let footer = if downloadable {
            Footer::Pair
        } else {
            Footer::None
        };
        let (paper, layout) = self.update_card(f, title, info, footer);
        self.draw_update_notes(f, &notes, layout.card[1]);
        if !downloadable {
            return;
        }
        for (rect, action, caption) in [
            (layout.cancel, Control::Back, "返回"),
            (layout.accept, Control::Download, "前往下载"),
        ] {
            paper.button(
                f,
                rect,
                caption,
                action == Control::Download,
                false,
                self.update_selected(rect, action),
            );
            let text = f.text.last_mut().expect("paper button caption");
            self.buttons.push(Button::captioned(
                format!("updates/{action:?}"),
                rect,
                Action::Update(action),
                text,
            ));
        }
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
