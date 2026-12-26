//! Upload only artwork used by the current frame; keep a small GPU cache.
use super::{
    PresentedArtwork, Quad, hd_art,
    ArtKey, original_art::Pack,
};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::{Arc, mpsc},
};
use wgpu::util::DeviceExt;
mod thumbnails;

// Preserve the other layers and input on this frame. Cache a transparent
// pixel like any other image so a broken layer cannot stall every redraw.
fn artwork_or_placeholder(index: usize, result: Result<RgbaImage>) -> RgbaImage {
    result.unwrap_or_else(|error| {
        eprintln!("无法显示图片 {index}，已跳过该图层：{error:#}");
        RgbaImage::new(1, 1)
    })
}
mod scene;

const HD_CACHE_BYTES: u64 = 256 * 1024 * 1024;
const HD_PENDING_LIMIT: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct HdKey {
    entry: hd_art::Candidates,
    edge: u32,
}

struct HdRequest {
    key: HdKey,
    standard: clannad_remake::asset_data::AssetData,
}

struct HdTexture {
    group: wgpu::BindGroup,
    scale: u32,
    bytes: u64,
    last_used: u64,
}

struct HdCache {
    pack: &'static hd_art::Pack,
    entries: Vec<Option<hd_art::Candidates>>,
    requests: mpsc::Sender<HdRequest>,
    results: mpsc::Receiver<(HdKey, Result<(RgbaImage, u32)>)>,
    pending: HashSet<HdKey>,
    unavailable: HashSet<hd_art::Candidates>,
    textures: HashMap<HdKey, HdTexture>,
    edge: u32,
}

