//! Frame-local HD priorities. A prediction never reserves space ahead of a visible image.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const MAX_CACHE: u64 = 192 << 20;
const MIN_PREFETCH_BUDGET: u64 = 128 << 20;
const MAX_AHEAD: usize = 3;
const UPLOAD_BYTES: u32 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct HdKey {
    pub entry: usize,
    pub edge: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    pub key: HdKey,
    pub texture: usize,
    pub bytes: u64,
    pub decode: u64,
    pub ahead: bool,
    pub resident: bool,
}

impl Target {
    pub fn min_budget(&self) -> u64 {
        if self.ahead {
            self.decode.max(MIN_PREFETCH_BUDGET)
        } else {
            self.decode
        }
    }
}

pub(super) struct Plan {
    targets: Vec<Target>,
    budget: u64,
    reserved: u64,
    pinned: u64,
    ahead: usize,
}

impl Plan {
    pub fn new(budget: u64) -> Self {
        Self {
            targets: vec![],
            budget,
            reserved: 0,
            pinned: 0,
            ahead: 0,
        }
    }

    fn cache_limit(&self) -> u64 {
        MAX_CACHE.min(self.budget / 2)
    }

    // A transfer allocates its entire GPU destination up front. Decode scratch
    // is only needed for new images, never charge it for a resident texture.
    pub fn resident_limit(&self, next: Option<Target>) -> u64 {
        if self.budget < MIN_PREFETCH_BUDGET {
            return self.pinned;
        }
        match next {
            Some(t) => (self.cache_limit() - t.bytes).min(self.budget - t.decode),
            None => self.cache_limit(),
        }
    }

    // Called first in draw order, then in script order. Manifest aliases share one slot.
    pub fn add(&mut self, target: Target) {
        debug_assert!(target.ahead || self.ahead == 0);
        if self.targets.iter().any(|t| t.key == target.key)
            || (!target.resident && target.min_budget() > self.budget)
            || self.reserved + target.bytes > self.cache_limit()
            || (target.ahead
                && (self.ahead >= MAX_AHEAD
                    || self.budget < MIN_PREFETCH_BUDGET
                    || (!target.resident && self.reserved + target.decode > self.budget)))
        {
            return;
        }
        self.reserved += target.bytes;
        if !target.ahead && target.resident {
            self.pinned += target.bytes;
        }
        self.ahead += usize::from(target.ahead);
        self.targets.push(target);
    }

    pub fn rank(&self, key: HdKey) -> usize {
        self.targets
            .iter()
            .position(|t| t.key == key)
            .unwrap_or(usize::MAX)
    }

    pub fn visible(&self, key: HdKey) -> bool {
        self.targets.iter().any(|t| t.key == key && !t.ahead)
    }

    pub fn next(&self, skipping: bool, current: Option<HdKey>) -> Option<Target> {
        if skipping {
            return None;
        }
        // Promote a prediction already in progress when it becomes visible.
        // Reordering the visible layers alone should not restart a decode.
        let mut candidates = self
            .targets
            .iter()
            .filter(|t| !t.resident && self.pinned + t.decode <= self.budget);
        candidates
            .clone()
            .find(|t| !t.ahead && Some(t.key) == current)
            .or_else(|| candidates.next())
            .copied()
    }
}

// One job stays in flight until the worker acknowledges cancellation.
pub(super) struct Pending {
    pub key: HdKey,
    cancelled: Arc<AtomicBool>,
}

