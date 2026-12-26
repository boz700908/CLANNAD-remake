//! Bounded decoding: at most one speculative image. On larger devices
//! a second lane can serve a visible miss immediately after a jump.
use super::{Pack, upload};
use crate::render::ArtKey;
use anyhow::{Result, ensure};
use image::RgbaImage;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, mpsc},
};

enum Source {
    Bundled(clannad_remake::asset_data::AssetData),
    Original(Arc<Pack>),
}

impl Source {
    fn decode(&self, key: ArtKey) -> Result<RgbaImage> {
        match (self, key) {
            (Self::Bundled(bytes), ArtKey::Bundled(index)) => {
                if let Some(image) = super::hd_art::patch::image(index) {
                    return Ok(image.into_rgba8());
                }
                Ok(image::load_from_memory(&clannad_remake::asset_data::load(*bytes))?.into_rgba8())
            }
            (Self::Original(pack), ArtKey::Original(key)) => pack.decode(key),
            _ => anyhow::bail!("图片来源不匹配"),
        }
    }
}

struct Entry {
    group: wgpu::BindGroup,
    bytes: usize,
    used: u64,
}

fn visible_image(key: ArtKey, image: Result<RgbaImage>, visible: bool) -> Result<RgbaImage> {
    // Keep prefetch failures retryable and route original-art errors back
    // through the existing UI that switches the player to the remake.
    match key {
        ArtKey::Bundled(index) if visible => Ok(super::artwork_or_placeholder(index, image)),
        _ => image,
    }
}

struct Lane {
    request: mpsc::SyncSender<(ArtKey, Source)>,
    result: mpsc::Receiver<(ArtKey, Source, Result<RgbaImage>)>,
    busy: Option<ArtKey>,
}

