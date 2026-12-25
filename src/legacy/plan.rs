//! Turn a decoded [`crate::Snapshot`] into a side-effect-free import plan.
//!
//! Nothing here touches the filesystem; the caller prints the plan or applies it.

use crate::{Snapshot, slot::Slot};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

/// What to do when a target slot is already occupied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conflict {
    /// Keep the existing save and place the import in the next free slot.
    #[default]
    Append,
    /// Explicit CLI policy: skip an occupied position in the selected sequence.
    Skip,
}

/// Which original slots the user asked for.
#[derive(Debug, Clone, Default)]
pub enum Selection {
    /// Every slot the original provides.
    #[default]
    All,
    /// A single original slot number (`0000.sav` → `0`).
    One(u32),
    /// An inclusive range of original slot numbers.
    Range(u32, u32),
    /// A list of specific original slot numbers.
    Slots(BTreeSet<u32>),
}

impl Selection {
    pub fn includes(&self, index: u32) -> bool {
        match self {
            Self::All => true,
            Self::One(only) => *only == index,
            Self::Range(start, end) => (*start..=*end).contains(&index),
            Self::Slots(slots) => slots.contains(&index),
        }
    }

    /// Parse `"3"`, `"3-17"` or an empty string (meaning everything).
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }
        if let Some((start, end)) = text.split_once('-') {
            let start: u32 = start.trim().parse()?;
            let end: u32 = end.trim().parse()?;
            anyhow::ensure!(start <= end, "存档区间起点必须不大于终点");
            return Ok(Self::Range(start, end));
        }
        Ok(Self::One(text.parse()?))
    }
}

/// One original slot considered for import.
#[derive(Debug, Clone, Default)]
pub struct PlanSlot {
    /// Original file number (`0000.sav` → 0).
    pub source_index: u32,
    pub scene: String,
    pub line: u32,
    /// Remake node the bookmark resolves to.
    pub node_id: Option<String>,
    /// True when the bookmark stops one line short of the speaking node.
    pub line_adjusted: bool,
    pub day: Option<i32>,
    /// Verified source-local values, including zeros that override replay defaults.
    pub local_flags: BTreeMap<String, i32>,
    pub return_stack: Vec<usize>,
    /// Slot the remake will receive, once conflicts are resolved.
    pub target_slot: usize,
    /// Set when the slot cannot be imported.
    pub blocked: Option<String>,
}

impl PlanSlot {
    pub fn review_day(&self) -> Option<i32> {
        crate::slot::review_day(self.day?)
    }

    pub fn importable(&self) -> bool {
        self.selectable() && self.blocked.is_none() && self.target_slot > 0
    }

    /// Unreadable or unmapped rows cannot reserve a position.
    pub fn selectable(&self) -> bool {
        self.node_id.is_some()
    }

    pub fn restore_local_flags(&self, flags: &mut std::collections::HashMap<String, i32>) {
        for (name, value) in &self.local_flags {
            if *value == 0 {
                flags.remove(name);
            } else {
                flags.insert(name.clone(), *value);
            }
        }
    }
}

/// Account-wide progress the original carries.
#[derive(Debug, Clone, Default)]
pub struct PlanProgress {
    pub flags: BTreeMap<String, i32>,
    pub achievements: BTreeMap<u8, Option<i64>>,
    pub cg: Vec<String>,
    pub music: Vec<String>,
    pub read_nodes: BTreeSet<String>,
    /// Counters shown in the dry-run report.
    pub read_bits: usize,
    pub read_scenes: usize,
}

/// Everything one import would do.
#[derive(Debug, Clone, Default)]
pub struct ImportPlan {
    pub slots: Vec<PlanSlot>,
    pub progress: PlanProgress,
    /// Selected bookmarks for which no destination could be allocated.
    pub rejected: Vec<(u32, String)>,
    /// Variables the mapping table knows but cannot place.
    pub unresolved_variables: Vec<String>,
    /// Present when the original supplied no Steam statistics.
    pub achievements_without_time: bool,
}

impl ImportPlan {
    pub fn importable_slots(&self) -> impl Iterator<Item = &PlanSlot> {
        self.slots.iter().filter(|slot| slot.importable())
    }