impl Pending {
    pub fn new(key: HdKey) -> Self {
        Self {
            key,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn token(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    pub fn update(&self, wanted: Option<HdKey>) {
        if wanted != Some(self.key) {
            self.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn accepts(&self, key: HdKey) -> bool {
        self.key == key && !self.cancelled.load(Ordering::Relaxed)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

// Queue::write_texture takes whole unpadded rows. The decoder caps edges at 4096.
pub(super) fn upload_rows(width: u32, remaining: u32) -> u32 {
    (UPLOAD_BYTES / (width * 4)).max(1).min(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(entry: usize, ahead: bool) -> Target {
        Target {
            key: HdKey { entry, edge: 2160 },
            texture: entry,
            bytes: 12 << 20,
            decode: 48 << 20,
            ahead,
            resident: false,
        }
    }

    #[test]
    fn script_order_deduplicates_aliases_and_caps_predictions() {
        let mut plan = Plan::new(256 << 20);
        plan.add(Target {
            resident: true,
            ..image(0, false)
        });
        plan.add(Target {
            texture: 42,
            ..image(0, true)
        });
        for i in 1..=5 {
            plan.add(image(i, true));
        }
        assert_eq!(plan.next(false, None).unwrap().texture, 1);
        assert_eq!(plan.rank(image(3, true).key), 3);
        assert_eq!(plan.rank(image(4, true).key), usize::MAX);
        assert!(plan.next(true, None).is_none());
    }

    #[test]
    fn visible_work_preempts_hidden_work_but_promotes_a_hit() {
        let mut plan = Plan::new(256 << 20);
        plan.add(image(0, false));
        plan.add(image(1, false));
        plan.add(image(2, true));
        assert_eq!(
            plan.next(false, Some(image(2, true).key)).unwrap().texture,
            0
        );
        let promoted = plan.next(false, Some(image(1, true).key)).unwrap();
        assert_eq!(promoted.texture, 1);
        assert!(!promoted.ahead);
    }

    #[test]
    fn only_relevant_requests_survive_frame_changes() {
        let key = image(2, true).key;
        let mut plan = Plan::new(256 << 20);
        plan.add(image(2, false));
        plan.add(image(3, false));
        for next in [
            Some(image(3, false).key),
            Some(HdKey { edge: 2880, ..key }),
            Plan::new(256 << 20).next(false, Some(key)).map(|t| t.key),
            plan.next(true, Some(key)).map(|t| t.key),
        ] {
            let job = Pending::new(key);
            let token = job.token();
            job.update(plan.next(false, Some(key)).map(|t| t.key));
            assert!(job.accepts(key));
            assert!(!token.load(Ordering::Relaxed));
            job.update(next);
            assert!(token.load(Ordering::Relaxed));
            // A -> B -> A must never revive an old result or a late error.
            job.update(Some(key));
            assert!(!job.accepts(key));
            assert!(Pending::new(key).accepts(key));
        }
        let job = Pending::new(key);
        let token = job.token();
        drop(job);
        assert!(token.load(Ordering::Relaxed));
    }

    #[test]
    fn low_memory_releases_idle_textures_and_keeps_displayed_pixels() {
        let mut plan = Plan::new(96 << 20);
        plan.add(Target {
            resident: true,
            decode: 300 << 20,
            ..image(0, false)
        });
        plan.add(image(1, true));
        assert!(plan.next(false, None).is_none());
        assert_eq!(plan.resident_limit(None), 12 << 20);
        let mut plan = Plan::new(96 << 20);
        plan.add(image(1, false));
        assert_eq!(plan.next(false, None).unwrap().texture, 1);
        let mut plan = Plan::new(0);
        plan.add(image(1, false));
        assert!(plan.next(false, None).is_none());
        assert_eq!(plan.resident_limit(None), 0);
    }

    #[test]
    fn decode_and_full_destination_must_fit_alongside_visible_images() {
        let mut plan = Plan::new(128 << 20);
        plan.add(Target {
            resident: true,
            ..image(0, false)
        });
        plan.add(Target {
            decode: 120 << 20,
            ..image(1, false)
        });
        plan.add(Target {
            decode: 120 << 20,
            ..image(2, true)
        });
        assert!(plan.next(false, None).is_none());
        plan.add(Target {
            decode: 100 << 20,
            ..image(3, true)
        });
        let next = plan.next(false, None);
        assert_eq!(next.unwrap().texture, 3);
        assert_eq!(plan.resident_limit(next), 28 << 20);
        let mut plan = Plan::new(448 << 20);
        for i in 0..4 {
            plan.add(Target {
                bytes: 64 << 20,
                resident: i < 2,
                ..image(i, false)
            });
        }
        assert_eq!(plan.rank(image(3, false).key), usize::MAX);
        assert_eq!(plan.resident_limit(plan.next(false, None)), 128 << 20);
    }

    #[test]
    fn upload_budget_includes_the_last_unaligned_rows() {
        for (w, h) in [(1, 1), (2160, 1215), (2017, 2880), (4096, 4096)] {
            let mut row = 0;
            while row < h {
                let n = upload_rows(w, h - row);
                assert!(n > 0 && n * w * 4 <= UPLOAD_BYTES);
                row += n;
            }
            assert_eq!(row, h);
        }
    }
}