impl HdCache {
    fn new(pack: &'static hd_art::Pack, sources: &[Option<&str>]) -> Option<Self> {
        let (requests, work) = mpsc::channel::<HdRequest>();
        let (completed, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("hd-artwork".into())
            .spawn(move || {
                while let Ok(HdRequest { key, standard }) = work.recv() {
                    let bytes = clannad_remake::asset_data::load(standard);
                    if completed
                        .send((key, pack.decode_best(key.entry, &bytes, key.edge)))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            pack,
            entries: sources
                .iter()
                .map(|source| source.and_then(|path| pack.entry(path)))
                .collect(),
            requests,
            results,
            pending: HashSet::new(),
            unavailable: HashSet::new(),
            textures: HashMap::new(),
            edge: 0,
        })
    }

    fn key(&self, quad: &Quad) -> Option<HdKey> {
        if self.edge == 0 || quad.original.is_some() || quad.standard_art || quad.thumbnail
            || hd_art::patch::custom::changed(quad.texture) {
            return None;
        }
        Some(HdKey {
            entry: self.entries.get(quad.texture).copied().flatten()?,
            edge: self.edge,
        })
    }

    fn trim(&mut self, active: &HashSet<HdKey>) {
        let mut resident: u64 = self.textures.values().map(|texture| texture.bytes).sum();
        if resident <= HD_CACHE_BYTES {
            return;
        }
        let mut candidates = self
            .textures
            .iter()
            .map(|(&key, texture)| (active.contains(&key), texture.last_used, key))
            .collect::<Vec<_>>();
        candidates.sort_unstable_by_key(|&(active, last_used, _)| (active, last_used));
        for (_, _, key) in candidates {
            resident -= self.textures.remove(&key).unwrap().bytes;
            if resident <= HD_CACHE_BYTES {
                break;
            }
        }
    }
}

pub(super) struct TextureCache {
    edit_preview: std::sync::Weak<RgbaImage>,
    picture_source: std::sync::Weak<crate::audio::sources::Sources>,
    movie: Option<crate::movie_stream::Playback>,
    movie_frame: Option<wgpu::BindGroup>,
    video_slots: Vec<usize>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    bytes: Vec<Option<clannad_remake::asset_data::AssetData>>,
    artwork_paths: Vec<Option<&'static str>>,
    groups: Vec<Option<wgpu::BindGroup>>,
    last_used: Vec<u64>,
    frame: u64,
    hd: Option<HdCache>,
    patch: Option<Arc<hd_art::patch::Layer>>,
    thumbnails: thumbnails::Cache,
    scene: scene::Cache,
    /// The Switch: an ending-film texture uploaded black because its picture was not decoded
    /// yet; dropped next frame so the real picture replaces it.
    #[cfg(target_os = "horizon")]
    tv_placeholder: Option<usize>,
}

impl TextureCache {
    pub(super) fn bind_snapshot(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> wgpu::BindGroup {
        bind_texture(device, &self.layout, &self.sampler, texture)
    }

    pub fn new(
        layout: wgpu::BindGroupLayout,
        sampler: wgpu::Sampler,
        bytes: Vec<Option<clannad_remake::asset_data::AssetData>>,
        sources: Vec<Option<&'static str>>,
    ) -> Result<Self> {
        let count = bytes.len();
        Ok(Self {
            edit_preview: Default::default(),
            picture_source: Default::default(),
            movie: None,
            movie_frame: None,
            video_slots: Vec::new(),
            layout,
            sampler,
            bytes,
            hd: hd_art::installed().and_then(|pack| HdCache::new(pack, &sources)),
            artwork_paths: sources,
            groups: (0..count).map(|_| None).collect(),
            last_used: vec![0; count],
            frame: 0,
            patch: hd_art::patch::active(),
            thumbnails: thumbnails::Cache::new()?,
            scene: scene::Cache::new(48 << 20)?,
            #[cfg(target_os = "horizon")]
            tv_placeholder: None,
        })
    }
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        edit_preview: &Option<Arc<RgbaImage>>,
        quads: &[Quad],
        dialog_portrait: Option<usize>,
        upcoming: &[ArtKey],
        fast_forward: bool,
        refine_thumbnails: bool,
        original_pack: &Option<Arc<Pack>>,
        hd_enabled: bool,
        scale: f32,
    ) -> Result<bool> {
        self.frame += 1;
        let preview = edit_preview.as_ref().map(Arc::downgrade).unwrap_or_default();
        if !self.edit_preview.ptr_eq(&preview) {
            self.groups[super::EDIT_PREVIEW_TEXTURE] = None;
            self.edit_preview = preview;
        }
        #[cfg(target_os = "horizon")]
        if let Some(index) = self.tv_placeholder.take() {
            self.groups[index] = None;
        }
        let patch = hd_art::patch::active();
        if self.patch.as_ref().map(Arc::as_ptr) != patch.as_ref().map(Arc::as_ptr) {
            self.thumbnails = thumbnails::Cache::new()?;
            self.scene = scene::Cache::new(48 << 20)?;
            self.groups.fill(None);
            self.patch = patch;
        }
        self.thumbnails.prepare(device, queue, &self.layout, &self.sampler, quads, &self.bytes, self.frame);
        if let Some(hd) = &mut self.hd {
            // Choose a sampling size for the current viewport. Decode one source
            // at a time off the render thread while the bundled art remains visible.
            let desired = super::W * scale * 1.25;
            hd.edge = if hd_enabled {
                // Pack sources can be up to 2048 px before upscaling.
                [2160, 2880, 4096]
                    .into_iter()
                    .find(|&edge| edge as f32 >= desired)
                    .unwrap_or(4096)
                    .min(device.limits().max_texture_dimension_2d)
            } else {
                0
            };
            hd.textures.retain(|key, _| key.edge == hd.edge);
            let active = quads
                .iter()
                .filter_map(|quad| hd.key(quad))
                .collect::<HashSet<_>>();
            while let Ok((key, result)) = hd.results.try_recv() {
                hd.pending.remove(&key);
                match result {
                    Ok((image, scale)) if active.contains(&key) => {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "HD artwork: {} ({}x{})",
                            hd.pack.path(key.entry).display(),
                            image.width(),
                            image.height()
                        );
                        hd.textures.insert(
                            key,
                            HdTexture {
                                bytes: u64::from(image.width()) * u64::from(image.height()) * 4,
                                group: upload(device, queue, &self.layout, &self.sampler, &image),
                                scale,
                                last_used: self.frame,
                            },
                        );
                    }
                    Ok(_) => {}
                    Err(error) => {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "HD fallback: {}: {error}",
                            hd.pack.path(key.entry).display()
                        );
                        let _ = error;
                        hd.unavailable.insert(key.entry);
                    }
                }
            }
            hd.trim(&active);
            for quad in quads {
                let Some(key) = hd.key(quad) else { continue };
                if let Some(texture) = hd.textures.get_mut(&key) {
                    texture.last_used = self.frame;
                } else if !fast_forward && hd.pending.len() < HD_PENDING_LIMIT
                    && !hd.unavailable.contains(&key.entry)
                    && let Some(standard) = self.bytes[quad.texture]
                    && hd.pending.insert(key)
                {
                    if hd.requests.send(HdRequest { key, standard }).is_err() {
                        hd.pending.remove(&key);
                        hd.unavailable.insert(key.entry);
                    }
                }
            }
        }
        // Discard placeholders from setup and textures from a previous installation.
        let picture_source = crate::audio::sources::current();
        let source_key = std::sync::Arc::downgrade(&picture_source);
        if !self.picture_source.ptr_eq(&source_key) {
            for (index, group) in self.groups.iter_mut().enumerate() {
                if super::original_art::required::picture(index).is_some() {
                    *group = None;
                }
            }
            self.picture_source = source_key;
            self.movie = None;
            self.movie_frame = None;
        }
        if !quads.iter().any(|q| clannad_remake::movies::frame(q.texture).is_some()) {
            self.movie = None;
            self.movie_frame = None;
        }
        let mut active = Vec::new();
        let mut hints = upcoming.to_vec();
        if let Some(index) = dialog_portrait {
            hints.push(ArtKey::Bundled(index));
        }
        for q in quads {
            if q.thumbnail {
                // Reuse the bounded scene cache for large cards. Selected
                // artwork is already first in hints, ordinary cards never
                // join the set of images required to present this frame.
                if refine_thumbnails && thumbnails::needs_detail(q, scale)
                    && let Some(key) = self.scene_key(q)
                    && !hints.contains(&key)
                {
                    hints.push(key);
                }
                continue;
            }
            if self.hd_texture(q).is_none()
                && let Some(key) = self.scene_key(q)
            {
                if q.fixed_in_menu {
                    hints.push(key);
                } else {
                    active.push(key);
                }
            }
        }
        if !self.scene.prepare(
            device, queue, &self.layout, &self.sampler, original_pack,
            &active, &hints, &self.bytes, self.frame,
        )? {
            return Ok(false);
        }
        let used: HashSet<_> = quads
            .iter()
            .filter(|q| !q.thumbnail && self.hd_texture(q).is_none() && self.scene_key(q).is_none())
            .map(|q| q.texture)
            .collect();
        // Video textures are sequential and should not crowd the still-image cache.
        for index in self.video_slots.drain(..) {
            if !used.contains(&index) {
                self.groups[index] = None;
                #[cfg(target_os = "horizon")]
                if index >= super::TV_ENDING_TEXTURE {
                    clannad_remake::movies::tv_forget(index - super::TV_ENDING_TEXTURE);
                }
            }
        }
        for &index in &used {
            ensure!(
                index < self.bytes.len(),
                "Invalid artwork texture index {index}"
            );
            self.last_used[index] = self.frame;
            if let Some((id, frame)) = clannad_remake::movies::frame(index) {
                if self.movie.as_ref().is_none_or(|m| m.id != id) {
                    self.movie_frame = None;
                    self.movie = match crate::movie_stream::Playback::start(id, picture_source.clone()) {
                        Ok(movie) => Some(movie),
                        Err(error) => {
                            crate::audio::sources::failed("movie", id, &error);
                            None
                        }
                    };
                }
                if let Some(movie) = &mut self.movie {
                    if movie.rewound(frame) {
                        self.movie_frame = None;
                    }
                    match movie.poll(frame) {
                        Ok(Some(image)) => self.movie_frame = Some(upload(
                            device, queue, &self.layout, &self.sampler, &image,
                        )),
                        Ok(None) => {}
                        Err(error) => crate::audio::sources::failed("movie", id, &error),
                    }
                }
                // Keep the last completed frame while the script clock advances.
                let view = self.movie_frame.get_or_insert_with(|| upload(
                    device, queue, &self.layout, &self.sampler, &RgbaImage::new(1, 1),
                ));
                self.groups[index] = Some(view.clone());
                self.video_slots.push(index);
                continue;
            }
            if index >= super::TV_ENDING_TEXTURE {
                self.video_slots.push(index);
            }
            if self.groups[index].is_some() {
                continue;
            }
            #[cfg(target_os = "horizon")]
            if (super::TV_ENDING_TEXTURE
                ..super::TV_ENDING_TEXTURE + clannad_remake::movies::TV_FILM.pictures.len())
                .contains(&index)
            {
                let image = clannad_remake::movies::tv_take(index - super::TV_ENDING_TEXTURE)
                    .unwrap_or_else(|| {
                        self.tv_placeholder = Some(index);
                        RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
                    });
                self.groups[index] = Some(upload(device, queue, &self.layout, &self.sampler, &image));
                continue;
            }
            let image = if index == super::EDIT_PREVIEW_TEXTURE {
                Cow::Borrowed(edit_preview.as_deref().context("缺少美术预览")?)
            } else if index == super::TITLE_LETTERS_TEXTURE {
                Cow::Borrowed(&crate::title_lettering::ATLAS.image)
            } else if (super::TIMELINE_NAV_TEXTURE..super::TIMELINE_NAV_TEXTURE+3).contains(&index) {
                Cow::Owned(crate::ui::timeline_navigation_texture(index-super::TIMELINE_NAV_TEXTURE))
            } else if (clannad_remake::credits::texture_start()
                ..clannad_remake::credits::texture_start() + clannad_remake::credits::PHOTO_COUNT)
                .contains(&index)
            {
                Cow::Owned(artwork_or_placeholder(index, clannad_remake::credits::photo_image(
                    index - clannad_remake::credits::texture_start(),
                )))
            } else if let Some(picture) = super::original_art::required::picture(index) {
                if picture_source.original_path.is_none() {
                    Cow::Owned(image::RgbaImage::new(1, 1))
                } else {
                    Cow::Owned(super::original_art::required::decode(&picture_source, picture)
                        .unwrap_or_else(|error| {
                            crate::audio::sources::failed("picture", picture.id, &error);
                            image::RgbaImage::new(1, 1)
                        }))
                }
            } else if let Some(bytes) = self.bytes[index] {
                let data = clannad_remake::asset_data::load(bytes);
                if index >= super::TV_ENDING_TEXTURE {
                    Cow::Owned(clannad_remake::movies::decode_tv_frame(&data).unwrap_or_else(|error| {
                        eprintln!("TV ending texture {index}: {error}");
                        RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
                    }))
                } else {
                    Cow::Owned(artwork_or_placeholder(index, image::load_from_memory(&data)
                        .map(image::DynamicImage::into_rgba8).map_err(Into::into)))
                }
            } else {
                Cow::Owned(image::RgbaImage::from_pixel(
                    1,
                    1,
                    image::Rgba([255, 255, 255, 255]),
                ))
            };
            self.groups[index] = Some(upload(device, queue, &self.layout, &self.sampler, &image));
        }
        let mut resident = self.groups.iter().filter(|g| g.is_some()).count();
        let limit = 24.max(used.len());
        if resident > limit {
            let mut candidates: Vec<_> = self
                .groups
                .iter()
                .enumerate()
                .filter(|(i, g)| g.is_some() && !used.contains(i))
                .map(|(i, _)| (self.last_used[i], i))
                .collect();
            candidates.sort_unstable();
            for (_, index) in candidates {
                self.groups[index] = None;
                #[cfg(target_os = "horizon")]
                if index >= super::TV_ENDING_TEXTURE {
                    clannad_remake::movies::tv_forget(index - super::TV_ENDING_TEXTURE);
                }
                resident -= 1;
                if resident <= limit {
                    break;
                }
            }
        }
        Ok(true)
    }
    fn scene_key(&self, quad: &Quad) -> Option<ArtKey> {
        if let Some(key) = quad.original {
            return Some(ArtKey::Original(key));
        }
        let i = quad.texture;
        (i != super::TITLE_BACKGROUND_TEXTURE
            && self.artwork_paths.get(i)?.is_some()
            && self.bytes.get(i)?.is_some()).then_some(ArtKey::Bundled(i))
    }
    pub fn dialog_ready(&self, quad: &Quad) -> bool {
        !quad.fixed_in_menu || self.hd_texture(quad).is_some()
            || self.scene_key(quad).is_none_or(|key| self.scene.get(key).is_some())
    }

