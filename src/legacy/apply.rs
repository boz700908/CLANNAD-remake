//! Write a resolved plan into a remake save directory.
//!
//! This is the only module that writes. It never touches the original
//! installation: every path here is under the remake's own save directory.

use crate::manifest::{Manifest, ProgressRecord, SkipRecord, SlotRecord, SourceInfo};
use crate::plan::ImportPlan;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Remake story progress, mirroring `clannad_remake::profile::Progress`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ProgressFile {
    pub flags: BTreeMap<String, i32>,
}

/// Remake achievement records, mirroring the UI's `Records`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct AchievementFile {
    pub unlocked: BTreeMap<u8, Option<i64>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReadProgressFile {
    #[serde(default)]
    pub nodes: BTreeSet<String>,
}

/// Outcome of an applied import.
#[derive(Debug, Clone, Default)]
pub struct Applied {
    pub slots: Vec<usize>,
    pub flags: usize,
    pub achievements: usize,
    pub cg: usize,
    pub music: usize,
    pub read_nodes: usize,
    pub skipped: Vec<(u32, String)>,
    pub backup: Option<PathBuf>,
}

/// Whether a dry run or a real write was requested.
///
/// `DryRun` is the default so no call site can write by accident.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    DryRun,
    Apply,
}

/// Merge the plan's account-wide progress into `save_dir`.
///
/// * story flags keep the larger value, matching `Progress::import_legacy`
/// * achievements are written directly with their original timestamp
/// * CG and music markers are created only when missing
/// * read progress is unioned
pub fn apply_progress(plan: &ImportPlan, save_dir: &Path) -> Result<Applied> {
    std::fs::create_dir_all(save_dir)
        .with_context(|| format!("无法创建 {}", save_dir.display()))?;

    // Validate existing records before changing any of them.
    let progress_path = save_dir.join("story-progress.json");
    let achievements_path = save_dir.join("achievements.json");
    let music_path = save_dir.join("heard-music.json");
    let read_path = save_dir.join("read-progress.json");
    let mut progress: ProgressFile = read_json(&progress_path)?.unwrap_or_default();
    let mut achievements: AchievementFile = read_json(&achievements_path)?.unwrap_or_default();
    let mut heard: BTreeSet<String> = read_json(&music_path)?.unwrap_or_default();
    let mut read: ReadProgressFile = read_json(&read_path)?.unwrap_or_default();

    // A spent light is not missing progress. Keep the local balance and
    // its paired story flags together until that route returns the light.
    let spent = progress.flags.get("@風子のために光を使った") == Some(&1)
        && progress.flags.get("@風子の光を取り戻した") != Some(&1);
    for (name, value) in &plan.progress.flags {
        if spent
            && matches!(
                name.as_str(),
                "@光" | "@風子のために光を使った" | "@風子の光を取り戻した"
            )
        {
            continue;
        }
        let entry = progress.flags.entry(name.clone()).or_insert(0);
        if *value > *entry {
            *entry = *value;
        }
    }

    // Achievements: direct write, never through the unlock queue, so the stored
    // time is the original one (or `None`) instead of the import moment.
    for (id, time) in &plan.progress.achievements {
        let slot = achievements.unlocked.entry(*id).or_insert(*time);
        // An earlier import without Steam statistics stored `None`. A later one
        // that does have the statistics must still be able to supply the moment,
        // otherwise the first attempt would poison every retry.
        if slot.is_none() && time.is_some() {
            *slot = *time;
        }
    }

    // Music.
    heard.extend(plan.progress.music.iter().cloned());

    // Read progress.
    read.nodes.extend(plan.progress.read_nodes.iter().cloned());
    // Prepare every write before publishing anything. The batch keeps old files
    // on the same filesystem, so rollback uses rename and needs no extra space.
    let mut batch = crate::transaction::Batch::new(save_dir)?;
    batch.stage(progress_path, &serde_json::to_vec_pretty(&progress)?)?;
    batch.stage(
        achievements_path,
        &serde_json::to_vec_pretty(&achievements)?,
    )?;
    batch.stage(music_path, &serde_json::to_vec_pretty(&heard)?)?;
    batch.stage(read_path, &serde_json::to_vec_pretty(&read)?)?;
    let cg_dir = save_dir.join("seen-cg");
    if !plan.progress.cg.is_empty() {
        std::fs::create_dir_all(&cg_dir)?;
    }
    for name in &plan.progress.cg {
        ensure!(
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "无效的 CG 资源名：{name}"
        );
        let marker = cg_dir.join(name);
        if !marker.exists() {
            batch.stage(marker, &[])?;
        }
    }
    batch.commit()?;

    Ok(Applied {
        flags: progress.flags.len(),
        achievements: achievements.unlocked.len(),
        cg: plan.progress.cg.len(),
        music: heard.len(),
        read_nodes: read.nodes.len(),
        ..Default::default()
    })
}

/// Occupied remake manual slots.
pub fn occupied_slots(save_dir: &Path) -> BTreeSet<usize> {
    // Count directory entries, including broken symlinks. Only canonical manual
    // filenames reserve a position. Slot zero is the separate quick save.
    std::fs::read_dir(save_dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            let digits = name
                .to_str()?
                .strip_prefix("slot-")?
                .strip_suffix(".json")?;
            if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse::<usize>().ok()
        })
        .collect()
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .with_context(|| format!("无法解析 {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("无法读取 {}", path.display())),
    }
}

