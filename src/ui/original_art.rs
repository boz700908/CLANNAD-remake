//! Keep the original art tree independent from the imported audio cache and HD ZIPs.
use super::{Frame, Ui};
use crate::render::{
    Rect,
    layout::{ORIGINAL_STAGE, Placement, W, original_margins},
    original_art::{Pack, fit},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[cfg(target_os = "android")]
mod picker;

#[derive(Default)]
pub(super) struct Selection {
    pub pack: Option<Arc<Pack>>,
    candidate: Option<PathBuf>,
    scan: Option<Scan>,
    retry_with_picker: bool,
    picking: bool,
    #[cfg(target_os = "android")]
    needs_directory: bool,
}

struct Scan {
    gallery: bool,
    result: mpsc::Receiver<anyhow::Result<Pack>>,
    cancel: Arc<AtomicBool>,
    #[cfg(target_os = "android")]
    picked: Option<PathBuf>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Selection {
    pub(super) fn native_window_open(&self) -> bool { self.picking }
    pub(super) fn busy(&self) -> bool {
        self.scan.is_some() || self.picking
    }
}

impl Ui {
    pub(crate) fn resume_artwork(&mut self, candidate: Option<&std::path::Path>) {
        self.artwork.candidate = candidate.map(ToOwned::to_owned);
        if self.settings.original_art {
            self.select_original_art(false);
        }
    }

    pub(super) fn select_original_art(&mut self, interactive: bool) {
        if self.artwork.busy() {
            return;
        }
        #[cfg(target_os = "android")]
        if interactive && self.artwork.needs_directory {
            self.choose_art_directory();
            return;
        }
        if self.artwork.pack.is_some() {
            self.settings.original_art = true;
            self.save_settings();
            return;
        }
        self.scan_artwork(None, interactive, false);
    }

    pub(super) fn gallery_artwork_available(&self) -> bool {
        self.artwork.pack.is_some()
            || self.artwork.busy()
            || cfg!(target_os = "android")
            || self
                .artwork
                .candidate
                .as_ref()
                .is_some_and(|path| path.is_dir())
    }

    pub(super) fn prepare_gallery_artwork(&mut self) {
        if !self.artwork.busy() && self.artwork.pack.is_none() {
            self.scan_artwork(None, false, true);
        }
    }

    fn scan_artwork(&mut self, picked: Option<PathBuf>, interactive: bool, gallery: bool) {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::<AtomicBool>::default();
        self.artwork.scan = Some(Scan {
            gallery,
            result: rx,
            cancel: cancel.clone(),
            #[cfg(target_os = "android")]
            picked: picked.clone(),
        });
        self.artwork.retry_with_picker = interactive;
        let candidate = self.artwork.candidate.clone();
        std::thread::spawn(move || {
            let result = (|| {
                #[cfg(target_os = "android")]
                let root = match &picked {
                    Some(root) => root.clone(),
                    None => picker::directory(candidate.as_deref())?,
                };
                #[cfg(not(target_os = "android"))]
                let root = picked
                    .or(candidate)
                    .or_else(|| std::env::var_os("CLANNAD_ORIGINAL_GAME_DIR").map(PathBuf::from))
                    .ok_or_else(|| anyhow::anyhow!("未指定原版游戏目录"))?;
                Pack::open(&root, &cancel)
            })();
            let _ = tx.send(result);
        });
    }

    fn artwork_error(&mut self, message: String) {
        self.settings.original_art = false;
        self.cg_gallery.disable_original();
        self.artwork.pack = None;
        #[cfg(target_os = "android")]
        {
            self.artwork.needs_directory = true;
        }
        self.save_settings();
        self.notify(message);
    }

    #[cfg(target_os = "android")]
    fn choose_art_directory(&mut self) {
        match picker::choose() {
            Ok(()) => {
                self.artwork.picking = true;
                self.accessibility_update_suspension();
            },
            Err(e) => self.notify(format!("无法打开文件选择器：{e}")),
        }
    }

    pub(super) fn poll_artwork(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(result) = picker::take() {
            let was_picking = std::mem::take(&mut self.artwork.picking);
            if was_picking {
                match result {
                    Ok(Some(root)) => self.scan_artwork(Some(root), false, false),
                    Ok(None) => {}
                    Err(e) => self.notify(e),
                }
            }
        }
        if let Some(result) = self
            .artwork
            .scan
            .as_ref()
            .and_then(|scan| match scan.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!(
                    "读取原版美术的后台任务已中断，请重试。"
                ))),
            })
        {
            let scan = self.artwork.scan.take().unwrap();
            #[cfg(target_os = "android")]
            let result = result.and_then(|pack| {
                if let Some(path) = &scan.picked {
                    picker::remember(path)?;
                }
                Ok(pack)
            });
            match result {
                Ok(pack) => {
                    #[cfg(target_os = "android")]
                    {
                        self.artwork.needs_directory = false;
                    }
                    self.artwork.pack = Some(Arc::new(pack));
                    if !scan.gallery {
                        self.settings.original_art = true;
                        self.save_settings();
                    }
                }
                Err(e) if scan.gallery => {
                    if self.cg_gallery.original() {
                        self.cg_gallery.disable_original();
                        if self.view == super::View::CgGallery {
                            self.notify(format!("无法读取原版 CG，已恢复重绘：{e}"));
                        }
                    }
                }
                Err(e) => {
                    self.artwork_error(format!("原版美术不可用：{e}"));
                    #[cfg(target_os = "android")]
                    if self.artwork.retry_with_picker {
                        self.choose_art_directory();
                    }
                }
            }
        }
        let failure = self
            .artwork
            .pack
            .as_ref()
            .and_then(|p| p.failure.lock().unwrap().take());
        if let Some(error) = failure {
            if self.view == super::View::CgGallery {
                // A bad gallery frame must not change the story's artwork preference.
                self.cg_gallery.disable_original();
                self.notify(format!("无法读取原版 CG，已恢复重绘：{error}"));
            } else {
                self.artwork_error(format!("原版美术读取失败，已恢复重绘：{error}"));
            }
        }
    }

    pub(super) fn cancel_artwork_selection(&mut self) {
        self.artwork.scan = None;
        self.artwork.picking = false;
        self.artwork.pack = None;
        self.settings.original_art = false;
    }
}

