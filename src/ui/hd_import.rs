//! macOS HD artwork setup. A selection adds to the library, never replaces it.
use super::{
    Action, Button, Frame, TextStyle, Ui, View,
    settings_design::{ACCENT, MUTED, color, rounded_all_corners},
};
use crate::render::hd_art::{self, Coverage, Progress};
use glyphon::Weight;
use std::{
    collections::{BTreeSet, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

#[derive(Clone, Debug)]
pub enum Control {
    Open,
    Pick,
    Cancel,
    Page(i32),
}

#[derive(Default)]
pub(super) struct State {
    pub help: bool,
    pub direct: Option<Receiver<super::hd_direct::Outcome>>,
    pub picker_open: Arc<AtomicBool>,
    pub prompt: Option<Prompt>,
    job: Option<Job>,
    progress: Progress,
}

pub(super) struct Prompt {
    pub status: Status,
    pub title: &'static str,
    pub detail: String,
    pub sections: Vec<String>,
    pub page: usize,
}

struct Job {
    cancel: Arc<AtomicBool>,
    progress: Receiver<Progress>,
    result: Receiver<anyhow::Result<String>>,
}

impl Prompt {
    pub const PAGE_SIZE: usize = 6;

    pub fn page_count(&self) -> usize {
        self.sections.len().div_ceil(Self::PAGE_SIZE).max(1)
    }

    pub fn visible_sections(&self) -> &[String] {
        let first = self.page * Self::PAGE_SIZE;
        &self.sections[first..(first + Self::PAGE_SIZE).min(self.sections.len())]
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl State {
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.direct.is_some() || hd_art::restoring()
    }
    pub fn direct_panel_visible(&self) -> bool {
        self.job.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Empty,
    Partial,
    Double,
    Mixed(usize),
    Ready,
}

impl Status {
    fn from_coverage(c: Coverage) -> Self {
        if c.installed() == 0 {
            Self::Empty
        } else if c.missing() > 0 {
            Self::Partial
        } else if c.quad == 0 {
            Self::Double
        } else if c.double > 0 {
            Self::Mixed(100 * c.quad / c.total)
        } else {
            Self::Ready
        }
    }

    fn label(self) -> String {
        match self {
            Self::Empty => "导入高清素材".into(),
            Self::Partial => "补充素材".into(),
            Self::Double => "2× 可升级".into(),
            Self::Mixed(percent) => format!("混合 · 4× 占 {percent}%"),
            Self::Ready => "4× 已就绪".into(),
        }
    }

    pub(super) fn select(self) -> &'static str {
        match self {
            Self::Empty => "选择资源包",
            Self::Partial => "补充素材",
            Self::Double | Self::Mixed(_) => "升级至 4×",
            Self::Ready => "重新导入",
        }
    }
}

// Collapse contiguous dates only. Avoid reporting unplayed dates in a gap.
fn ranges(values: BTreeSet<u32>, label: impl Fn(u32) -> String) -> Vec<String> {
    let mut items = values.into_iter().peekable();
    let mut rows = vec![];
    while let Some(first) = items.next() {
        let mut last = first;
        while items.peek() == Some(&(last + 1)) {
            last = items.next().unwrap();
        }
        let mut row = label(first);
        if first != last {
            row.push('～');
            row.push_str(&label(last));
        }
        rows.push(row);
    }
    rows
}

impl Ui {
    // Use the story's actual references, not ZIP filenames or part numbers.
    // A shared background may appear on several dates or routes.
    fn missing_sections(&self, pack: &hd_art::Pack) -> Vec<String> {
        let mut resources = HashSet::new();
        let mut extra = BTreeSet::new();
        let mut days = BTreeSet::new();
        let mut after = BTreeSet::new();
        let mut routes = BTreeSet::new();
        for path in pack.missing_paths() {
            let path = path.trim_start_matches("assets/art/");
            let Some((folder, file)) = path.split_once('/') else {
                extra.insert("开场与标题画面");
                continue;
            };
            match folder {
                "opening-v3" | "opening-v4" | "title-v1" => {
                    extra.insert("开场与标题画面");
                }
                "calendar-v1" => {
                    extra.insert("日期标题页");
                }
                "scene-lighting" => {
                    extra.insert("场景光照差分");
                }
                _ => {
                    resources.insert(file.trim_end_matches(".png"));
                    if let Some(n) = folder.strip_prefix("after").and_then(|s| s.parse().ok()) {
                        after.insert(n);
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        for node in &self.engine.story.nodes {
            if !resources.contains(node.background.as_str())
                && !node
                    .portraits
                    .iter()
                    .any(|p| resources.contains(p.as_str()))
            {
                continue;
            }
            let Some(entry) = self.archive.scene_entry(node) else {
                continue;
            };
            if !seen.insert(entry) {
                continue;
            }
            let Some((date, route)) = super::timeline::chapter_and_route(entry) else {
                continue;
            };
            if let Some(number) = date.strip_prefix("after-").and_then(|v| v.parse().ok()) {
                after.insert(number);
            } else if date == "prologue" {
                extra.insert("雪原序章");
            } else if let Ok(day) = date.replace('-', "").parse::<u32>() {
                days.insert(day);
                if route != "共通线" {
                    routes.insert(route);
                }
            }
        }
        let mut rows: Vec<_> = extra.into_iter().map(String::from).collect();
        for span in ranges(days, |d| format!("{}月{}日", d / 100, d % 100)) {
            rows.push(format!("学园篇 · {span}"));
        }
        for route in routes {
            rows.push(format!("学园篇 · {route}"));
        }
        for span in ranges(after, |n| format!("第 {n} 章")) {
            rows.push(format!("After Story · {span}"));
        }
        if rows.is_empty() {
            rows.push("其他场景及共用素材".into());
        }
        rows
    }

    pub(super) fn open_hd_import(&mut self) {
        if self.view != View::Settings
            || self.settings_tab != 0
            || self.settings.original_art
            || self.artwork.busy()
            || self.hd_import.busy()
            || self.panel.reset.is_some()
        {
            return;
        }
        let pack = hd_art::installed();
        let c = pack.coverage();
        let mut sections = Vec::new();
        let status = Status::from_coverage(c);
        let (title, detail) = match status {
            Status::Empty => (
                "导入高清素材",
                "请选择一个或多个高清素材 ZIP，可混选 2× 和 4×。\n导入完成后会自动开启高清素材。"
                    .into(),
            ),
            Status::Partial => {
                sections = self.missing_sections(&pack);
                (
                    "补充高清素材",
                    format!("缺少 {} 张高清图，涉及以下章节或场景", c.missing()),
                )
            }
            Status::Mixed(_) | Status::Double => (
                "升级高清素材",
                format!(
                    "还有 {} 张图片可从 2× 升级至 4×。\n请选择一个或多个 4× ZIP，其他图片仍可使用 2×。",
                    c.double
                ),
            ),
            Status::Ready => (
                "管理高清素材",
                "已安装完整的 4× 高清素材。\n如需更新或修复，可以重新导入高清素材包。".into(),
            ),
        };
        self.confirmation.begin_overlay();
        self.panel.focus = None;
        self.buttons.clear();
        self.hd_import.prompt = Some(Prompt {
            status,
            title,
            detail,
            sections,
            page: 0,
        });
    }

    pub(super) fn hd_control(&mut self, control: Control) {
        match control {
            Control::Open => self.open_hd_import(),
            Control::Page(delta) => {
                if let Some(prompt) = &mut self.hd_import.prompt {
                    let next = (prompt.page as i32 + delta).clamp(0, prompt.page_count() as i32 - 1)
                        as usize;
                    if next != prompt.page {
                        prompt.page = next;
                        self.panel.focus = None;
                    }
                }
            }
            Control::Cancel => {
                if self.hd_import.prompt.take().is_some() {
                    self.panel.focus = None;
                    self.buttons.clear();
                } else if let Some(job) = &self.hd_import.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Control::Pick => {
                if self.hd_import.prompt.take().is_none() {
                    return;
                }
                self.panel.focus = None;
                self.buttons.clear();
                self.begin_native_dialog();
                #[cfg(test)]
                let selected: Option<Vec<std::path::PathBuf>> = None;
                #[cfg(not(test))]
                let selected = rfd::FileDialog::new()
                    .set_title("选择一个或多个高清素材 ZIP")
                    .add_filter("高清素材包", &["zip"])
                    .pick_files();
                let Some(paths) = selected else {
                    self.end_native_dialog();
                    return;
                };
                let cancel = Arc::new(AtomicBool::new(false));
                let stop = cancel.clone();
                let (tx, progress) = mpsc::channel();
                let (done, result) = mpsc::channel();
                self.hd_import.progress = Progress {
                    parts: paths.len(),
                    ..Default::default()
                };
                let task = std::thread::Builder::new()
                    .name("hd-import".into())
                    .spawn(move || {
                        let outcome = hd_art::import_zips(&paths, &stop, &tx).map(|report| {
                            if report.outdated > 0 {
                                format!(
                                    "已导入 {} 张，跳过 {} 项过期素材",
                                    report.added, report.outdated
                                )
                            } else if report.added == 0 {
                                "已有同等或更高画质，无需重复导入".into()
                            } else {
                                format!("已导入 {} 张高清图", report.added)
                            }
                        });
                        let _ = done.send(outcome);
                    });
                match task {
                    Ok(_) => {
                        self.hd_import.job = Some(Job {
                            cancel,
                            progress,
                            result,
                        })
                    }
                    Err(e) => self.notify(format!("无法启动导入：{e}")),
                }
                self.end_native_dialog();
            }
        }
    }

    pub(super) fn poll_hd_import(&mut self) {
        let Some(job) = &self.hd_import.job else {
            return;
        };
        if let Some(p) = job.progress.try_iter().last() {
            self.hd_import.progress = p;
        }
        let result = match job.result.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("导入任务中断")),
        };
        self.hd_import.job = None;
        match result {
            Ok(message) => self.finish_hd_selection(true, &message),
            Err(error) => self.notify(format!("{error:#}")),
        }
    }

    pub(super) fn draw_hd_controls(&mut self, f: &mut Frame, y: f32) {
        if let Some(job) = &self.hd_import.job {
            let cancelling = job.cancel.load(Ordering::Relaxed);
            self.draw_hd_progress(f, y, self.hd_import.progress, cancelling);
            return;
        }
        if self.hd_import.busy() {
            f.text(
                "hd_status",
                "正在检查高清素材…",
                [378., y + 9., 275., 28.],
                17.,
                MUTED,
            );
            return;
        }
        let status = Status::from_coverage(hd_art::installed().coverage());
        self.draw_hd_entry(f, y, status);
    }

    fn draw_hd_entry(&mut self, f: &mut Frame, y: f32, status: Status) {
        if status == Status::Empty {
            self.hd_install_button(f, y, Action::Hd(Control::Open));
        } else {
            self.hd_status_button(
                f,
                y,
                &status.label(),
                status == Status::Partial,
                Action::Hd(Control::Open),
            );
        }
    }

    fn draw_hd_progress(&mut self, f: &mut Frame, y: f32, p: Progress, cancelling: bool) {
        let track = [378., y + 17.5, 216., 5.];
        if p.total == 0 {
            let label = if p.part == 0 {
                "正在检查资源包…".into()
            } else {
                format!("正在检查资源包  {} / {}", p.part, p.parts)
            };
            f.text("hd_progress", label, [378., y + 9., 275., 28.], 17., ACCENT);
        } else {
            let done = p.done.min(p.total);
            let ratio = done as f32 / p.total as f32;
            rounded_all_corners(f, track, color([71, 108, 95], 0.22), 2.5, 0.);
            if done > 0 {
                let width = track[2] * ratio;
                rounded_all_corners(
                    f,
                    [track[0], track[1], width, track[3]],
                    color([11, 101, 78], 1.),
                    (width * 0.5).min(2.5),
                    0.,
                );
            }
            f.styled_text(
                "hd_progress",
                format!("{}%", 100 * done / p.total),
                [594., y + 9., 69., 28.],
                17.,
                ACCENT,
                TextStyle {
                    weight: Weight::MEDIUM,
                    centered: true,
                    ..Default::default()
                },
            );
            f.text(
                "hd_space",
                format!(
                    "第 {} / {} 包  ·  可用 {:.1} GB",
                    p.part,
                    p.parts,
                    p.free_bytes as f64 / 1e9
                ),
                [835., 470., 310., 28.],
                15.,
                MUTED,
            );
        }
        f.rect([663., y + 12., 1., 16.], color([51, 101, 76], 0.29));
        let rect = [664., y, 64., 40.];
        let (ink, _, lift) = if cancelling {
            (MUTED, 1., 0.)
        } else {
            self.buttons.push(Button::new(rect, Action::Hd(Control::Cancel)));
            self.settings_hover_style(rect)
        };
        f.text(
            "hd_cancel",
            if cancelling {
                "正在取消…"
            } else {
                "取消"
            },
            [678., y + 9. - lift, 116., 28.],
            16.,
            ink,
        );
        for id in ["hd_progress", "hd_space", "hd_cancel"] {
            if f.text.iter().any(|text| text.id == id && text.color[3] > 0) {
                f.accessible_status.push(id.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::settings::SettingChange;
    use super::*;
    use winit::keyboard::{Key, NamedKey};
    #[test]
    fn cancelled_hd_picker_releases_native_ownership_without_changing_settings() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-native-cancel");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::Hd(Control::Open));
        assert!(ui.hd_import.prompt.is_some());
        let settings = serde_json::to_value(&ui.settings).unwrap();
        let story = ui.director.snapshot();
        ui.perform(Action::Hd(Control::Pick));
        assert!(!ui.native_window_active());
        assert!(!ui.accessibility.is_suspended());
        assert!(ui.hd_import.prompt.is_none() && ui.hd_import.job.is_none());
        assert_eq!(serde_json::to_value(&ui.settings).unwrap(), settings);
        assert_eq!(ui.director.snapshot(), story);
        ui.perform(Action::Open(View::Extras));
        assert_eq!(ui.view, View::Extras);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn hd_actions_follow_coverage_including_mixed_and_incomplete() {
        for (double, quad, label, button) in [
            (0, 0, "导入高清素材", "选择资源包"),
            (4, 1, "补充素材", "补充素材"),
            (10, 0, "2× 可升级", "升级至 4×"),
            (3, 7, "混合 · 4× 占 70%", "升级至 4×"),
            (0, 10, "4× 已就绪", "重新导入"),
        ] {
            let status = Status::from_coverage(Coverage {
                total: 10,
                double,
                quad,
            });
            assert_eq!(status.label(), label);
            assert_eq!(status.select(), button);
        }
        assert_eq!(
            ranges(BTreeSet::from([1, 2, 3, 5, 7, 8]), |n| n.to_string()),
            ["1～3", "5", "7～8"]
        );
    }

    #[test]
    fn hd_prompt_blocks_background_actions_and_escape_closes_only_the_prompt() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-prompt");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.perform(Action::SettingsTab(0));
        ui.settings.original_art = false;
        let before = ui.settings.hd_art;
        if hd_art::available() {
            ui.perform(Action::Hd(Control::Open));
        } else {
            ui.perform(Action::Setting(SettingChange::HdArt));
            assert_eq!(ui.hd_import.prompt.as_ref().unwrap().title, "导入高清素材");
        }
        let frame = ui.frame();
        let prompt = ui.hd_import.prompt.as_ref().unwrap();
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "confirm_detail" && t.value == prompt.detail)
        );
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "hd_import_heading" && t.value == prompt.title)
        );
        assert!(ui.buttons.iter().all(|b| matches!(b.action, Action::Hd(_))));
        if prompt.page_count() > 1 {
            ui.key_pressed(&Key::Named(NamedKey::PageDown));
            assert_eq!(ui.hd_import.prompt.as_ref().unwrap().page, 1);
            ui.wheel(1.);
            assert_eq!(ui.hd_import.prompt.as_ref().unwrap().page, 0);
        }
        ui.perform(Action::SettingsTab(3));
        assert_eq!(ui.settings_tab, 0);
        ui.key_pressed(&Key::Named(NamedKey::Escape));
        assert!(ui.hd_import.prompt.is_none());
        assert_eq!(ui.view, View::Settings);
        assert_eq!(before, ui.settings.hd_art);
        ui.settings.original_art = true;
        ui.perform(Action::Hd(Control::Open));
        assert!(ui.hd_import.prompt.is_none());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn hd_row_only_offers_applicable_actions_and_collapses_for_original_art() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-row");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.menu.tick(1000, false);
        ui.settings.original_art = false;
        for status in [
            Status::Empty,
            Status::Partial,
            Status::Double,
            Status::Mixed(70),
            Status::Ready,
        ] {
            let mut f = Frame::default();
            ui.buttons.clear();
            ui.draw_hd_entry(&mut f, 332., status);
            assert!(f.text.iter().any(|t| t.value == status.label()));
            assert!(!f.text.iter().any(|t| t.value == "重新导入"));
            let open = ui
                .buttons
                .iter()
                .find(|b| matches!(b.action, Action::Hd(Control::Open)))
                .unwrap();
            assert_eq!(open.rect[1], 332.);
            if status == Status::Empty {
                assert_eq!(ui.buttons.len(), 1);
                assert_eq!(open.rect, [375., 332., 216., 40.]);
                assert!(!f.text.iter().any(|t| t.id == "hd_art"));
            } else {
                assert_eq!(ui.buttons.len(), 2);
                let toggle = ui
                    .buttons
                    .iter()
                    .find(|b| matches!(b.action, Action::Setting(SettingChange::HdArt)))
                    .unwrap();
                assert!(toggle.rect[0] + toggle.rect[2] <= open.rect[0]);
            }
        }
        let before = ui.frame();
        let row = |f: &Frame| {
            f.text
                .iter()
                .find(|t| t.id == "transition_speed_label")
                .unwrap()
                .rect[1]
        };
        ui.settings.original_art = true;
        let after = ui.frame();
        assert!(!after.text.iter().any(|t| t.id.starts_with("hd_")));
        assert!(!ui.buttons.iter().any(|b| matches!(
            b.action,
            Action::Hd(_) | Action::Setting(SettingChange::HdArt)
        )));
        assert_eq!(row(&before) - row(&after), 48.);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn hd_management_defaults_to_done_and_keeps_the_picker_secondary() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-manage");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.hd_import.prompt = Some(Prompt {
            status: Status::Ready,
            title: "管理高清素材",
            detail: "已安装完整的 4× 高清素材。".into(),
            sections: vec![],
            page: 0,
        });
        let frame = ui.frame();
        assert!(frame.text.iter().any(|t| t.value == "重新导入"));
        assert!(frame.text.iter().any(|t| t.value == "完成"));
        let button =
            |c: fn(&Action) -> bool| ui.buttons.iter().find(|b| c(&b.action)).unwrap().rect;
        let pick = button(|a| matches!(a, Action::Hd(Control::Pick)));
        let done = button(|a| matches!(a, Action::Hd(Control::Cancel)));
        assert!(pick[0] < done[0]);
        assert_eq!(ui.panel.focus, Some(done));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.hd_import.prompt.is_none() && !ui.hd_import.busy());
        assert_eq!(ui.view, View::Settings);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn importing_replaces_toggle_and_guards_art_style_until_cancel_finishes() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-progress");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.menu.tick(1000, false);
        ui.settings.hd_art = false;
        ui.settings.original_art = false;
        let (report, progress) = mpsc::channel();
        let (finish, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        ui.hd_import.job = Some(Job {
            cancel: cancel.clone(),
            progress,
            result,
        });
        assert!(
            ui.frame()
                .text
                .iter()
                .any(|t| t.id == "hd_progress" && t.value.contains("检查"))
        );
        report
            .send(Progress {
                done: 72,
                total: 100,
                part: 1,
                parts: 2,
                ..Default::default()
            })
            .unwrap();
        ui.poll_hd_import();
        let progress = ui.frame();
        assert!(
            progress
                .text
                .iter()
                .any(|t| t.id == "hd_progress" && t.value == "72%")
        );
        assert!(!ui.buttons.iter().any(|b| matches!(
            b.action,
            Action::Setting(SettingChange::HdArt | SettingChange::OriginalArt(true))
                | Action::Hd(Control::Open)
        )));
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Hd(Control::Cancel)))
        );
        ui.perform(Action::Hd(Control::Cancel));
        assert!(cancel.load(Ordering::Relaxed));
        ui.frame();
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Hd(Control::Cancel)))
        );
        finish.send(Err(anyhow::anyhow!("已取消导入"))).unwrap();
        ui.poll_hd_import();
        assert!(!ui.hd_import.busy());
        assert!(!ui.settings.hd_art);
        let _ = std::fs::remove_dir_all(path);
    }
}
