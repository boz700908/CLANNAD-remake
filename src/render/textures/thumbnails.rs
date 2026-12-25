//! Timeline and save previews have their own bounded, asynchronous image cache.
use super::{Quad, upload};
use anyhow::{Context, Result};
use clannad_remake::asset_data::AssetSlice;
use image::RgbaImage;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
};

const EDGE: u32 = 384;
// Phone and tablet memory budgets are tighter than a desktop's, so the cache
// holds one preview and decodes one at a time there.
#[cfg(any(target_os = "android", target_os = "ios"))]
const CACHE_BYTES: u64 = 16 * 1024 * 1024;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const CACHE_BYTES: u64 = 32 * 1024 * 1024;
#[cfg(any(target_os = "android", target_os = "ios"))]
const PENDING_LIMIT: usize = 1;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const PENDING_LIMIT: usize = 2;

// Cropped layers can occupy fewer pixels on screen than the full image.
// Compare the uncropped size with the preview resolution in physical pixels.
pub(super) fn needs_detail(quad: &Quad, scale: f32) -> bool {
    (0..2).any(|axis| {
        let span = quad.uv[axis + 2].abs();
        span > 0. && quad.rect[axis + 2].abs() * scale > EDGE as f32 * span
    })
}

struct Request {
    index: usize,
    bytes: AssetSlice,
}

struct Texture {
    group: wgpu::BindGroup,
    bytes: u64,
    last_used: u64,
}

pub(super) struct Cache {
    requests: mpsc::SyncSender<Request>,
    results: mpsc::Receiver<(usize, Result<RgbaImage>)>,
    pending: HashSet<usize>,
    unavailable: HashSet<usize>,
    textures: HashMap<usize, Texture>,
    placeholder: Option<wgpu::BindGroup>,
}

fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    Ok(image::load_from_memory(bytes)?
        .thumbnail(EDGE, EDGE)
        .to_rgba8())
}

impl Cache {
    pub fn new() -> Result<Self> {
        let (requests, work) = mpsc::sync_channel::<Request>(PENDING_LIMIT);
        let (completed, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("timeline-thumbnails".into())
            .spawn(move || {
                while let Ok(Request { index, bytes }) = work.recv() {
                    let result = match super::hd_art::patch::image(index) {
                        Some(image) => Ok(image.thumbnail(EDGE, EDGE).to_rgba8()),
                        None => bytes.load().and_then(|bytes| decode(&bytes)),
                    };
                    if completed.send((index, result)).is_err() {
                        break;
                    }
                }
            })
            .context("start timeline thumbnail decoder")?;
        Ok(Self {
            requests,
            results,
            pending: HashSet::new(),
            unavailable: HashSet::new(),
            textures: HashMap::new(),
            placeholder: None,
        })
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        quads: &[Quad],
        bytes: &[Option<AssetSlice>],
        frame: u64,
    ) {
        let active: HashSet<_> = quads
            .iter()
            .filter(|q| q.thumbnail)
            .map(|q| q.texture)
            .collect();
        if !active.is_empty() && self.placeholder.is_none() {
            self.placeholder = Some(upload(
                device,
                queue,
                layout,
                sampler,
                &RgbaImage::new(1, 1),
            ));
        }
        while let Ok((index, result)) = self.results.try_recv() {
            self.pending.remove(&index);
            match result {
                Ok(image) => {
                    self.textures.insert(
                        index,
                        Texture {
                            bytes: u64::from(image.width()) * u64::from(image.height()) * 4,
                            group: upload(device, queue, layout, sampler, &image),
                            last_used: frame,
                        },
                    );
                }
                Err(error) => {
                    #[cfg(debug_assertions)]
                    eprintln!("Timeline thumbnail {index}: {error}");
                    let _ = error;
                    self.unavailable.insert(index);
                }
            }
        }
        for index in &active {
            if let Some(texture) = self.textures.get_mut(index) {
                texture.last_used = frame;
            }
        }
        let mut resident: u64 = self.textures.values().map(|t| t.bytes).sum();
        if resident > CACHE_BYTES {
            let mut old: Vec<_> = self
                .textures
                .iter()
                .filter(|(i, _)| !active.contains(*i))
                .map(|(&i, t)| (t.last_used, i))
                .collect();
            old.sort_unstable();
            for (_, index) in old {
                resident -= self.textures.remove(&index).unwrap().bytes;
                if resident <= CACHE_BYTES {
                    break;
                }
            }
        }
        // At most two decodes can be in flight, including completed results.
        // Every frame picks from what is visible now, without an offscreen backlog.
        for quad in quads.iter().filter(|q| q.thumbnail) {
            let index = quad.texture;
            if self.pending.len() >= PENDING_LIMIT {
                break;
            }
            if self.textures.contains_key(&index)
                || self.pending.contains(&index)
                || self.unavailable.contains(&index)
            {
                continue;
            }
            let Some(Some(bytes)) = bytes.get(index).copied() else {
                continue;
            };
            match self.requests.try_send(Request { index, bytes }) {
                Ok(()) => {
                    self.pending.insert(index);
                }
                Err(mpsc::TrySendError::Full(_)) => break,
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.unavailable.insert(index);
                }
            }
        }
    }

