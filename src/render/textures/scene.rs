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
    Bundled(&'static [u8]),
    Original(Arc<Pack>),
}

impl Source {
    fn decode(&self, key: ArtKey) -> Result<RgbaImage> {
        match (self, key) {
            (Self::Bundled(bytes), ArtKey::Bundled(index)) => {
                if let Some(image) = super::hd_art::patch::image(index) {
                    return Ok(image.into_rgba8());
                }
                Ok(image::load_from_memory(bytes)?.into_rgba8())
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
    pub(super) uploaded: bool,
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
            uploaded: false,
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
        bytes: &[Option<&'static [u8]>],
        now: u64,
        paths: &[Option<&str>],
    ) -> Result<bool> {
        self.uploaded = false;
        if self.pack.as_ref().map(Arc::as_ptr) != pack.as_ref().map(Arc::as_ptr) {
            self.entries.retain(|k, _| matches!(k, ArtKey::Bundled(_)));
            self.pack.clone_from(pack);
            self.cold.clear();
        }
        ensure!(
            self.pack.is_some() || !active.iter().any(|k| matches!(k, ArtKey::Original(_))),
            "当前画面需要原版图片目录"
        );
        let mut relayout = false;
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
                            ensure!(
                                image.width().max(image.height())
                                    <= device.limits().max_texture_dimension_2d,
                                "原图超过此设备的纹理尺寸上限"
                            );
                            Ok(image)
                        });
                        match image {
                            Ok(image) => {
                                // G00 dimensions are learned on decode. Recompose before presenting.
                                relayout =
                                    matches!(key, ArtKey::Original(_)) && active.contains(&key);
                                if crate::dualscreen::attached() {
                                    match key {
                                        ArtKey::Original(k) => {
                                            if let Some(name) =
                                                self.pack.as_ref().and_then(|p| p.name_of(k))
                                            {
                                                super::cache_tint(&name, &image);
                                            }
                                        }
                                        ArtKey::Bundled(i) => {
                                            if let Some(&Some(path)) = paths.get(i) {
                                                super::cache_tint(super::art_key(path), &image);
                                            }
                                        }
                                    }
                                }
                                self.uploaded = true;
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
        Ok(ready && !relayout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