    fn hd_texture(&self, quad: &Quad) -> Option<&HdTexture> {
        let hd = self.hd.as_ref()?;
        hd.textures.get(&hd.key(quad)?)
    }
    pub fn get(&self, quad: &Quad, presented: &mut Vec<PresentedArtwork>) -> &wgpu::BindGroup {
        let hd = self.hd_texture(quad);
        let detail = quad.thumbnail.then(|| self.scene.get(ArtKey::Bundled(quad.texture))).flatten();
        if (quad.tint[3] > 0. || quad.bottom_tint[3] > 0.)
            && (!quad.thumbnail || detail.is_some() || self.thumbnails.ready(quad.texture))
            && let Some(&Some(path)) = self.artwork_paths.get(quad.texture)
        {
            let variant = if quad.original.is_some() {
                "original"
            } else {
                match hd {
                    Some(texture) if texture.scale == 4 => "4x",
                    Some(texture) if texture.scale == 2 => "2x",
                    Some(_) => "1x-pack",
                    None => "standard",
                }
            };
            let artwork = PresentedArtwork { path, variant };
            if !presented.contains(&artwork) {
                presented.push(artwork);
            }
        }
        if quad.thumbnail {
            return detail.unwrap_or_else(|| self.thumbnails.get(quad.texture));
        }
        if hd.is_none() && let Some(key) = self.scene_key(quad) {
            return self.scene.get(key).expect("visible scene prepared");
        }
        hd.map(|texture| &texture.group).unwrap_or_else(|| {
            self.groups[quad.texture]
                .as_ref()
                .expect("current frame texture uploaded")
        })
    }
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    image: &RgbaImage,
) -> wgpu::BindGroup {
    let (width, height) = super::fit_gpu(
        image.width(), image.height(), device.limits().max_texture_dimension_2d,
    );
    let resized;
    let image = if image.dimensions() == (width, height) {
        image
    } else {
        resized = if image.is_empty() {
            RgbaImage::new(1, 1)
        } else {
            image::imageops::thumbnail(image, width, height)
        };
        &resized
    };
    let (width, height) = image.dimensions();
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("current artwork"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        image.as_raw(),
    );
    bind_texture(device, layout, sampler, &texture)
}

fn bind_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    texture: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = texture.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cached artwork"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