    pub fn ready(&self, index: usize) -> bool {
        self.textures.contains_key(&index)
    }

    pub fn get(&self, index: usize) -> &wgpu::BindGroup {
        self.textures
            .get(&index)
            .map(|t| &t.group)
            .or(self.placeholder.as_ref())
            .expect("prepared timeline preview")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba};
    use std::{io::Cursor, time::Duration};

    fn png() -> Vec<u8> {
        let image = RgbaImage::from_pixel(900, 450, Rgba([40, 80, 120, 128]));
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn only_refine_when_the_cropped_preview_is_smaller_than_the_display() {
        let mut frame = crate::render::Frame::default();
        frame.image([0., 0., 192., 108.], 3, 1.);
        let mut quad = frame.quads.pop().unwrap();
        assert!(!needs_detail(&quad, 2.));
        assert!(needs_detail(&quad, 3.));
        quad.uv[2] = 0.25;
        assert!(needs_detail(&quad, 1.));
    }

    #[test]
    fn preview_preserves_aspect_ratio_and_transparency() {
        let image = decode(&png()).unwrap();
        assert_eq!(image.dimensions(), (384, 192));
        assert_eq!(image.get_pixel(100, 100), &Rgba([40, 80, 120, 128]));
    }

    #[test]
    fn packed_lossless_webp_keeps_its_alpha() {
        let image = RgbaImage::from_pixel(900, 450, Rgba([40, 80, 120, 128]));
        let mut bytes = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
            .encode(image.as_raw(), 900, 450, image::ExtendedColorType::Rgba8)
            .unwrap();
        let preview = decode(&bytes).unwrap();
        assert_eq!(preview.dimensions(), (384, 192));
        assert_eq!(preview.get_pixel(100, 100), &Rgba([40, 80, 120, 128]));
    }

    #[test]
    fn worker_decodes_and_reports_failures_without_loading_the_render_thread() {
        let cache = Cache::new().unwrap();
        // Render-side requests borrow compressed bytes; the worker owns the pixel allocation.
        assert!(
            cache
                .requests
                .try_send(Request {
                    index: 7,
                    bytes: AssetSlice::whole(clannad_remake::asset_data::embedded(
                        include_bytes!("../../../assets/art/opening-v3/sky.png")
                    ))
                })
                .is_ok()
        );
        let (index, image) = cache.results.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(index, 7);
        assert!(image.unwrap().width() <= EDGE);
        assert!(
            cache
                .requests
                .try_send(Request {
                    index: 9,
                    bytes: AssetSlice::whole(clannad_remake::asset_data::embedded(
                        b"invalid image"
                    ))
                })
                .is_ok()
        );
        let (index, image) = cache.results.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(index, 9);
        assert!(image.is_err());
    }
}