/// Write the manifest describing what was imported.
pub fn write_manifest(
    plan: &ImportPlan,
    applied: &Applied,
    save_dir: &Path,
    save_root: &str,
    steam_stats: Option<&str>,
    stamp: &str,
) -> Result<()> {
    let written: BTreeSet<_> = applied.slots.iter().copied().collect();
    let manifest = Manifest {
        version: 1,
        imported_at: stamp.to_string(),
        source: SourceInfo {
            layout: "siglus".to_string(),
            save_dir: save_root.to_string(),
            steam_stats: steam_stats.map(str::to_owned),
        },
        slots: plan
            .importable_slots()
            .filter(|slot| written.contains(&slot.target_slot))
            .map(|slot| SlotRecord {
                slot: slot.target_slot,
                source_index: slot.source_index,
                node_id: slot.node_id.clone().unwrap_or_default(),
                day: slot.day,
            })
            .collect(),
        progress: ProgressRecord {
            flags: plan.progress.flags.len(),
            achievements: plan.progress.achievements.len(),
            cg: plan.progress.cg.len(),
            music: plan.progress.music.len(),
            read_nodes: plan.progress.read_nodes.len(),
        },
        skipped: plan
            .slots
            .iter()
            .filter(|slot| !slot.importable())
            .map(|slot| SkipRecord {
                source_index: slot.source_index,
                reason: slot.blocked.clone().unwrap_or_default(),
            })
            .chain(
                applied
                    .skipped
                    .iter()
                    .map(|(source_index, reason)| SkipRecord {
                        source_index: *source_index,
                        reason: reason.clone(),
                    }),
            )
            .collect(),
    };
    manifest.save(save_dir)
}

/// Sanity check used by tests and the CLI before writing anything.
pub fn ensure_unique_targets(plan: &ImportPlan) -> Result<()> {
    let mut targets = BTreeSet::new();
    for slot in plan.importable_slots() {
        ensure!(
            targets.insert(slot.target_slot),
            "重复的目标档位 {}",
            slot.target_slot
        );
    }
    Ok(())
}

/// Snapshot helper: the achievement ids the original actually unlocked.
pub fn unlocked_ids(plan: &ImportPlan) -> Vec<u8> {
    plan.progress.achievements.keys().copied().collect()
}

/// Debug aid for the CLI report.
pub fn describe(plan: &ImportPlan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "存档位：可导入 {} / 共 {}\n",
        plan.importable_slots().count(),
        plan.slots.len()
    ));
    out.push_str(&format!(
        "全局旗标 {}、成就 {}、CG {}、音乐 {}、已读节点 {}\n",
        plan.progress.flags.len(),
        plan.progress.achievements.len(),
        plan.progress.cg.len(),
        plan.progress.music.len(),
        plan.progress.read_nodes.len()
    ));
    for slot in &plan.slots {
        let state = match (&slot.node_id, &slot.blocked) {
            (_, Some(reason)) => format!("{:04} 跳过：{reason}", slot.source_index),
            (Some(node), None) => format!(
                "{:04} -> 存档位 {:3}  {}  {}",
                slot.source_index,
                slot.target_slot,
                node,
                if slot.line_adjusted { "(行+1)" } else { "" }
            ),
            (None, None) => format!("{:04} -> 未知", slot.source_index),
        };
        out.push_str(&format!("  {state}\n"));
    }
    out
}

/// Why an achievement kept no timestamp, for the report.
pub fn achievement_note(plan: &ImportPlan) -> Option<&'static str> {
    plan.achievements_without_time
        .then_some("未提供 Steam 统计，成就以“已从旧进度补记”记录，不含原始时间")
}

/// Remake-side helper used by tests: the CG names present in a directory.
pub fn cg_markers(save_dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(save_dir.join("seen-cg")) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                out.insert(name.to_string());
            }
        }
    }
    out
}

/// A one-step undo lives only while the completion page is open. Keep the
/// affected files, never an entire profile or a source directory.
pub struct Undo {
    root: PathBuf,
    previous: BTreeMap<PathBuf, Option<Vec<u8>>>,
    installed: BTreeMap<PathBuf, Vec<u8>>,
}

impl Undo {
    pub fn capture(root: &Path, plan: &ImportPlan) -> Result<Self> {
        let mut previous = BTreeMap::new();
        for name in [
            "story-progress.json",
            "achievements.json",
            "heard-music.json",
            "read-progress.json",
            crate::manifest::FILE_NAME,
        ] {
            let path = root.join(name);
            let bytes = if path.try_exists()? {
                Some(crate::lzss::read_file(&path, 16 << 20)?)
            } else {
                None
            };
            previous.insert(path, bytes);
        }
        for id in &plan.progress.cg {
            ensure!(
                id.bytes().all(|n| n.is_ascii_alphanumeric() || n == b'_'),
                "无效的 CG 编号"
            );
            let path = root.join("seen-cg").join(id);
            if !path.try_exists()? {
                previous.insert(path, None);
            }
        }
        Ok(Self {
            root: root.into(),
            previous,
            installed: Default::default(),
        })
    }

    pub fn finish(&mut self, applied: &Applied) -> Result<()> {
        for n in &applied.slots {
            self.previous
                .insert(self.root.join(format!("slot-{n}.json")), None);
        }
        for (path, before) in &self.previous {
            if path.try_exists()? {
                let bytes = crate::lzss::read_file(path, 16 << 20)?;
                if before.as_ref() != Some(&bytes) {
                    self.installed.insert(path.clone(), bytes);
                }
            }
        }
        Ok(())
    }

    pub fn restore(&self) -> Result<()> {
        let mut batch = crate::transaction::Batch::new(&self.root)?;
        for (path, bytes) in &self.installed {
            ensure!(
                crate::lzss::read_file(path, 16 << 20)? == *bytes,
                "存档已被其他操作更改，已取消撤销"
            );
            if let Some(data) = &self.previous[path] {
                batch.stage(path.clone(), data)?;
            } else {
                batch.remove(path.clone());
            }
        }
        batch.commit()
    }
}
