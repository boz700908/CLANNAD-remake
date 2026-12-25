//! macOS's optional ZIP picker and a modal, original installation guide.
//! No game resources are read, copied, or extracted by this UI layer.
use super::confirm::paper::{Paper, label_at};
use super::settings_design::{color, rounded_all_corners};
use super::{Action, Button, Frame, Rect, Ui, View, contains};
use crate::render::{HD_HELP_TEXTURE, hd_art};
use std::sync::mpsc;

const HELP_RECT: Rect = [80., 45., 1120., 630.];
const CLOSE_RECT: Rect = [1144., 56., 42., 42.];

// Text alternatives transcribed from the bundled infographic, in its visual
// reading order. Rectangles are image pixels, scaled with HELP_RECT below.
const HELP_TEXT: &[(&str, Rect)] = &[
    ("4×高清素材安装指南", [90., 70., 1100., 110.]),
    ("01，下载高清素材。从上游官方发行页下载 ZIP。11 个分包，按需下载。", [29., 214., 797., 287.]),
    ("02，保留原始 ZIP。无需解压，无需合并。", [847., 214., 797., 287.]),
    ("03，选择资源包。在 Config → 显示与画面中点击「选择资源包」，可多选 ZIP。", [29., 521., 797., 274.]),
    ("04，启用高清素材。校验完成后，即可启用高清素材。", [847., 521., 797., 274.]),
    ("支持部分安装，缺少高清图时自动使用标准画质。", [279., 830., 600., 60.]),
    ("请保留已选择的 ZIP 文件，不要移动或删除。", [950., 830., 650., 60.]),
];

pub(super) enum Outcome {
    #[cfg(target_os = "macos")]
    Cancelled,
    Selected(anyhow::Result<()>),
    Removed(anyhow::Result<()>),
}

impl Ui {
    pub(super) fn open_hd_help(&mut self) {
        if self.view != View::Settings || self.settings_tab != 0 || self.panel.reset.is_some() {
            return;
        }
        self.finish_slider();
        self.panel.focus = None;
        self.buttons.clear();
        self.hd_import.help = true;
        self.accessibility_request_focus("hd/help/0".into());
    }

    pub(super) fn close_hd_help(&mut self) {
        self.hd_import.help = false;
        self.buttons.clear();
        self.panel.focus = None;
    }

    pub(super) fn hd_help_click(&mut self) {
        if contains(CLOSE_RECT, self.cursor) || !contains(HELP_RECT, self.cursor) {
            self.close_hd_help();
        }
    }

    pub(super) fn draw_hd_help(&mut self, f: &mut Frame) {
        if !self.hd_import.help {
            return;
        }
        // The modal is composed after menu transforms: hit testing and visuals
        // share the viewport, irrespective of menu animation or window scale.
        self.buttons.clear();
        self.panel.sliders.clear();
        f.begin_modal();
        f.rect(
            [0., 0., crate::render::W, crate::render::H],
            [0.04, 0.08, 0.13, 0.75],
        );
        f.image(HELP_RECT, HD_HELP_TEXTURE, 1.);
        for (index, &(text, [x, y, w, h])) in HELP_TEXT.iter().enumerate() {
            let sx = HELP_RECT[2] / 1672.;
            let sy = HELP_RECT[3] / 941.;
            self.buttons.push(Button::named(
                format!("hd/help/{index}"), text,
                [HELP_RECT[0] + x * sx, HELP_RECT[1] + y * sy, w * sx, h * sy],
                Action::Ignore,
            ));
        }
        self.buttons.push(Button::named("hd/help/close", "关闭安装指南", CLOSE_RECT, Action::Back));
        let hovered = contains(CLOSE_RECT, self.cursor);
        f.rect(
            CLOSE_RECT,
            if hovered {
                [0.82, 0.88, 0.94, 1.]
            } else {
                [0.94, 0.95, 0.97, 0.95]
            },
        );
        f.quads.last_mut().unwrap().rounding = [21., 0.];
        // Two strokes make a real close control without depending on font glyphs.
        for (start, end) in [([1157., 69.], [1173., 85.]), ([1173., 69.], [1157., 85.])] {
            let dx: f32 = end[0] - start[0];
            let dy: f32 = end[1] - start[1];
            let length = dx.hypot(dy);
            let center = [(start[0] + end[0]) / 2., (start[1] + end[1]) / 2.];
            f.rect(
                [center[0] - length / 2., center[1] - 1.5, length, 3.],
                [0.12, 0.22, 0.35, 1.],
            );
            let q = f.quads.last_mut().unwrap();
            q.rotation = dy.atan2(dx);
            q.pivot = center;
        }
    }

