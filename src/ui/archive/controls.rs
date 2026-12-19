//! Shared archive controls for the album, branch list and confirmation overlay.
use super::*;

pub(super) struct BranchPage {
    pub(super) paths: Vec<PathBuf>,
    pub(super) manual_list: Vec<usize>,
    pub(super) manual_scroll: usize,
}

pub(super) struct Prompt {
    slot: usize,
    path: PathBuf,
    preview: Option<Card>,
    pending: Option<Pending>,
    accept: bool,
}

impl Archive {
    // Warm only the selected card. Scrolling the album must remain thumbnail-only.
    pub(in crate::ui) fn hint_selected(&self, frame: &mut Frame) {
        if frame.original_pack.is_some() {
            return;
        }
        let card = if let Some(prompt) = &self.prompt {
            prompt.preview.as_ref()
        } else {
            self.selection.and_then(|id| {
                self.visible_slots()
                    .into_iter()
                    .zip(&self.slots)
                    .find_map(|(slot, entry)| match entry {
                        Slot::Saved(card) if slot == id => Some(card),
                        _ => None,
                    })
            })
        };
        if let Some(card) = card {
            for q in card
                .picture
                .iter()
                .filter(|q| q.texture != 0 && q.original.is_none())
                .take(4)
            {
                let key = crate::render::ArtKey::Bundled(q.texture);
                if !frame.upcoming.contains(&key) {
                    frame.upcoming.push(key);
                }
            }
        }
    }

    pub(super) fn prompt_loading(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| p.pending.is_some())
    }
}

impl Ui {
    pub(in crate::ui) fn archive_mode(&mut self, auto: bool) {
        if self.view != View::Load {
            return;
        }
        if self.archive.opening {
            self.archive.requested_auto = auto;
            if self.archive.branch_paths.is_some() {
                self.show_archive_page(None);
            }
            return;
        }
        if self.archive.branches.is_some() == auto {
            return;
        }
        if auto {
            let paths = match &self.archive.branch_paths {
                Some(Ok(paths)) => paths.clone(),
                None => return,
                Some(Err(error)) => {
                    self.notify(format!("读取分支存档失败：{error}"));
                    return;
                }
            };
            let rows = (1..=paths.len()).collect();
            self.archive.branches = Some(BranchPage {
                paths,
                manual_list: std::mem::replace(&mut self.archive.list, rows),
                manual_scroll: std::mem::take(&mut self.archive.scroll),
            });
        } else if let Some(previous) = self.archive.branches.take() {
            self.archive.list = previous.manual_list;
            self.archive.scroll = previous.manual_scroll;
        }
        self.archive.drag = None;
        self.refresh_archive(vec![]);
    }

    pub(super) fn archive_path(&self, slot: usize) -> Option<PathBuf> {
        if slot > 0
            && let Some(branches) = &self.archive.branches
        {
            return branches.paths.get(slot - 1).cloned();
        }
        Some(self.slot(slot))
    }

    pub(in crate::ui) fn request_archive(&mut self, slot: usize) {
        let Some(path) = self.archive_path(slot) else {
            return;
        };
        let saving = self.view == View::Save;
        if saving && (slot == 0 || !path.exists()) {
            self.save(slot);
            return;
        }
        self.confirm_archive(slot, path);
    }

    pub(in crate::ui) fn request_resume(&mut self) {
        if self.archive.resume {
            self.confirm_archive(0, self.resume_path());
        }
    }

    fn confirm_archive(&mut self, slot: usize, path: PathBuf) {
        let saving = self.view == View::Save;
        let cached = self
            .archive
            .visible_slots()
            .into_iter()
            .zip(&self.archive.slots)
            .find(|(id, _)| *id == slot && slot != 0)
            .map(|(_, entry)| entry);
        let (preview, pending) = match cached {
            Some(Slot::Saved(card)) => (Some(card.clone()), None),
            Some(Slot::Unavailable) if saving => (None, None),
            _ => (
                None,
                Some(
                    self.archive
                        .reader
                        .start(Request::Page(vec![(slot, path.clone())])),
                ),
            ),
        };
        self.archive.cancel_double_click();
        self.archive.drag = None;
        self.archive.prompt = Some(Prompt {
            slot,
            path,
            preview,
            pending,
            accept: false,
        });
        self.buttons.clear();
    }

    pub(super) fn poll_archive_prompt(&mut self) {
        let Some(prompt) = &self.archive.prompt else {
            return;
        };
        let Some(pending) = &prompt.pending else {
            return;
        };
        let preview = match pending.events.try_recv() {
            Ok(ReadEvent::Row(id, data)) => data.and_then(|d| d.card(self, id)),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            _ => None,
        };
        if preview.is_none() && self.view == View::Load {
            self.archive_decide(false);
            self.notify("存档不可用");
        } else if let Some(prompt) = &mut self.archive.prompt {
            prompt.pending = None;
            prompt.preview = preview;
        }
    }

