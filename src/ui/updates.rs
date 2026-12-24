//! Manual version checks from the System settings footer.
mod draw;
use super::{Ui, View, contains};
use crate::render::hd_art::{self, patch};
use crate::updates::{self, Catalogue, Kind, Release};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Instant,
};
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Check,
    Details(Kind),
    Back,
    Download,
    PatchRelease,
    ImportPatch,
    CancelPatch,
    Close,
}
impl Control {
    pub(super) fn id(self) -> String { format!("updates/{self:?}") }
}

#[derive(Debug, Clone, Copy)]
enum Pane {
    Menu,
    Detail(Kind),
}

struct PatchJob {
    online: bool,
    progress: std::sync::Arc<patch::Progress>,
    result: Receiver<anyhow::Result<usize>>,
}

#[derive(Default)]
pub(super) struct State {
    patch_job: Option<PatchJob>,
    patch_message: Option<String>,
    failed_download: Option<u32>,
    catalogue: Catalogue,
    request: Option<Receiver<anyhow::Result<Catalogue>>>,
    browser: Option<Receiver<bool>>,
    failed: bool,
    pane: Option<Pane>,
    focus: Option<Control>,
    opened: Option<Instant>,
    offset: f32,
    max_offset: f32,
    note_bounds: Vec<(f32, f32)>,
    track: super::Rect,
    dragging: bool,
}

impl State {
    pub(super) fn installing_art(&self) -> bool {
        self.patch_job.is_some()
    }

