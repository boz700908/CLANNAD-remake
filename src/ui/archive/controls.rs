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
    accept: bool,
}

impl Ui {
    pub(in crate::ui) fn archive_mode(&mut self, auto: bool) {
        if self.view != View::Load || self.archive.branches.is_some() == auto {
            return;
        }
        if auto {
            let paths = match self.branch_paths() {
                Ok(paths) => paths,
                Err(error) => {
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
        let preview = match self.read_archive_file(&path, slot) {
            Slot::Saved(card) => Some(card),
            _ if saving => None,
            _ => {
                self.notify("存档不可用");
                return;
            }
        };
        self.archive.cancel_double_click();
        self.archive.drag = None;
        self.archive.prompt = Some(Prompt {
            slot,
            path,
            preview,
            accept: false,
        });
        self.buttons.clear();
    }

    pub(in crate::ui) fn read_selected(&mut self) {
        if self.view == View::Load
            && let Some(slot) = self.archive.selection
        {
            self.request_archive(slot);
        }
    }

    pub(in crate::ui) fn archive_decide(&mut self, accept: bool) {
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
            Kind::Plain,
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
                [764., 606., 116., 41.],
                Some(Action::Continue),
                Kind::Outline,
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
        let shortcut = match (saving, self.mapped_action(key)) {
            (true, Some(Action::Save(0))) | (false, Some(Action::Load(0))) => {
                format!("{label}   {key}")
            }
            _ => label.to_owned(),
        };
        self.archive_button(
            f,
            id,
            &shortcut,
            [x, 606., 158., 41.],
            action,
            Kind::Outline,
        );
        if !saving {
            let read = self.archive.selection.map(|_| Action::ArchiveRead);
            self.archive_button(
                f,
                "archive_read",
                "读取存档",
                [1064., 606., 116., 41.],
                read,
                Kind::Primary,
            );
        }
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
        let hot = action.is_some() && contains(rect, self.menu.local_point(false, self.cursor));
        let dark = self.menu.palette.dark;
        let accent = if dark { [166, 212, 235] } else { [45, 97, 125] };
        let color = settings_design::color;
        let mut ink = [accent[0], accent[1], accent[2], 255];
        match kind {
            Kind::Tab(active) => {
                if hot || active {
                    f.rect(rect, color(accent, if active { 0.15 } else { 0.08 }));
                }
                if active {
                    f.rect([x, y + h - 3., w, 3.], color(accent, 1.));
                }
            }
            Kind::Plain => {
                if hot {
                    f.rect(rect, color(accent, 0.10));
                }
            }
            Kind::Outline | Kind::Primary => {
                if action.is_none() {
                    f.rect(rect, color(accent, 0.11));
                    ink[3] = 160;
                } else if matches!(kind, Kind::Primary) {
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
            [x, y + 5., w, h - 10.],
            16.,
            ink,
            TextStyle {
                centered: true,
                weight: if matches!(kind, Kind::Tab(true)) {
                    Weight::BOLD
                } else {
                    Weight::MEDIUM
                },
                ..Default::default()
            },
        );
        if let Some(action) = action {
            self.buttons.push(Button::named(id, label, rect, action));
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
                "此存档无法读取，覆盖后将无法恢复。",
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
                Some(Action::ArchiveDecide(yes)),
                if yes == accept {
                    Kind::Primary
                } else {
                    Kind::Outline
                },
            );
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Plain,
    Tab(bool),
    Outline,
    Primary,
}
