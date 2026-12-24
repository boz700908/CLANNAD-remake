//! A single HD lane alternates between decoding and a bounded GPU transfer.
//! Never keep two decoded high-resolution images waiting for the render thread.
use super::{
    ArtKey, Quad, art_key, bind_texture, cache_tint, hd_art,
    hd_request::{HdKey, Pending, Plan, Target, upload_rows},
};
use anyhow::Result;
use image::RgbaImage;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

struct Request {
    target: Target,
    standard: &'static [u8],
    source: Option<&'static str>,
    cancelled: Arc<AtomicBool>,
}

pub(super) struct HdTexture {
    pub group: wgpu::BindGroup,
    pub scale: u32,
    bytes: u64,
    last_used: u64,
}

struct Transfer {
    key: HdKey,
    image: RgbaImage,
    texture: wgpu::Texture,
    row: u32,
}

impl Transfer {
    fn new(device: &wgpu::Device, key: HdKey, image: RgbaImage) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("HD artwork"),
            size: wgpu::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            key,
            image,
            texture,
            row: 0,
        }
    }

    fn advance(&mut self, queue: &wgpu::Queue) -> bool {
        let (width, height) = self.image.dimensions();
        let rows = upload_rows(width, height - self.row);
        let stride = width * 4;
        let start = (self.row * stride) as usize;
        let end = start + (rows * stride) as usize;
        let mut dst = self.texture.as_image_copy();
        dst.origin.y = self.row;
        queue.write_texture(
            dst,
            &self.image.as_raw()[start..end],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
        self.row += rows;
        self.row == height
    }
}

pub(super) struct HdCache {
    pub pack: Arc<hd_art::Pack>,
    entries: Vec<Option<usize>>,
    requests: mpsc::Sender<Request>,
    results: mpsc::Receiver<(HdKey, Result<Option<RgbaImage>>)>,
    pending: Option<Pending>,
    transfer: Option<Transfer>,
    unavailable: HashSet<usize>,
    cold: HashSet<HdKey>,
    textures: HashMap<HdKey, HdTexture>,
    edge: u32,
}

impl HdCache {
    pub fn new(pack: Arc<hd_art::Pack>, sources: &[Option<&str>]) -> Option<Self> {
        let (requests, work) = mpsc::channel::<Request>();
        let (completed, results) = mpsc::channel();
        let worker_pack = pack.clone();
        std::thread::Builder::new()
            .name("hd-artwork".into())
            .spawn(move || {
                while let Ok(Request {
                    target,
                    standard,
                    source,
                    cancelled,
                }) = work.recv()
                {
                    let key = target.key;
                    let result = worker_pack.decode(key.entry, standard, source, key.edge, || {
                        #[cfg(target_os = "android")]
                        if target.min_budget() > hd_art::android::budget_bytes() {
                            return true;
                        }
                        cancelled.load(Ordering::Relaxed)
                    });
                    if completed.send((key, result)).is_err() {
                        break;
                    }
                    #[cfg(target_os = "android")]
                    crate::runtime::wake_android();
                }
            })
            .ok()?;
        Some(Self {
            entries: sources
                .iter()
                .map(|source| source.and_then(|path| pack.entry(path)))
                .collect(),
            pack,
            requests,
            results,
            pending: None,
            transfer: None,
            unavailable: HashSet::new(),
            cold: HashSet::new(),
            textures: HashMap::new(),
            edge: 0,
        })
    }

    fn bundled(&self, texture: usize) -> Option<HdKey> {
        if self.edge == 0 {
            return None;
        }
        Some(HdKey {
            entry: self.entries.get(texture).copied().flatten()?,
            edge: self.edge,
        })
    }

    fn key(&self, quad: &Quad) -> Option<HdKey> {
        if quad.original.is_some() || quad.standard_art || quad.thumbnail {
            return None;
        }
        self.bundled(quad.texture)
    }

    pub fn get(&self, quad: &Quad) -> Option<&HdTexture> {
        self.textures.get(&self.key(quad)?)
    }

    pub fn cached(&self, key: ArtKey) -> bool {
        matches!(key, ArtKey::Bundled(i) if self.bundled(i).is_some_and(|k| self.textures.contains_key(&k)))
    }

    fn target(&self, key: HdKey, texture: usize, ahead: bool) -> Target {
        Target {
            key,
            texture,
            ahead,
            bytes: self.pack.texture_bytes(key.entry, key.edge),
            decode: self.pack.decode_bytes(key.entry),
            resident: self.textures.contains_key(&key),
        }
    }