    pub(in crate::ui) fn read_selected(&mut self) {
        if self.view == View::Load
            && let Some(slot) = self.archive.selection
        {
            self.request_archive(slot);
        }
    }

    pub(in crate::ui) fn archive_decide(&mut self, accept: bool) {
        if accept && self.archive.prompt_loading() {
            return;
        }
        if let Some(prompt) = self.archive.prompt.take() {
            self.buttons.clear();
            if accept {
                if self.view == View::Save {
                    self.save(prompt.slot);
                } else if self.view == View::Load {
                    self.load_progress(prompt.path);
                }
            }
        }
    }

    pub(super) fn archive_prompt_key(&mut self, key: &Key) -> Option<Signal> {
        let prompt = self.archive.prompt.as_mut()?;
        match key {
            Key::Named(NamedKey::Escape) => self.archive_decide(false),
            Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown) => prompt.accept = true,
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp) => prompt.accept = false,
            Key::Named(NamedKey::Tab) => prompt.accept = !prompt.accept,
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                let accept = prompt.accept;
                return Some(self.perform(Action::ArchiveDecide(accept)));
            }
            _ => {}
        }
        Some(Signal::None)
    }

    pub(super) fn archive_heading(&self, f: &mut Frame, muted: [u8; 4]) {
        let saving = self.view == View::Save;
        let auto = self.archive.branches.is_some();
        let list = self.archive.is_list();
        let ink = self.menu.palette.ink;
        let divider = if saving { 261. } else { 291. };
        f.styled_text(
            "panel_heading",
            if saving {
                "保存故事"
            } else {
                "回到故事里"
            },
            [99., 65., 191., 56.],
            33.,
            ink,
            TextStyle {
                weight: Weight::BOLD,
                ..Default::default()
            },
        );
        f.rect([divider, 82., 1., 22.], self.menu_accent(0.6));
        let hint = if saving {
            "单击档位，保存当前画面。"
        } else if auto {
            "保留最近 10 次选择前的进度，读取后可重新选择。"
        } else if list {
            "上下滚动，双击读取。"
        } else {
            "单击选中，双击读取。"
        };
        f.text(
            "archive_hint",
            hint,
            [divider + 21., 79., 395., 28.],
            15.,
            muted,
        );
        if list {
            let n = self.archive.list.len();
            let scroll = self.archive.scroll;
            let end = (scroll + self.archive.rows()).min(n);
            let total = if auto {
                format!("分支存档   {n} / 10")
            } else {
                format!("本页存档   {} 个", self.archive.list_used)
            };
            let right = if auto { 1180. } else { 736. };
            let has_range = n > self.archive.rows();
            let style = TextStyle {
                right_aligned: true,
                ..Default::default()
            };
            f.styled_text(
                "archive_count",
                total,
                [right - if has_range { 272. } else { 150. }, 79., 150., 28.],
                15.,
                muted,
                style,
            );
            if has_range {
                f.styled_text(
                    "archive_range",
                    format!("第 {}–{end} {}", scroll + 1, if auto { "条" } else { "行" }),
                    [right - 116., 79., 116., 28.],
                    15.,
                    muted,
                    TextStyle {
                        right_aligned: true,
                        ..Default::default()
                    },
                );
            }
            if !auto {
                f.rect([750., 82., 1., 22.], self.menu_accent(0.6));
            }
        }
        f.rect([100., 129., 1080., 1.], self.menu_accent(0.6));
        if auto && self.archive.list.is_empty() {
            f.styled_text(
                "archive_empty",
                "作出剧情选择后，可以在这里回到选择前。",
                [150., 332., 980., 44.],
                20.,
                muted,
                TextStyle {
                    centered: true,
                    ..Default::default()
                },
            );
        }
    }

    pub(super) fn archive_footer(&mut self, f: &mut Frame) {
        f.rect([100., 588., 1080., 1.], self.menu_accent(0.6));
        self.archive_button(
            f,
            "archive_back",
            "←  返回",
            [96., 606., 76., 42.],
            Some(Action::Back),
            Kind::Text(None),
        );
        let saving = self.view == View::Save;
        let automatic = self.archive.branches.is_some();
        if !saving {
            f.rect([174., 614., 1., 26.], self.menu_accent(0.6));
            for (auto, x, id, text) in [
                (false, 184., "archive_manual", "普通存档"),
                (true, 301., "archive_auto", "自动存档"),
            ] {
                self.archive_button(
                    f,
                    id,
                    text,
                    [x, 606., 116., 42.],
                    Some(Action::ArchiveMode(auto)),
                    Kind::Tab(auto == automatic),
                );
            }
        }
        if !saving && self.archive.resume {
            self.archive_button(
                f,
                "archive_resume",
                "继续上次",
                [764., 606., 116., 42.],
                Some(Action::Continue),
                Kind::Text(None),
            );
        }
        let (id, label, x, action) = if saving {
            ("quick_save", "快速存档", 1020., Some(Action::Save(0)))
        } else {
            (
                "quick_load",
                "快速读档",
                893.,
                self.archive.quick.then_some(Action::PickArchive(0)),
            )
        };
        let key = if saving { "F5" } else { "F9" };
        let shortcut = matches!(
            (saving, self.mapped_action(key)),
            (true, Some(Action::Save(0))) | (false, Some(Action::Load(0)))
        )
        .then_some(key);
        self.archive_button(
            f,
            id,
            label,
            [x, 606., 158., 42.],
            action,
            Kind::Text(shortcut),
        );
        if !saving {
            let read = self.archive.selection.map(|_| Action::ArchiveRead);
            self.archive_button(
                f,
                "archive_read",
                "读取存档",
                [1064., 606., 116., 42.],
                read,
                Kind::Read,
            );
        }
    }

    fn footer_hover(&mut self, rect: Rect, hot: bool) -> f32 {
        if self.settings.no_window_animation {
            return if hot { 1. } else { 0. };
        }
        let controls = &mut self.archive.footer_hover;
        if let Some((_, amount)) = controls.iter().find(|(r, _)| *r == rect) {
            return *amount;
        }
        if hot {
            controls.push((rect, 0.));
        }
        0.
    }

    fn archive_button(
        &mut self,
        f: &mut Frame,
        id: &str,
        label: &str,
        rect: Rect,
        action: Option<Action>,
        kind: Kind,
    ) {
        let [x, y, w, h] = rect;
        let enabled = action.is_some();
        let hot = enabled && contains(rect, self.menu.local_point(false, self.cursor));
        let dark = self.menu.palette.dark;
        let accent = if dark { [166, 212, 235] } else { [45, 97, 125] };
        let color = settings_design::color;
        let mut ink = [accent[0], accent[1], accent[2], 255];
        let label_height = (24. * f.fonts.size_scale(FontTarget::Ui)).min(h - 10.);
        let mut label_width = w;
        match kind {
            Kind::Text(_) | Kind::Tab(_) | Kind::Read => {
                let active = matches!(kind, Kind::Tab(true));
                let hover = if enabled && !self.archive.confirming() && self.archive.drag.is_none()
                {
                    self.footer_hover(rect, hot && self.menu.pointer_ready())
                } else {
                    0.
                };
                let muted = if dark { [197, 213, 225] } else { [69, 89, 105] };
                let rest = if active || matches!(kind, Kind::Read) {
                    accent
                } else {
                    muted
                };
                let focus = if dark { [230, 247, 255] } else { [17, 81, 117] };
                for i in 0..3 {
                    ink[i] =
                        (rest[i] as f32 + (focus[i] as f32 - rest[i] as f32) * hover).round() as u8;
                }
                if !enabled {
                    ink[3] = 125;
                }
                let amount = if active { 1. } else { hover };
                if amount > 0.005 {
                    let width = if active { 48. } else { 36. * amount };
                    f.rect(
                        [x + (w - width) / 2., y + h - 4., width, 2.],
                        color(accent, amount),
                    );
                }
                if let Kind::Text(Some(key)) = kind {
                    label_width -= 28.;
                    let key_center = x + w / 2. + label_height * 4. / 3. + 4.;
                    let mut hint = ink;
                    hint[3] = (ink[3] as f32 * 0.72) as u8;
                    f.styled_text(
                        "archive_shortcut",
                        key,
                        [key_center - 16., y + (h - 20.) / 2., 32., 22.],
                        13.,
                        hint,
                        TextStyle {
                            centered: true,
                            weight: Weight::MEDIUM,
                            ..Default::default()
                        },
                    );
                }
            }
            Kind::Outline | Kind::Primary => {
                if matches!(kind, Kind::Primary) {
                    f.rect(
                        rect,
                        color(if hot { [31, 78, 105] } else { [51, 105, 132] }, 1.),
                    );
                    ink = [255; 4];
                } else {
                    f.rect(
                        rect,
                        if hot {
                            color(accent, 0.18)
                        } else {
                            self.menu_control(false)
                        },
                    );
                }
                f.rect(rect, color(accent, if hot { 0.9 } else { 0.35 }));
                f.quads.last_mut().unwrap().rounding = [3., 1.];
            }
        }
        f.styled_text(
            id,
            label,
            [x, y + (h - label_height) / 2., label_width, label_height],
            16.,
            ink,
            TextStyle {
                centered: true,
                weight: if matches!(kind, Kind::Tab(true) | Kind::Read) {
                    Weight::BOLD
                } else {
                    Weight::MEDIUM
                },
                ..Default::default()
            },
        );
        if let Some(action) = action {
            let semantic_id = if let Action::ArchiveDecide(yes) = &action {
                format!("confirm/{yes}")
            } else {
                id.into()
            };
            let name = match kind {
                Kind::Tab(selected) => {
                    format!("{label}，{}", if selected { "已选中" } else { "未选中" })
                }
                Kind::Text(Some(key)) => format!("{label}，{key}"),
                _ => label.into(),
            };
            self.buttons
                .push(Button::named(semantic_id, name, rect, action));
        } else if cfg!(feature = "accessibility") {
            self.buttons.push(Button::disabled(id, label, rect));
        }
    }

    pub(super) fn draw_archive_prompt(&mut self, f: &mut Frame) {
        let Some(prompt) = &self.archive.prompt else {
            return;
        };
        self.buttons.clear();
        f.begin_overlay();
        f.rect([0., 0., 1280., 720.], [0.005, 0.017, 0.038, 0.48]);
        let p = self.menu.palette;
        let saving = self.view == View::Save;
        let branch = prompt.slot != 0 && self.archive.branches.is_some();
        let title = if saving {
            "覆盖这份存档吗？"
        } else if branch {
            "回到做出选择之前吗？"
        } else {
            "读取这份存档吗？"
        };
        let label = if prompt.slot == 0 && prompt.path == self.resume_path() {
            "继续上次".into()
        } else if prompt.slot == 0 {
            "快速存档".into()
        } else {
            format!(
                "{} {:02}",
                if branch {
                    "分支自动存档"
                } else {
                    "普通存档"
                },
                prompt.slot
            )
        };
        f.rect(
            [368., 203., 544., 314.],
            if p.dark {
                [0.012, 0.029, 0.044, 1.]
            } else {
                [0.967, 0.980, 0.964, 1.]
            },
        );
        f.quads.last_mut().unwrap().rounding = [6., 0.];
        f.styled_text(
            "confirm_archive",
            title,
            [403., 229., 475., 41.],
            24.,
            p.ink,
            TextStyle {
                weight: Weight::SEMIBOLD,
                ..Default::default()
            },
        );
        f.rect([403., 287., 474., 105.], self.menu_control(false));
        if let Some(card) = &prompt.preview {
            let [ox, oy, w, h] = preview_rect(prompt.slot, branch);
            let scale = (145.0_f32 / w).min(83. / h);
            f.quads.extend(card.picture.iter().cloned().map(|mut q| {
                let [x, y, qw, qh] = q.rect;
                q.rect = [
                    414. + (x - ox) * scale,
                    339. - h * scale / 2. + (y - oy) * scale,
                    qw * scale,
                    qh * scale,
                ];
                q
            }));
            f.text(
                "confirm_archive_scene",
                caption(&format!("{}　{}", card.date, card.title), 290., 16.),
                [575., 326., 295., 26.],
                16.,
                p.ink,
            );
            f.text(
                "confirm_archive_time",
                &card.saved_at,
                [575., 353., 295., 25.],
                14.,
                p.ink,
            );
            f.game_text(
                "confirm_archive_line",
                caption(&card.line, 463., 15.),
                [403., 400., 474., 28.],
                15.,
                p.ink,
            );
        } else {
            f.text(
                "confirm_archive_broken",
                if prompt.pending.is_some() {
                    "读取中…"
                } else {
                    "此存档无法读取，覆盖后将无法恢复。"
                },
                [403., 400., 475., 28.],
                15.,
                p.ink,
            );
        }
        f.styled_text(
            "confirm_archive_label",
            label,
            [575., 296., 295., 30.],
            18.,
            p.ink,
            TextStyle {
                weight: Weight::BOLD,
                ..Default::default()
            },
        );
        let accept = prompt.accept;
        for (id, label, x, w, yes) in [
            ("archive_cancel", "取消", 685., 73., false),
            (
                "archive_ok",
                if saving { "覆盖" } else { "读取" },
                769.,
                108.,
                true,
            ),
        ] {
            self.archive_button(
                f,
                id,
                label,
                [x, 446., w, 41.],
                (!yes || !self.archive.prompt_loading()).then_some(Action::ArchiveDecide(yes)),
                if yes == accept {
                    Kind::Primary
                } else {
                    Kind::Outline
                },
            );
            if yes
                && self.archive.prompt_loading()
                && let Some(button) = self.buttons.last_mut()
            {
                button.semantic = Some((format!("confirm/{yes}"), label.into()));
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Text(Option<&'static str>),
    Tab(bool),
    Read,
    Outline,
    Primary,
}
