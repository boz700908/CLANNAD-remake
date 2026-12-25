//! Select the artwork source independently of an optional local audio import.
use super::{Frame, Ui};
use crate::{
    audio::setup,
    render::{
        Rect,
        original_art::{Pack, fit},
    },
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

#[derive(Default)]
pub(super) struct Selection {
    pub pack: Option<Arc<Pack>>,
    candidate: Option<PathBuf>,
    scan: Option<mpsc::Receiver<(PathBuf, anyhow::Result<Pack>)>>,
    scan_gallery: bool,
    picker: Option<setup::Job>,
    choose_on_failure: bool,
}

impl Selection {
    pub(super) fn native_window_open(&self) -> bool { self.picker.is_some() }
    pub(super) fn busy(&self) -> bool {
        self.scan.is_some() || self.picker.is_some()
    }
}

impl Ui {
    pub(crate) fn artwork_directory(&mut self, directory: Option<&Path>) {
        if let Some(root) = directory.filter(|p| !p.ends_with("assets/audio/imported/current")) {
            self.artwork.candidate = Some(root.to_owned());
        }
    }
    pub(crate) fn resume_artwork(&mut self) {
        // A completed audio import may make the audio configuration point at its
        // own copy on the next launch. Keep the installation for future art switches.
        if self.settings.original_art_directory.is_none()
            && let Some(root) = &self.artwork.candidate
        {
            self.settings.original_art_directory = Some(root.clone());
            self.save_settings();
        }
        if self.settings.original_art {
            self.select_original_art(false);
        }
    }
    pub(super) fn select_original_art(&mut self, interactive: bool) {
        if self.artwork.scan.is_some() || self.artwork.picker.is_some() {
            return;
        }
        if self.artwork.pack.is_some() {
            self.settings.original_art = true;
            self.save_settings();
            return;
        }
        let path = self
            .settings
            .original_art_directory
            .clone()
            .filter(|p| p.is_dir())
            .or_else(|| self.artwork.candidate.clone());
        if let Some(path) = path {
            self.scan_artwork(path, interactive, false);
        } else if interactive {
            self.artwork.picker = Some(setup::choose_directory(None, None));
            self.accessibility_update_suspension();
        } else {
            self.artwork_error("请选择原版游戏目录以使用原版美术".into());
        }
    }
    fn scan_artwork(&mut self, path: PathBuf, choose_on_failure: bool, gallery: bool) {
        let (tx, rx) = mpsc::channel();
        self.artwork.choose_on_failure = choose_on_failure;
        self.artwork.scan_gallery = gallery;
        self.artwork.scan = Some(rx);
        std::thread::spawn(move || {
            let pack = Pack::open(&path);
            let _ = tx.send((path, pack));
        });
    }
    fn gallery_artwork_directory(&self) -> Option<PathBuf> {
        self.settings
            .original_art_directory
            .clone()
            .or_else(|| self.artwork.candidate.clone())
            .filter(|path| path.is_dir())
    }
    /// Whether the gallery can offer original artwork right now, either from an
    /// already loaded pack or from a directory that can be scanned silently.
    pub(super) fn gallery_artwork_available(&self) -> bool {
        self.artwork.pack.is_some()
            || self.artwork.scan.is_some()
            || self.gallery_artwork_directory().is_some()
    }
    /// Load the original pack for the gallery without changing the full-game
    /// artwork setting or persisting settings.
    pub(super) fn prepare_gallery_artwork(&mut self) {
        if self.artwork.pack.is_some()
            || self.artwork.scan.is_some()
            || self.artwork.picker.is_some()
        {
            return;
        }
        if let Some(path) = self.gallery_artwork_directory() {
            self.scan_artwork(path, false, true);
        }
    }
    fn artwork_error(&mut self, message: String) {
        self.settings.original_art = false;
        self.artwork.pack = None;
        if self.cg_gallery.original() {
            self.cg_gallery.disable_original();
        }
        self.save_settings();
        self.notify(message);
    }
    pub(super) fn poll_artwork(&mut self) {
        if let Some(result) = self
            .artwork
            .picker
            .as_ref()
            .and_then(setup::Job::directory_result)
        {
            self.artwork.picker = None;
            match result {
                Ok(Some(path)) => self.scan_artwork(path, false, false),
                Ok(None) => {}
                Err(e) => self.notify(e),
            }
        }
        let scanned=self.artwork.scan.as_ref().and_then(|rx|match rx.try_recv() {
            Ok((path,result))=>Some((Some(path),result)),
            Err(mpsc::TryRecvError::Empty)=>None,
            Err(mpsc::TryRecvError::Disconnected)=>Some((None,Err(anyhow::anyhow!("读取原版美术的任务已中断，请重试。")))),
        });
        if let Some((path, result)) = scanned {
            self.artwork.scan = None;
            let gallery = std::mem::take(&mut self.artwork.scan_gallery);
            match result {
                Ok(pack) => {
                    self.artwork.pack = Some(Arc::new(pack));
                    if !gallery {
                        if let Some(path)=path { self.settings.original_art_directory = Some(path); }
                        self.settings.original_art = true;
                        self.save_settings();
                    }
                }
                Err(e) => {
                    if gallery {
                        if self.view == crate::ui::View::CgGallery {
                            if self.cg_gallery.original() {
                                self.cg_gallery.disable_original();
                            }
                            self.notify(format!("原版美术不可用：{e}"));
                        }
                    } else {
                        self.artwork_error(format!("原版美术不可用：{e}"));
                        if self.artwork.choose_on_failure {
                            self.artwork.picker = Some(setup::choose_directory(path, None));
                        }
                    }
                }
            }
        }
        let error = self
            .artwork
            .pack
            .as_ref()
            .and_then(|pack| pack.failure.lock().unwrap().take());
        if let Some(error) = error {
            if self.view == super::View::CgGallery {
                // A gallery decode failure must not change the story's artwork preference.
                self.cg_gallery.disable_original();
                self.notify(format!("无法读取原版 CG，已恢复重绘：{error}"));
            } else {
                self.artwork_error(format!("原版美术读取失败，已恢复重绘：{error}"));
            }
        }
    }
    pub(super) fn cancel_artwork_selection(&mut self) {
        self.artwork.scan = None;
        self.artwork.scan_gallery = false;
        self.artwork.picker = None;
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

    /// Gallery frames are optional original artwork: a missing file must only
    /// fall back for that frame, not clear the pack or notify the global loader.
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
        self.image(rect, texture, alpha);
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
        for q in &mut self.quads[start.0..] {
            q.rect[0] = 160. + q.rect[0] * 0.75;
            q.rect[2] *= 0.75;
            q.pivot[0] = 160. + q.pivot[0] * 0.75;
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
            t.rect[0] = 160. + t.rect[0] * 0.75;
            t.rect[2] *= 0.75;
            let clip = t.clip.unwrap_or([0., 0., 1280., 720.]);
            let left = (160. + 0.75 * clip[0]).max(160.);
            let right = (160. + 0.75 * (clip[0] + clip[2])).min(1120.);
            t.clip = Some([left, clip[1], (right - left).max(0.), clip[3]]);
        }
        self.rect([0., 0., 160., 720.], [0., 0., 0., 1.]);
        self.rect([1120., 0., 160., 720.], [0., 0., 0., 1.]);
    }
}

#[cfg(test)]
mod picker_tests {
    use super::*;
    #[test]
    fn interrupted_artwork_scan_releases_busy_state_and_keeps_gallery_changes_local() {
        use crate::ui::{Action,View,tests::temporary_ui};
        for gallery in [false,true] {
            let (mut ui,path)=temporary_ui(if gallery {"gallery-scan-interruption"} else {"art-scan-interruption"});
            ui.settings.no_window_animation=true;
            ui.perform(Action::Open(if gallery {View::CgGallery} else {View::Settings}));
            ui.settings.original_art=true;
            let (sender,receiver)=mpsc::channel();
            ui.artwork.scan=Some(receiver);
            ui.artwork.scan_gallery=gallery;
            drop(sender);
            ui.update();
            assert!(!ui.artwork.busy());
            assert_eq!(ui.settings.original_art,gallery);
            assert!(ui.toast.as_ref().is_some_and(|(message,_)|message.contains("中断")));
            std::fs::remove_dir_all(path).unwrap();
        }
    }
    #[test]
    fn interrupted_artwork_picker_returns_input_and_keeps_the_current_style() {
        use crate::ui::{Action,View,tests::temporary_ui};
        let (mut ui,path)=temporary_ui("art-picker-interruption");
        ui.settings.no_window_animation=true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        let (sender,receiver)=mpsc::channel();
        ui.artwork.picker=Some(setup::Job{receiver,cancel:Arc::new(std::sync::atomic::AtomicBool::new(false))});
        drop(sender);
        ui.accessibility_update_suspension();
        assert!(ui.native_window_active());
        ui.update();
        assert!(!ui.native_window_active());
        assert!(!ui.accessibility.is_suspended());
        assert!(!ui.settings.original_art);
        assert!(ui.toast.as_ref().is_some_and(|(message,_)|message.contains("中断")));
        ui.perform(Action::Open(View::Extras));
        assert_eq!(ui.view,View::Extras);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::ui::tests::temporary_ui;

    #[test]
    fn windows_audio_cache_slots_do_not_replace_the_art_installation() {
        let (mut ui, saves) = temporary_ui("original-art-cache-slots");
        let original = saves.join("原版 CLANNAD");
        ui.artwork_directory(Some(&original));
        for slot in ["current", "alternate"] {
            let imported = saves.join("assets/audio/imported").join(slot);
            ui.artwork_directory(Some(&imported));
            assert_eq!(ui.artwork.candidate.as_deref(), Some(original.as_path()));
        }
        ui.resume_artwork();
        let restored = Ui::new(saves.clone()).unwrap();
        assert_eq!(restored.settings.original_art_directory, Some(original));
        assert!(!restored.settings.original_art);
        std::fs::remove_dir_all(saves).unwrap();
    }
}