impl Frame {
    pub(super) fn picture_in(
        &mut self,
        id: &str,
        texture: usize,
        bounds: Rect,
        standard_size: [f32; 2],
        alpha: f32,
    ) -> Rect {
        let original = self.original_pack.as_ref().and_then(|p| p.picture(id));
        let rect = fit(bounds, original.map_or(standard_size, |(_, size)| size));
        self.image(rect, texture, alpha);
        self.quads.last_mut().unwrap().original = original.map(|(k, _)| k);
        rect
    }

    pub(super) fn gallery_picture_in(
        &mut self,
        id: &str,
        texture: usize,
        bounds: Rect,
        standard_size: [f32; 2],
        alpha: f32,
    ) -> Rect {
        let original = self.original_pack.as_ref().and_then(|p| p.lookup(id));
        let rect = fit(bounds, original.map_or(standard_size, |(_, size)| size));
        self.image(rect, texture, alpha);
        self.quads.last_mut().unwrap().original = original.map(|(k, _)| k);
        rect
    }

    /// A backdrop is fitted to the original logical canvas, while a sprite retains its
    /// transparent canvas and native size. Direction code adds stage offsets afterwards.
    pub(super) fn story_image(
        &mut self,
        id: &str,
        texture: usize,
        rect: Rect,
        alpha: f32,
        sprite: bool,
    ) {
        if sprite {
            self.portrait_image(rect, texture, alpha);
        } else {
            self.background_image(rect, texture, alpha);
        }
        let Some(pack) = &self.original_pack else {
            return;
        };
        let Some((key, size)) = pack.picture(id) else {
            return;
        };
        let q = self.quads.last_mut().unwrap();
        let [x, y, w, h] = if sprite {
            [(1280. - size[0]) * 0.5, 960. - size[1], size[0], size[1]]
        } else {
            fit([0., 0., 1280., 960.], size)
        };
        q.rect = [x, y * 0.75, w, h * 0.75];
        q.original = Some(key);
    }

