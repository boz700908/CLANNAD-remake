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

#[derive(Default)]
pub(super) struct Selection {
    pub pack: Option<Arc<Pack>>,
    root: Option<PathBuf>,
    scan: Option<Scan>,
}

struct Scan {
    gallery: bool,
    result: mpsc::Receiver<anyhow::Result<Pack>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Selection {
    // Root selection is owned by the native iOS resource handoff, not this scanner.
    pub(super) fn native_window_open(&self) -> bool { false }
    pub(super) fn busy(&self) -> bool {
        self.scan.is_some()
    }
}

impl Ui {
    // UIKit owns the security-scoped URL. Only use the current, verified directory.
    // A newly chosen installation invalidates both the old index and any pending scan.
    pub(crate) fn resume_artwork(&mut self, root: &std::path::Path) {
        self.artwork = Selection {
            root: Some(root.to_owned()),
            ..Default::default()
        };
        if self.settings.original_art {
            self.select_original_art();
        }
    }

    pub(super) fn gallery_artwork_available(&self) -> bool {
        self.artwork.pack.is_some() || self.artwork.busy() || self.artwork.root.is_some()
    }

    pub(super) fn prepare_gallery_artwork(&mut self) {
        if !self.gallery_artwork_available() {
            self.cg_gallery.disable_original();
            return;
        }
        self.scan_artwork(true);
    }

    pub(super) fn select_original_art(&mut self) {
        if self.artwork.pack.is_some() {
            self.settings.original_art = true;
            self.save_settings();
            return;
        }
        self.scan_artwork(false);
    }

    fn scan_artwork(&mut self, gallery: bool) {
        if self.artwork.busy() || self.artwork.pack.is_some() {
            return;
        }
        let Some(root) = self.artwork.root.clone() else {
            self.notify("请先选择完整的原版游戏目录");
            return;
        };
        let (tx, result) = mpsc::channel();
        let cancel = Arc::<AtomicBool>::default();
        self.artwork.scan = Some(Scan {
            result,
            gallery,
            cancel: cancel.clone(),
        });
        std::thread::spawn(move || {
            let _ = tx.send(Pack::open(&root, &cancel));
        });
    }

    fn artwork_error(&mut self, message: String) {
        self.cancel_artwork_selection();
        self.save_settings();
        self.notify(message);
    }

    pub(super) fn poll_artwork(&mut self) {
        if let Some(scan) = &self.artwork.scan {
            let result = match scan.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("目录检查中断")),
            };
            let gallery = scan.gallery;
            self.artwork.scan = None;
            match result {
                Ok(pack) => {
                    self.artwork.pack = Some(Arc::new(pack));
                    if !gallery {
                        self.settings.original_art = true;
                        self.save_settings();
                    }
                }
                Err(error) if gallery => {
                    self.cg_gallery.disable_original();
                    if self.view == super::View::CgGallery {
                        self.notify(format!("无法读取原版 CG，已恢复重绘：{error}"));
                    }
                }
                Err(error) => self.artwork_error(format!("原版美术不可用：{error}")),
            }
        }
        let failure = self
            .artwork
            .pack
            .as_ref()
            .and_then(|p| p.failure.lock().unwrap().take());
        if let Some(error) = failure {
            if self.view == super::View::CgGallery {
                self.cg_gallery.disable_original();
                self.notify(format!("无法读取原版 CG，已恢复重绘：{error}"));
            } else {
                self.artwork_error(format!("原版美术读取失败，已恢复重绘：{error}"));
            }
        }
    }

    pub(super) fn cancel_artwork_selection(&mut self) {
        self.artwork.scan = None;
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