    // Retain the space-saving 4× ZIP reader, separate from automatic installation.
    pub(super) fn draw_hd_import_controls(
        &mut self,
        f: &mut Frame,
        y: f32,
        paper: &Paper,
        focus: Rect,
        hover: Option<(f32, f32)>,
    ) {
        let status = hd_art::zip_status();
        let has_zips = !status.selected.is_empty();
        let mut controls = vec![(
            "hd_choose_zip",
            if has_zips { "更换直读包" } else { "直接读取 4× ZIP" },
            148.,
            Action::HdChoose(false),
        )];
        if has_zips {
            controls.push(("hd_append_zip", "追加", 66., Action::HdChoose(true)));
        }
        if has_zips || status.incomplete {
            controls.push(("hd_remove_zip", "取消直读", 100., Action::HdRemove));
        }
        controls.push(("hd_help", "说明", 66., Action::HdHelp));
        let width: f32 = controls.iter().map(|(_, _, w, _)| w + 6.).sum();
        let mut left = 640. - (width - 6.) / 2.;
        for (id, label, width, action) in controls {
            let rect = [left, y, width, 36.];
            if focus == rect || hover.is_some_and(|pt| contains(rect, pt)) {
                rounded_all_corners(f, rect, color(paper.accent, 0.12), 8., 0.);
                rounded_all_corners(f, rect, color(paper.accent, 0.60), 8., 1.);
            }
            label_at(f, id, label, [left, y + 5., width, 27.], 16., paper.accent, false);
            self.buttons.push(Button::captioned(
                format!("hd/{id}"), rect, action, f.text.last_mut().unwrap(),
            ));
            left += width + 6.;
        }
        let summary = if has_zips {
            format!(
                "直读 {}/{} 包 · {} 张{}",
                status.accessible,
                status.selected.len(),
                status.images,
                if status.incomplete { " · 未齐" } else { "" }
            )
        } else if status.incomplete {
            "直读记录无效".into()
        } else {
            "直读无需解压，请保留原 ZIP。".into()
        };
        label_at(
            f,
            "hd_zip_status",
            summary,
            [423., y + 39., 434., 26.],
            15.,
            paper.muted,
            false,
        );
    }