    /// The ordinary stage already uses 720 vertical units and 1280 horizontal units.
    pub(super) fn pillarbox_stage(&mut self, start: (usize, usize)) {
        let Some(pack) = &self.original_pack else {
            return;
        };
        let [left_edge, _, width, _] = ORIGINAL_STAGE;
        let horizontal_scale = width / W;
        for q in &mut self.quads[start.0..] {
            q.placement = Placement::Canvas;
            q.rect[0] = left_edge + q.rect[0] * horizontal_scale;
            q.rect[2] *= horizontal_scale;
            q.pivot[0] = left_edge + q.pivot[0] * horizontal_scale;
            // Calendar vignettes, graphic captions and other directed layers also use
            // chapter textures. Keep their effect bounds, fitting the entire original.
            if q.original.is_none()
                && let Some(art) = clannad_remake::assets::CHAPTER_ART
                    .first()
                    .and_then(|first| q.texture.checked_sub(first.texture))
                    .and_then(|n| clannad_remake::assets::CHAPTER_ART.get(n))
                && let Some(key) = pack.key(art.resource)
                && let Some(size) = pack.size(key)
            {
                q.rect = fit(q.rect, size);
                q.original = Some(key);
            }
        }
        for t in &mut self.text[start.1..] {
            t.placement = Placement::Canvas;
            t.rect[0] = left_edge + t.rect[0] * horizontal_scale;
            t.rect[2] *= horizontal_scale;
            let clip = t.clip.unwrap_or([0., 0., 1280., 720.]);
            let left = (left_edge + horizontal_scale * clip[0]).max(left_edge);
            let right = (left_edge + horizontal_scale * (clip[0] + clip[2])).min(left_edge + width);
            t.clip = Some([left, clip[1], (right - left).max(0.), clip[3]]);
        }
        let bounds = self.original_canvas_bounds.unwrap_or([0., 0., 1280., 720.]);
        for rect in original_margins(bounds) {
            if rect[2] > 0. && rect[3] > 0. {
                self.rect(rect, [0., 0., 0., 1.]);
                self.quads.last_mut().unwrap().placement = Placement::Canvas;
            }
        }
    }
}

#[cfg(test)]
mod scan_lifecycle_tests {
    use super::*;
    #[test]
    fn artwork_picker_owns_background_navigation_until_cancelled() {
        use crate::ui::{Action, View, tests::temporary_ui};
        use winit::{event::MouseButton, keyboard::{Key, NamedKey}};
        let (mut ui, path) = temporary_ui("android-artwork-picker-owner");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        // The Java picker callback owns this flag. Inject that OS boundary
        // without opening a foreground Activity in a host model test.
        ui.artwork.picking = true;
        ui.accessibility_update_suspension();
        let focus = ui.accessibility.navigation_focus().map(str::to_owned);
        let cursor = ui.cursor;
        let story = ui.director.snapshot();
        assert!(ui.native_window_active());
        ui.pointer_moved((1200., 700.));
        ui.mouse_pressed(MouseButton::Left);
        ui.mouse_released(MouseButton::Left, &[]);
        ui.wheel(-1.);
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        ui.perform(Action::Back);
        ui.update();
        assert_eq!(ui.cursor, cursor);
        assert_eq!(ui.accessibility.navigation_focus(), focus.as_deref());
        assert_eq!(ui.view, View::Settings);
        assert_eq!(ui.director.snapshot(), story);
        ui.cancel_artwork_selection();
        ui.update();
        ui.frame();
        assert!(!ui.native_window_active());
        assert!(!ui.accessibility.is_suspended());
        assert_eq!(ui.accessibility.navigation_focus(), focus.as_deref());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn interrupted_artwork_scan_releases_busy_state_and_keeps_gallery_changes_local() {
        use crate::ui::{Action, View, tests::temporary_ui};
        for gallery in [false, true] {
            let (mut ui, path) = temporary_ui(if gallery { "gallery-scan-interruption" } else { "art-scan-interruption" });
            ui.settings.no_window_animation = true;
            ui.perform(Action::Open(if gallery { View::CgGallery } else { View::Settings }));
            ui.settings.original_art = true;
            let (sender, receiver) = mpsc::channel();
            ui.artwork.scan = Some(Scan {
                gallery, result: receiver, cancel: Default::default(),
                #[cfg(target_os = "android")]
                picked: None,
            });
            drop(sender);
            ui.update();
            assert!(!ui.artwork.busy());
            assert_eq!(ui.settings.original_art, gallery);
            if !gallery {
                assert!(ui.toast.as_ref().is_some_and(|(message, _)| message.contains("中断")));
            }
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