    /// The plan is ordered by source file number. Pack checked, mapped rows into
    /// consecutive free positions, independently of the source numbering.
    pub fn allocate(
        &mut self,
        selected: &BTreeSet<usize>,
        conflict: Conflict,
        occupied: &BTreeSet<usize>,
    ) {
        self.rejected.clear();
        let mut positions = 1..=usize::MAX;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            slot.target_slot = 0;
            if !slot.selectable() {
                continue;
            }
            slot.blocked = None;
            if !selected.contains(&index) {
                continue;
            }
            let target = match conflict {
                Conflict::Append => positions.find(|id| !occupied.contains(id)),
                Conflict::Skip => positions.next(),
            };
            match target {
                Some(id) if conflict == Conflict::Skip && occupied.contains(&id) => {
                    slot.blocked = Some(format!("重制版档位 {id:02} 已有存档"));
                }
                Some(id) => slot.target_slot = id,
                None => {
                    let reason = "无法分配存档位".to_owned();
                    self.rejected.push((slot.source_index, reason.clone()));
                    slot.blocked = Some(reason);
                }
            }
        }
    }
}

/// Build a plan from a decoded snapshot.
///
/// `occupied` is the set of remake slots that already hold a save.
pub fn build(
    snapshot: &Snapshot,
    selection: &Selection,
    conflict: Conflict,
    occupied: &BTreeSet<usize>,
) -> Result<ImportPlan> {
    let mut plan = ImportPlan {
        unresolved_variables: crate::tables::unresolved_variables()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        achievements_without_time: snapshot.steam.is_none(),
        ..Default::default()
    };

    plan.progress.flags = snapshot.story_flags()?;
    plan.progress.cg = snapshot.unlocked_cg();
    plan.progress.music = snapshot.heard_themes();
    if let Some(read) = &snapshot.read_flags {
        plan.progress.read_scenes = read.scene_count();
        plan.progress.read_bits = read.read_bit_count();
    }

    // Achievements: the original `g[]` bits decide what is unlocked; Steam
    // supplies the moment. Absent statistics stay `None` rather than "now".
    let (bits, _) = crate::global::achievement_bits(&snapshot.global)?;
    for id in bits {
        let time = snapshot.steam.as_ref().and_then(|stats| stats.millis(id));
        plan.progress.achievements.insert(id, time);
    }

    // Read flags: expand each set bit into the node it belongs to.
    if let Some(read) = &snapshot.read_flags {
        for (scene, bits) in &read.scenes {
            for (byte_index, byte) in bits.iter().enumerate() {
                for bit in 0..8 {
                    if byte >> bit & 1 == 0 {
                        continue;
                    }
                    let line = (byte_index * 8 + bit) as u32;
                    if let Some(node) = crate::tables::node_id(scene, line) {
                        plan.progress.read_nodes.insert(node.to_string());
                    }
                }
            }
        }
    }

    plan.slots = snapshot
        .slots
        .iter()
        .filter(|(index, _)| selection.includes(*index))
        .map(|(index, decoded)| plan_slot(*index, decoded))
        .collect();
    plan.slots.extend(
        snapshot
            .unreadable_slots
            .iter()
            .filter(|(index, _)| selection.includes(*index))
            .map(|(index, reason)| PlanSlot {
                source_index: *index,
                blocked: Some(reason.clone()),
                ..Default::default()
            }),
    );
    plan.slots.sort_by_key(|slot| slot.source_index);

    let selected = (0..plan.slots.len()).collect();
    plan.allocate(&selected, conflict, occupied);
    Ok(plan)
}

fn plan_slot(index: u32, decoded: &Slot) -> PlanSlot {
    let mut slot = PlanSlot {
        source_index: index,
        scene: decoded.scene.clone(),
        line: decoded.line,
        node_id: None,
        line_adjusted: false,
        day: decoded.day(),
        return_stack: decoded.return_stack.clone(),
        local_flags: BTreeMap::new(),
        target_slot: 0,
        blocked: None,
    };

    match crate::tables::local_flags(&decoded.local) {
        Ok(flags) => slot.local_flags = flags,
        Err(error) => {
            slot.blocked = Some(error.to_string());
            return slot;
        }
    }

    match crate::tables::node_id(&decoded.scene, decoded.line) {
        Some(node) => slot.node_id = Some(node.to_string()),
        None => match crate::tables::node_id_on_next_line(&decoded.scene, decoded.line) {
            Some(node) => {
                slot.node_id = Some(node.to_string());
                slot.line_adjusted = true;
            }
            None => {
                slot.blocked = Some(format!(
                    "{}:{} 在原版演出数据中找不到对应节点",
                    decoded.scene, decoded.line
                ));
                return slot;
            }
        },
    }

    slot
}