impl Lane {
    fn new() -> Result<Self> {
        let (request, work) = mpsc::sync_channel::<(ArtKey, Source)>(1);
        let (send, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("scene-decode".into())
            .spawn(move || {
                while let Ok((key, source)) = work.recv() {
                    let image = source.decode(key);
                    if send.send((key, source, image)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            request,
            result,
            busy: None,
        })
    }
}

pub(super) struct Cache {
    lanes: Vec<Lane>,
    pack: Option<Arc<Pack>>,
    entries: HashMap<ArtKey, Entry>,
    cold: HashSet<ArtKey>,
    limit: usize,
}

fn next_request(
    active: &[ArtKey],
    hints: &[ArtKey],
    missing: impl Fn(&ArtKey) -> bool,
    cold: &HashSet<ArtKey>,
) -> Option<(ArtKey, bool)> {
    if let Some(&key) = active.iter().find(|k| missing(k)) {
        return Some((key, true));
    }
    hints
        .iter()
        .find(|k| !cold.contains(k) && missing(k))
        .map(|&key| (key, false))
}

impl Cache {
    pub(super) fn new(limit: usize) -> Result<Self> {
        let mut lanes = vec![Lane::new()?];
        if limit > 48 << 20
            && let Ok(lane) = Lane::new()
        {
            lanes.push(lane);
        }
        Ok(Self {
            lanes,
            pack: None,
            entries: HashMap::new(),
            cold: HashSet::new(),
            limit,
        })
    }

    pub(super) fn get(&self, key: ArtKey) -> Option<&wgpu::BindGroup> {
        self.entries.get(&key).map(|entry| &entry.group)
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        pack: &Option<Arc<Pack>>,
        active: &[ArtKey],
        hints: &[ArtKey],
        bytes: &[Option<clannad_remake::asset_data::AssetData>],
        now: u64,
    ) -> Result<bool> {
        if self.pack.as_ref().map(Arc::as_ptr) != pack.as_ref().map(Arc::as_ptr) {
            self.entries.retain(|k, _| matches!(k, ArtKey::Bundled(_)));
            self.pack.clone_from(pack);
            self.cold.clear();
        }
        ensure!(
            self.pack.is_some() || !active.iter().any(|k| matches!(k, ArtKey::Original(_))),
            "当前画面需要原版图片目录"
        );
        self.cold.retain(|key| hints.contains(key));
        // At most one GPU upload per frame. Prefer the displayed shot.
        self.lanes
            .sort_unstable_by_key(|lane| !lane.busy.is_some_and(|k| active.contains(&k)));
        for lane in &mut self.lanes {
            if lane.busy.is_none() {
                continue;
            }
            match lane.result.try_recv() {
                Ok((key, source, image)) => {
                    lane.busy = None;
                    let same_pack = match source {
                        Source::Original(p) => {
                            self.pack.as_ref().is_some_and(|pack| Arc::ptr_eq(pack, &p))
                        }
                        Source::Bundled(_) => true,
                    };
                    if same_pack && (active.contains(&key) || hints.contains(&key)) {
                        let image = image.and_then(|image| {
                            ensure!(!image.is_empty(), "图片尺寸为空");
                            Ok(image)
                        });
                        match visible_image(key, image, active.contains(&key)) {
                            Ok(image) => {
                                self.entries.insert(
                                    key,
                                    Entry {
                                        bytes: image.as_raw().len(),
                                        used: now,
                                        group: upload(device, queue, layout, sampler, &image),
                                    },
                                );
                            }
                            Err(_) if !active.contains(&key) => {
                                self.cold.insert(key);
                            }
                            Err(error) => {
                                if let ArtKey::Original(_) = key
                                    && let Some(pack) = &self.pack
                                {
                                    *pack.failure.lock().unwrap() = Some(format!("{error:#}"));
                                    return Ok(false);
                                }
                                return Err(error);
                            }
                        }
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("场景解码线程已停止"),
            }
        }

        let mut resident = 0;
        for (key, entry) in &mut self.entries {
            resident += entry.bytes;
            if active.contains(key) {
                entry.used = now;
            }
        }
        while resident > self.limit {
            let Some((&key, _)) = self
                .entries
                .iter()
                .filter(|(k, _)| !active.contains(k))
                .min_by_key(|(k, e)| {
                    let distance = hints.iter().position(|h| h == *k).unwrap_or(usize::MAX);
                    (std::cmp::Reverse(distance), e.used)
                })
            else {
                break;
            };
            resident -= self.entries.remove(&key).unwrap().bytes;
            if hints.contains(&key) {
                self.cold.insert(key);
            }
        }
        let missing = |k: &ArtKey| {
            !self.entries.contains_key(k)
                && match *k {
                    ArtKey::Bundled(i) => bytes.get(i).is_some_and(Option::is_some),
                    ArtKey::Original(_) => self.pack.is_some(),
                }
        };
        let ready = !active.iter().any(missing);
        while let Some(index) = self.lanes.iter().position(|lane| lane.busy.is_none()) {
            let in_flight = |k: &ArtKey| self.lanes.iter().any(|l| l.busy == Some(*k));
            let speculating = self
                .lanes
                .iter()
                .filter_map(|l| l.busy)
                .any(|k| !active.contains(&k));
            let Some((key, _)) = next_request(
                active,
                if speculating { &[] } else { hints },
                |k| missing(k) && !in_flight(k),
                &self.cold,
            ) else {
                break;
            };
            let source = match key {
                ArtKey::Bundled(i) => Source::Bundled(bytes[i].unwrap()),
                ArtKey::Original(_) => Source::Original(self.pack.as_ref().unwrap().clone()),
            };
            self.lanes[index]
                .request
                .try_send((key, source))
                .map_err(|_| anyhow::anyhow!("无法提交场景解码任务"))?;
            self.lanes[index].busy = Some(key);
        }
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broken_scene_layer_only_falls_back_when_visible() {
        let key = ArtKey::Bundled(6);
        let broken = || -> Result<RgbaImage> {
            Ok(image::load_from_memory(b"truncated image")?.into_rgba8())
        };
        assert!(visible_image(key, broken(), false).is_err());
        let placeholder = visible_image(key, broken(), true).unwrap();
        assert_eq!(placeholder.dimensions(), (1, 1));
        assert_eq!(placeholder.get_pixel(0, 0)[3], 0);
        let good = RgbaImage::from_pixel(2, 3, image::Rgba([1, 2, 3, 255]));
        assert_eq!(visible_image(key, Ok(good.clone()), true).unwrap(), good);
    }

    #[test]
    fn visible_first_and_no_stale_prefetch_after_a_jump() {
        let [a, b, c] = [3, 4, 5].map(ArtKey::Bundled);
        let mut cold = HashSet::new();
        assert_eq!(next_request(&[a], &[b], |_| true, &cold), Some((a, true)));
        assert_eq!(
            next_request(&[a], &[b], |k| *k != a, &cold),
            Some((b, false))
        );
        assert_eq!(next_request(&[c], &[], |_| true, &cold), Some((c, true)));
        cold.insert(b);
        assert_eq!(next_request(&[], &[b], |_| true, &cold), None);
        assert_eq!(next_request(&[b], &[], |_| true, &cold), Some((b, true)));
    }
}