    pub(super) fn choose_hd_zips(&mut self, append: bool) {
        if self.view != View::Settings || self.settings_tab != 0 || self.hd_import.busy() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let mut dialog = rfd::FileDialog::new()
                .set_title("选择同版本的 4× 直读 ZIP")
                .add_filter("ZIP", &["zip"]);
            if let Some(folder) = hd_art::zip_status()
                .selected
                .first()
                .and_then(|p| p.parent())
            {
                if folder.is_dir() {
                    dialog = dialog.set_directory(folder);
                }
            }
            let (tx, rx) = mpsc::channel();
            let picker_open = self.hd_import.picker_open.clone();
            picker_open.store(true, std::sync::atomic::Ordering::Release);
            self.accessibility_update_suspension();
            self.clear_held_inputs();
            // As with the original-resource picker, rfd marshals the AppKit
            // panel to the main thread; archive validation runs on this worker.
            let result = std::thread::Builder::new()
                .name("hd-zip-picker".into())
                .spawn(move || {
                    let selected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        dialog.pick_files()
                    }));
                    picker_open.store(false, std::sync::atomic::Ordering::Release);
                    let outcome = match selected {
                            Ok(Some(paths)) if !paths.is_empty() => {
                                Outcome::Selected(hd_art::select_zips(paths, append))
                            }
                            Ok(_) => Outcome::Cancelled,
                            Err(_) => {
                                Outcome::Selected(Err(anyhow::anyhow!("无法打开系统文件选择器")))
                            }
                        };
                    let _ = tx.send(outcome);
                });
            match result {
                Ok(_) => self.hd_import.direct = Some(rx),
                Err(error) => {
                    self.hd_import.picker_open.store(false, std::sync::atomic::Ordering::Release);
                    self.accessibility_update_suspension();
                    self.notify(format!("无法启动高清素材选择：{error}"));
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = append;
        }
    }

    pub(super) fn remove_hd_zips(&mut self) {
        if self.view != View::Settings || self.settings_tab != 0 || self.hd_import.busy() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let (tx, rx) = mpsc::channel();
            match std::thread::Builder::new()
                .name("hd-zip-remove".into())
                .spawn(move || {
                    let _ = tx.send(Outcome::Removed(hd_art::remove_zips()));
                }) {
                Ok(_) => self.hd_import.direct = Some(rx),
                Err(error) => self.notify(format!("无法移除高清素材：{error}")),
            }
        }
    }

    pub(super) fn poll_direct_zips(&mut self) {
        let Some(job) = self.hd_import.direct.as_ref() else {
            return;
        };
        let outcome = match job.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Outcome::Selected(Err(anyhow::anyhow!("高清素材校验已中断")))
            }
        };
        self.hd_import.direct = None;
        match outcome {
            #[cfg(target_os = "macos")]
            Outcome::Cancelled => {}
            Outcome::Selected(Ok(())) => {
                self.finish_hd_selection(true, "高清素材已就绪");
            }
            Outcome::Removed(Ok(())) => {
                self.finish_hd_selection(
                    self.settings.hd_art && hd_art::available(),
                    "已取消直读，已导入的图片和原 ZIP 均保留",
                );
            }
            Outcome::Selected(Err(error)) | Outcome::Removed(Err(error)) => {
                self.notify(format!("高清素材操作失败：{error}"));
            }
        }
    }

    pub(super) fn finish_hd_selection(&mut self, enabled: bool, message: &str) {
        self.settings.hd_art = enabled;
        match self.settings.save(&self.settings_path) {
            Ok(()) => self.notify(message),
            Err(error) => self.notify(format!(
                "{message}；本次开关已应用，但设置保存失败：{error}"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::{
        event::MouseButton,
        keyboard::{Key, NamedKey},
    };

    #[test]
    fn hd_selection_reports_settings_write_failure() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-save-failure");
        // A directory at the intended file path makes replacement fail even
        // when tests run as a user with elevated filesystem permissions.
        let blocked = path.join("blocked-settings");
        std::fs::create_dir_all(&blocked).unwrap();
        ui.settings_path = blocked;
        ui.finish_hd_selection(true, "高清素材已就绪");
        assert!(ui.settings.hd_art);
        assert!(ui.toast.as_ref().unwrap().0.contains("设置保存失败"));
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn hd_help_modal_dismissal_and_input_isolation() {
        let (mut ui, path) = super::super::tests::temporary_ui("hd-help");
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.settings.no_window_animation = true;
        let prior_tab = ui.settings_tab;
        ui.settings.original_art = false;
        ui.menu.tick(1000, false);
        ui.frame();
        assert!(!ui.buttons.iter().any(|b| matches!(b.action, Action::HdChoose(_) | Action::HdHelp)));
        ui.perform(Action::Hd(crate::ui::hd_import::Control::Open));
        ui.frame();
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::HdChoose(false)))
        );
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::HdHelp))
        );

        ui.perform(Action::HdHelp);
        assert!(ui.hd_import.help);
        let frame = ui.frame();
        assert!(frame.overlay_start.is_some());
        assert!(
            frame
                .quads
                .iter()
                .any(|q| q.texture == HD_HELP_TEXTURE && q.rect == HELP_RECT)
        );
        assert!(frame.accessible_modal_start.is_some());
        assert_eq!(ui.buttons.len(), HELP_TEXT.len() + 1);
        for &(text, _) in HELP_TEXT {
            assert!(ui.buttons.iter().any(|button| button.semantic.as_ref().is_some_and(|(_, name)| name == text)));
        }
        assert!(ui.buttons.iter().all(|button| button.semantic.as_ref().is_some_and(|(id, _)| id.starts_with("hd/help/"))));
        assert!(ui.panel.sliders.is_empty());
        if cfg!(feature = "accessibility") {
            assert_eq!(ui.accessibility.navigation_focus(), Some("hd/help/0"));
            for (index, &(text, _)) in HELP_TEXT.iter().enumerate() {
                let id = format!("hd/help/{index}");
                let target = ui.accessibility.targets().iter()
                    .find(|target| target.id == id).expect("guide paragraph is unreachable");
                assert_eq!(target.name, text);
            }
        }

        // Underlying controls and clicks on the infographic cannot activate.
        ui.perform(Action::SettingsTab(3));
        assert_eq!(ui.settings_tab, prior_tab);
        ui.pointer_moved((500., 400.));
        ui.mouse_pressed(MouseButton::Left);
        ui.mouse_released(MouseButton::Left, &[]);
        assert!(ui.hd_import.help);
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.hd_import.help);

        // Click the empty backdrop, not the image.
        ui.pointer_moved((20., 20.));
        ui.mouse_released(MouseButton::Left, &[]);
        assert!(!ui.hd_import.help);
        assert_eq!(ui.view, View::Settings);

        // The real drawn close control and Escape both close the same modal.
        ui.perform(Action::HdHelp);
        ui.pointer_moved((CLOSE_RECT[0] + 10., CLOSE_RECT[1] + 10.));
        ui.mouse_released(MouseButton::Left, &[]);
        assert!(!ui.hd_import.help);
        if cfg!(feature = "accessibility") {
            ui.perform(Action::HdHelp);
            ui.frame();
            assert_eq!(ui.accessibility.navigation_focus(), Some("hd/help/0"));
            ui.accessibility_focus("hd/help/close");
            ui.key_pressed(&Key::Named(NamedKey::Enter));
            assert!(!ui.hd_import.help, "the focused close button did not activate");
        }
        ui.perform(Action::HdHelp);
        ui.key_pressed(&Key::Named(NamedKey::Escape));
        assert!(!ui.hd_import.help);
        assert_eq!(ui.view, View::Settings);
        assert_eq!(ui.settings_tab, prior_tab);

        let _ = std::fs::remove_dir_all(path);
    }
}