    fn failed_patch<'a>(&self, summary: &'a Release) -> Option<&'a Release> {
        let n = self.failed_download?;
        summary
            .pending
            .iter()
            .chain(std::iter::once(summary))
            .find(|p| p.revision() == Some(n))
    }

    fn patch_fallback(&self) -> bool {
        if self.patch_job.is_some() {
            return false;
        }
        match self.catalogue.get(&Kind::Patch) {
            Some(r) => newer(Kind::Patch, r) && self.failed_patch(r).is_some(),
            None => self.failed && self.request.is_none(),
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn scrollable(&self) -> bool {
        matches!(self.pane, Some(Pane::Detail(_))) && self.max_offset > 0. && !self.dragging
    }
    pub(super) fn open(&self) -> bool {
        self.pane.is_some()
    }
    pub(super) fn leave_view(&mut self) {
        self.pane = None;
        self.dragging = false;
        self.focus = None;
    }
    pub(super) fn scroll(&mut self, delta: f32) {
        if matches!(self.pane, Some(Pane::Detail(_))) {
            self.offset = (self.offset + delta).clamp(0., self.max_offset);
        }
    }
    pub(super) fn end_drag(&mut self) -> bool {
        std::mem::take(&mut self.dragging)
    }
}

enum Installed {
    Missing,
    Undated,
    Dated(u32),
}

fn installed(kind: Kind) -> Installed {
    let scale = match kind {
        Kind::Double => 2,
        Kind::Quad => 4,
        Kind::Game | Kind::Patch => unreachable!(),
    };
    match hd_art::installed_version(scale) {
        None => Installed::Missing,
        Some(version) => {
            updates::date_number(&version).map_or(Installed::Undated, Installed::Dated)
        }
    }
}

fn newer(kind: Kind, release: &Release) -> bool {
    match kind {
        Kind::Game => release.newer_game(updates::VERSION),
        Kind::Patch => {
            !release.pending.is_empty() || release.revision().is_some_and(|n| n > patch::revision())
        }
        _ => {
            matches!(installed(kind),Installed::Dated(day) if release.pack_date().is_some_and(|latest|latest>day))
        }
    }
}

#[cfg(target_os = "android")]
fn open_in_browser(url: &str) -> bool {
    crate::android_bridge::with_env(|env, activity| {
        let url = env.new_string(url)?;
        Ok(env
            .call_method(
                activity,
                "openRelease",
                "(Ljava/lang/String;)Z",
                &[jni::objects::JValue::Object(&url)],
            )?
            .z()?)
    })
    .unwrap_or(false)
}

#[cfg(not(target_os = "android"))]
fn open_in_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

impl Ui {
    pub(super) fn accessibility_updates_scope(&self) -> Option<String> {
        self.updates.pane.map(|pane| format!("/updates/{pane:?}"))
    }
    pub(super) fn accessibility_updates_control(&self) -> Option<Control> {
        self.updates.open().then_some(self.updates.focus).flatten()
    }
    pub(super) fn accessibility_updates_focus(&mut self, control: Control) {
        self.menu.keyboard = true;
        self.updates.focus = Some(control);
    }
    pub(super) fn accessibility_update_note_key(&mut self, id: &str, key: &Key) -> Option<String> {
        let index: usize = id.strip_prefix("screen/text/update_note_")?.parse().ok()?;
        let next = match key {
            Key::Named(NamedKey::ArrowUp) => index.checked_sub(1)?,
            Key::Named(NamedKey::ArrowDown) => index.checked_add(1)?,
            _ => return None,
        };
        let (top, _) = *self.updates.note_bounds.get(next)?;
        self.updates.offset = (top - self.updates.track[1]).clamp(0., self.updates.max_offset);
        Some(format!("screen/text/update_note_{next}"))
    }
    fn start_patch(&mut self, online: bool) {
        if self.updates.patch_job.is_some() {
            return;
        }
        let source = if online {
            let Some(release) = self
                .updates
                .catalogue
                .get(&Kind::Patch)
                .filter(|r| newer(Kind::Patch, r))
            else {
                return;
            };
            patch::Source::Online(release.pending.clone())
        } else {
            #[cfg(target_os = "android")]
            {
                patch::Source::Picker
            }
            #[cfg(not(target_os = "android"))]
            {
                return;
            }
        };
        let progress = std::sync::Arc::<patch::Progress>::default();
        let worker = progress.clone();
        let (tx, result) = mpsc::channel();
        if std::thread::Builder::new()
            .name("art-patch".into())
            .spawn(move || {
                let _ = tx.send(patch::install(source, &worker));
            })
            .is_err()
        {
            self.updates.patch_message = Some("无法开始更新，请稍后重试。".into());
            return;
        }
        self.updates.offset = 0.;
        self.updates.patch_message = None;
        if online {
            self.updates.failed_download = None;
        }
        self.updates.patch_job = Some(PatchJob {
            online,
            progress,
            result,
        });
        self.updates.focus = Some(Control::Close);
    }

    fn poll_patch(&mut self) {
        let Some(job) = &self.updates.patch_job else {
            return;
        };
        let message = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => "更新中断，请重试。".to_owned(),
            Ok(Err(e)) => {
                eprintln!("美术更新失败：{e:#}");
                if let Some(err) = e.downcast_ref::<patch::DownloadFailed>() {
                    self.updates.failed_download = Some(err.0);
                }
                let text = e.to_string();
                if text.chars().any(char::is_control) || text.len() > 180 {
                    "美术包无法使用，请重新下载。".to_owned()
                } else {
                    text
                }
            }
            Ok(Ok(count)) => {
                if job.online {
                    self.updates.catalogue.remove(&Kind::Patch);
                } else {
                    patch::refresh(&mut self.updates.catalogue);
                }
                format!("美术更新已生效，共 {count} 张图片。")
            }
        };
        self.updates.patch_job = None;
        if matches!(self.updates.pane, Some(Pane::Detail(Kind::Patch))) {
            self.updates.patch_message = Some(message);
            self.updates.offset = 0.;
            self.updates.focus = Some(Control::Close);
            self.buttons.clear();
        } else {
            self.notify(&message);
        }
    }

    fn request_updates(&mut self) {
        if self.updates.request.is_some() {
            return;
        }
        self.updates.catalogue.clear();
        self.updates.failed = false;
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("version-check".into())
            .spawn(move || {
                let _ = tx.send(updates::check().map(patch::filter_updates));
            })
            .is_ok()
        {
            self.updates.request = Some(rx);
        } else {
            self.updates.failed = true;
        }
    }

    pub(super) fn poll_updates(&mut self) {
        self.poll_patch();
        if let Some(rx) = &self.updates.request {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(data)) => {
                    self.updates.catalogue = data;
                    self.updates.failed = false;
                    self.updates.request = None;
                }
                Ok(Err(error)) => {
                    eprintln!("检查更新失败：{error:#}");
                    self.updates.failed = true;
                    self.updates.request = None;
                }
                Err(TryRecvError::Disconnected) => {
                    eprintln!("检查更新线程意外退出");
                    self.updates.failed = true;
                    self.updates.request = None;
                }
            }
            if self.updates.request.is_none() && matches!(self.updates.pane, Some(Pane::Menu)) {
                self.updates.focus = if self.updates.failed {
                    Some(Control::Check)
                } else {
                    self.updates
                        .catalogue
                        .keys()
                        .next()
                        .copied()
                        .map(Control::Details)
                };
                if let Some(control) = self.updates.focus {
                    self.accessibility_request_focus(control.id());
                }
            }
        }
        if let Some(rx) = &self.updates.browser {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.updates.browser = None;
                    if !matches!(result, Ok(true)) {
                        self.notify("无法打开浏览器，请在 GitHub 发布页查看下载。");
                    }
                }
            }
        }
    }

    fn can_download(&self, kind: Kind) -> bool {
        self.updates.catalogue.get(&kind).is_some_and(|item| {
            newer(kind, item)
                || (matches!(kind, Kind::Double | Kind::Quad)
                    && matches!(installed(kind), Installed::Missing | Installed::Undated))
        })
    }

    fn open_release(&mut self, kind: Kind) {
        if self.updates.browser.is_some() {
            return;
        }
        let url = match self.updates.catalogue.get(&kind) {
            Some(release) if kind == Kind::Patch => {
                self.updates.failed_patch(release).unwrap_or(release).link()
            }
            Some(release) => release.link(),
            None if kind == Kind::Patch => format!("https://github.com/{}/releases", updates::REPO),
            None => return,
        };
        let (tx, rx) = mpsc::channel();
        self.updates.browser = Some(rx);
        let _ = std::thread::Builder::new()
            .name("open-release".into())
            .spawn(move || {
                let ok = open_in_browser(&url);
                let _ = tx.send(ok);
            });
    }

    fn close_update(&mut self) {
        self.updates.leave_view();
        if self.view == View::Settings && self.menu.keyboard {
            self.panel.focus = Some(draw::ENTRY)
        }
        self.buttons.clear();
    }

    pub(super) fn update_control(&mut self, control: Control) {
        use Control::*;
        match (self.updates.pane, control) {
            (None | Some(Pane::Menu), Check)
                if self.view == View::Settings
                    && self.settings_tab == 4
                    && self.panel.reset.is_none()
                    && self.inputs.edit.is_none()
                    && self.panel.dragging.is_none() =>
            {
                self.updates.pane = Some(Pane::Menu);
                self.panel.focus = None;
                self.updates.focus = None;
                self.updates.opened = Some(Instant::now());
                self.request_updates();
            }
            (Some(Pane::Menu), Details(kind))
                if kind == Kind::Patch || self.updates.catalogue.contains_key(&kind) =>
            {
                self.updates.pane = Some(Pane::Detail(kind));
                self.updates.offset = 0.;
                self.updates.max_offset = 0.;
                self.updates.opened = Some(Instant::now());
                self.updates.patch_message = None;
                self.updates.focus = Some(Close);
            }
            (Some(Pane::Detail(Kind::Patch)), ImportPatch) => {
                self.begin_native_dialog();
                self.start_patch(false);
                self.end_native_dialog();
            },
            (Some(Pane::Detail(Kind::Patch)), Download) => self.start_patch(true),
            (Some(Pane::Detail(Kind::Patch)), PatchRelease) if self.updates.patch_fallback() => {
                self.open_release(Kind::Patch);
            }
            (Some(Pane::Detail(Kind::Patch)), CancelPatch) => {
                if let Some(job) = &self.updates.patch_job {
                    job.progress
                        .cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            (Some(Pane::Detail(kind)), Back) => {
                self.updates.pane = Some(Pane::Menu);
                self.updates.focus = Some(Details(kind));
                self.updates.dragging = false;
            }
            (Some(Pane::Detail(kind)), Download) if self.can_download(kind) => {
                self.open_release(kind)
            }
            (Some(_), Close) => self.close_update(),
            _ => return,
        }
        self.buttons.clear();
    }

    // Keep focus inside the floating menu/dialog even on the first frame,
    // before button rectangles have been repainted.
    pub(super) fn update_key(&mut self, key: &Key) -> bool {
        use Control::*;
        use NamedKey::{
            ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Escape, PageDown, PageUp, Space, Tab,
        };
        let Some(pane) = self.updates.pane else {
            return false;
        };
        self.menu.keyboard = true;
        let mut actions = Vec::new();
        match pane {
            Pane::Menu => {
                actions.extend(
                    Kind::ALL
                        .into_iter()
                        .filter(|k| *k == Kind::Patch || self.updates.catalogue.contains_key(k))
                        .map(Details),
                );
                if self.updates.failed {
                    actions.push(Check)
                }
            }
            Pane::Detail(Kind::Patch) => {
                if self.updates.patch_job.is_some() {
                    actions.extend([CancelPatch, Close]);
                } else if self.updates.patch_fallback() {
                    if self.updates.catalogue.contains_key(&Kind::Patch) {
                        actions.push(Download);
                    }
                    actions.extend([ImportPatch, PatchRelease, Close]);
                } else if self
                    .updates
                    .catalogue
                    .get(&Kind::Patch)
                    .is_some_and(|r| newer(Kind::Patch, r))
                {
                    actions.extend([ImportPatch, Download, Close]);
                } else {
                    actions.extend([ImportPatch, Close]);
                }
            }
            Pane::Detail(kind) => {
                if self.can_download(kind) {
                    actions.extend([Back, Download]);
                }
                actions.push(Close);
            }
        }
        let i = actions
            .iter()
            .position(|a| Some(*a) == self.updates.focus)
            .unwrap_or(0);
        match key {
            Key::Named(Escape) => self.close_update(),
            Key::Named(Enter | Space) => self.update_control(actions[i]),
            Key::Named(PageDown) => self.updates.scroll(135.),
            Key::Named(PageUp) => self.updates.scroll(-135.),
            Key::Named(ArrowUp | ArrowDown) if matches!(pane, Pane::Detail(_)) => {
                self.updates.scroll(if matches!(key, Key::Named(ArrowUp)) {
                    -48.
                } else {
                    48.
                })
            }
            Key::Named(Tab | ArrowLeft | ArrowRight | ArrowUp | ArrowDown) => {
                let back = matches!(key, Key::Named(ArrowLeft | ArrowUp))
                    || (matches!(key, Key::Named(Tab)) && self.panel.shift);
                let next = if back { i + actions.len() - 1 } else { i + 1 };
                self.updates.focus = Some(actions[next % actions.len()]);
            }
            _ => {}
        }
        true
    }

    fn update_pointer(&self, point: (f32, f32)) -> (f32, f32) {
        if self.view == View::Settings {
            self.menu.local_point(false, point)
        } else {
            point
        }
    }
    pub(super) fn press_update_scroll(&mut self) -> bool {
        if matches!(self.updates.pane, Some(Pane::Detail(_)))
            && self.updates.max_offset > 0.
            && contains(self.updates.track, self.update_pointer(self.cursor))
        {
            self.updates.dragging = true;
            self.move_update_scroll(self.cursor);
            true
        } else {
            false
        }
    }
    pub(super) fn move_update_scroll(&mut self, p: (f32, f32)) {
        if self.updates.dragging && p != (-1., -1.) {
            let t = ((self.update_pointer(p).1 - self.updates.track[1]) / self.updates.track[3])
                .clamp(0., 1.);
            let max = self.updates.max_offset;
            self.updates.offset =
                (t * (max + self.updates.track[3]) - self.updates.track[3] / 2.).clamp(0., max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Action, tests::temporary_ui};

    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_update_dialog_owns_focus_and_reaches_every_scrolled_note() {
        let (mut ui, path) = temporary_ui("a11y-update-notes");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.perform(Action::SettingsTab(4));
        ui.updates.catalogue = example();
        ui.updates.pane = Some(Pane::Detail(Kind::Game));
        let frame = ui.frame();
        assert!(frame.accessible_modal_start.is_some());
        assert!(ui.accessibility.targets().iter().all(|target| matches!(target.action,
            Action::Update(_) | Action::Ignore)));
        for button in ui.buttons.iter().filter(|button| button.focusable) {
            assert!(button.semantic.as_ref().is_some_and(|(_, caption)| !caption.is_empty()));
        }
        ui.accessibility_focus("screen/text/update_note_0");
        for index in 1..8 {
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
            assert_eq!(ui.accessibility.navigation_focus(), Some(format!("screen/text/update_note_{index}").as_str()));
        }
        assert!(ui.updates.offset > 0.);
        for index in (0..7).rev() {
            ui.key_pressed(&Key::Named(NamedKey::ArrowUp));
            assert_eq!(ui.accessibility.navigation_focus(), Some(format!("screen/text/update_note_{index}").as_str()));
        }
        ui.perform(Action::Update(Control::Close));
        ui.frame();
        assert!(ui.accessibility.targets().iter().any(|target| matches!(target.action, Action::SettingsTab(_))));
        std::fs::remove_dir_all(path).unwrap();
    }

    fn example() -> Catalogue {
        Catalogue::from([(
            Kind::Game,
            Release {
                tag: "v99.5.0".into(),
                published_at: "2026.12.18".into(),
                notes: vec!["示例内容".repeat(12); 8],
                parts: 0,
                sha256: String::new(),
                paths: vec![],
                pending: vec![],
                delta: false,
                bytes: 0,
            },
        )])
    }

    #[test]
    fn updates_patch_offline_import_and_online_action() {
        let (mut ui, path) = temporary_ui("updates-art");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.perform(Action::SettingsTab(4));
        ui.updates.failed = true;
        ui.updates.pane = Some(Pane::Menu);
        let has = |ui: &Ui, control| {
            ui.buttons
                .iter()
                .any(|b| matches!(b.action,Action::Update(c) if c == control))
        };
        ui.frame();
        assert!(has(&ui, Control::Details(Kind::Patch)));
        ui.perform(Action::Update(Control::Details(Kind::Patch)));
        ui.frame();
        assert!(has(&ui, Control::ImportPatch));
        assert!(!has(&ui, Control::Download));
        assert!(has(&ui, Control::PatchRelease));
        ui.updates.failed = false;
        let mut item = example().remove(&Kind::Game).unwrap();
        item.tag = format!("patch-v{}-4294967295", updates::VERSION);
        ui.updates.catalogue.insert(Kind::Patch, item);
        ui.frame();
        assert!(has(&ui, Control::ImportPatch));
        assert!(has(&ui, Control::Download));
        assert!(!has(&ui, Control::PatchRelease));
        let (tx, result) = mpsc::channel();
        ui.updates.patch_job = Some(PatchJob {
            online: true,
            progress: Default::default(),
            result,
        });
        tx.send(Err(
            anyhow::anyhow!("offline").context(patch::DownloadFailed(u32::MAX))
        ))
        .unwrap();
        ui.poll_updates();
        ui.frame();
        assert!(has(&ui, Control::PatchRelease));
        assert!(has(&ui, Control::Download));
        assert!(has(&ui, Control::ImportPatch));
        assert!(ui.updates.browser.is_none());
        ui.perform(Action::Update(Control::Close));
        ui.updates.pane = Some(Pane::Menu);
        ui.perform(Action::Update(Control::Details(Kind::Patch)));
        ui.frame();
        assert!(has(&ui, Control::PatchRelease));
        ui.updates.catalogue.get_mut(&Kind::Patch).unwrap().tag =
            format!("patch-v{}-3", updates::VERSION);
        ui.frame();
        assert!(!has(&ui, Control::PatchRelease));
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn android_back_dismisses_release_before_quit_confirmation() {
        let (mut ui, path) = temporary_ui("updates-android-back");
        ui.title.finish();
        ui.settings.no_window_animation = true;
        ui.updates.catalogue = example();
        ui.perform(Action::Update(Control::Details(Kind::Game)));
        assert!(ui.updates.open());
        ui.android_back();
        assert!(!ui.updates.open());
        assert_eq!(ui.view, View::Title);
        ui.android_back();
        assert_eq!(ui.view, View::QuitConfirm);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn updates_legacy_auto_setting_never_starts_a_check() {
        let (mut ui, path) = temporary_ui("updates-title");
        ui.settings = serde_json::from_value(serde_json::json!({
            "updates": {"auto": true, "dismissals": {}},
            "no_window_animation": true
        }))
        .unwrap();
        assert!(ui.settings.no_window_animation);
        assert!(
            serde_json::to_value(&ui.settings)
                .unwrap()
                .get("updates")
                .is_none()
        );
        ui.title.finish();
        ui.poll_updates();
        assert!(ui.updates.request.is_none() && !ui.updates.failed);
        ui.updates.catalogue = example();
        assert!(!ui.frame().text.iter().any(|t| t.id == "update_hint"));
        ui.perform(Action::Update(Control::Check));
        assert!(!ui.updates.open());
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.perform(Action::SettingsTab(0));
        assert!(!ui.frame().text.iter().any(|t| t.id == "check_updates"));
        ui.perform(Action::SettingsTab(4));
        ui.poll_updates();
        assert!(ui.frame().text.iter().any(|t| t.id == "check_updates"));
        assert!(ui.updates.request.is_none() && !ui.updates.failed);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn updates_manual_retry_and_current_version_read_only() {
        let (mut ui, path) = temporary_ui("updates-system");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.perform(Action::SettingsTab(4));
        // Supply the worker results locally so this test never needs a network.
        let (tx, rx) = mpsc::channel();
        ui.updates.request = Some(rx);
        ui.perform(Action::Update(Control::Check));
        tx.send(Err(anyhow::anyhow!("offline"))).unwrap();
        ui.poll_updates();
        assert!(ui.frame().text.iter().any(|t| t.id == "update_retry"));
        assert_eq!(ui.updates.focus, Some(Control::Check));
        ui.poll_updates();
        assert!(ui.updates.request.is_none());
        ui.perform(Action::SettingsTab(2));
        assert_eq!(ui.settings_tab, 4);
        let (tx, rx) = mpsc::channel();
        ui.updates.request = Some(rx);
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        let mut data = example();
        data.get_mut(&Kind::Game).unwrap().tag = format!("v{}", updates::VERSION);
        tx.send(Ok(data)).unwrap();
        ui.poll_updates();
        assert!(!ui.updates.failed);
        assert_eq!(ui.updates.focus, Some(Control::Details(Kind::Game)));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.frame().text.iter().any(|t| t.id == "update_subject"));
        assert!(ui.buttons.iter().all(|b| match b.action {
            Action::Update(control) => control == Control::Close,
            _ => true,
        }));
        ui.wheel(-1.);
        assert!(ui.updates.offset > 0.);
        ui.key_pressed(&Key::Named(NamedKey::PageUp));
        assert_eq!(ui.updates.offset, 0.);
        ui.gamepad(clannad_remake::gamepad::Event::Scroll(0., -1.));
        assert!(ui.updates.offset > 0.);
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(!ui.updates.open());
        assert!(ui.updates.browser.is_none());
        ui.updates.catalogue = example();
        ui.updates.pane = Some(Pane::Menu);
        ui.perform(Action::Update(Control::Details(Kind::Game)));
        ui.frame();
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Update(Control::Download)))
        );
        ui.perform(Action::Update(Control::Back));
        assert!(matches!(ui.updates.pane, Some(Pane::Menu)));
        assert_eq!(ui.updates.focus, Some(Control::Details(Kind::Game)));
        let _ = std::fs::remove_dir_all(path);
    }
}