    // Run before standard fallback is resolved, so eviction cannot invalidate
    // the bind groups chosen by the current frame.
    pub fn schedule(
        &mut self,
        quads: &[Quad],
        hints: &[ArtKey],
        bytes: &[Option<&[u8]>],
        edge: u32,
        budget: u64,
        skipping: bool,
        frame: u64,
    ) -> Option<Target> {
        self.edge = edge;
        self.textures.retain(|key, _| key.edge == edge);
        let mut plan = Plan::new(budget);
        for quad in quads {
            if let Some(key) = self.key(quad)
                && !self.unavailable.contains(&key.entry)
                && bytes.get(quad.texture).is_some_and(Option::is_some)
            {
                plan.add(self.target(key, quad.texture, false));
            }
        }
        self.cold.retain(|key| {
            key.edge == edge
                && hints.iter().any(|k| match *k {
                    ArtKey::Bundled(i) => self.entries.get(i) == Some(&Some(key.entry)),
                    ArtKey::Original(_) => false,
                })
        });
        for &hint in hints {
            if let ArtKey::Bundled(i) = hint
                && let Some(key) = self.bundled(i)
                && !self.unavailable.contains(&key.entry)
                && !self.cold.contains(&key)
                && bytes.get(i).is_some_and(Option::is_some)
            {
                plan.add(self.target(key, i, true));
            }
        }
        let current = self
            .pending
            .as_ref()
            .map(|p| p.key)
            .or_else(|| self.transfer.as_ref().map(|t| t.key));
        let next = plan.next(skipping, current);
        let wanted = next.map(|t| t.key);
        if let Some(job) = &self.pending {
            job.update(wanted);
        }
        if self
            .transfer
            .as_ref()
            .is_some_and(|t| Some(t.key) != wanted)
        {
            self.transfer = None;
        }
        let limit = plan.resident_limit(next);
        let mut resident = 0;
        for (key, texture) in &mut self.textures {
            if plan.visible(*key) {
                texture.last_used = frame;
            }
            resident += texture.bytes;
        }
        while resident > limit {
            let Some(&key) = self
                .textures
                .keys()
                .max_by_key(|&&k| (plan.rank(k), std::cmp::Reverse(self.textures[&k].last_used)))
            else {
                break;
            };
            resident -= self.textures.remove(&key).unwrap().bytes;
        }
        next
    }

    pub fn advance(
        &mut self,
        target: Option<Target>,
        scene_ready: bool,
        uploaded_standard: bool,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        bytes: &[Option<&'static [u8]>],
        paths: &[Option<&'static str>],
        frame: u64,
    ) {
        // Leave completed pixels in the single result slot until we have a
        // renderable frame. Always drain cancelled work, including late errors.
        if let Some(job) = &self.pending {
            let wanted = target.is_some_and(|t| job.accepts(t.key));
            if wanted && (!scene_ready || uploaded_standard) {
                return;
            }
            match self.results.try_recv() {
                Ok((key, result)) => {
                    let job = self.pending.take().unwrap();
                    if let Some(t) = target
                        && job.accepts(key)
                        && key == t.key
                    {
                        match result {
                            Ok(Some(image)) => {
                                debug_assert_eq!(image.as_raw().len() as u64, t.bytes);
                                self.transfer = Some(Transfer::new(device, key, image));
                            }
                            Ok(None) => return,
                            Err(error) => {
                                #[cfg(debug_assertions)]
                                eprintln!(
                                    "HD fallback: {}: {error}",
                                    self.pack.path(key.entry).display()
                                );
                                let _ = error;
                                if t.ahead {
                                    // Retry once the image is needed on screen.
                                    self.cold.insert(key);
                                } else {
                                    #[cfg(target_os = "android")]
                                    self.pack.mark_incomplete();
                                    self.unavailable.insert(key.entry);
                                }
                                return;
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    return;
                }
            }
        }
        let Some(target) = target else { return };
        let key = target.key;
        if let Some(upload) = self.transfer.as_mut() {
            if !scene_ready || uploaded_standard || !upload.advance(queue) {
                return;
            }
            let upload = self.transfer.take().unwrap();
            debug_assert_eq!(upload.key, key);
            #[cfg(debug_assertions)]
            eprintln!(
                "HD artwork: {} ({}x{}, ahead={})",
                self.pack.path(key.entry).display(),
                upload.image.width(),
                upload.image.height(),
                target.ahead
            );
            if crate::dualscreen::attached() {
                let path = self.pack.path(key.entry).to_string_lossy();
                let source = paths[target.texture]
                    .filter(|p| !p.is_empty())
                    .unwrap_or(&path);
                cache_tint(art_key(source), &upload.image);
            }
            self.textures.insert(
                key,
                HdTexture {
                    group: bind_texture(device, layout, sampler, &upload.texture),
                    scale: self.pack.scale(key.entry),
                    bytes: target.bytes,
                    last_used: frame,
                },
            );
        } else if scene_ready || !target.ahead {
            let job = Pending::new(key);
            let request = Request {
                target,
                standard: bytes[target.texture].unwrap(),
                source: paths[target.texture],
                cancelled: job.token(),
            };
            if self.requests.send(request).is_ok() {
                self.pending = Some(job);
            } else {
                // The worker has stopped. Keep using the standard image without
                // resubmitting every frame or flagging the pack as corrupt.
                self.unavailable.insert(key.entry);
            }
        }
    }
}
