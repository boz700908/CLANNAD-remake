//! End-to-end pipeline: explicitly supplied current saves to a temporary profile.
//! See support for prerequisites; explicit runs fail if their inputs are missing.

mod support;

use clannad_legacy::apply::{self, Mode};
use clannad_legacy::manifest::Manifest;
use clannad_legacy::plan::{self, Conflict, ImportPlan, Selection};
use std::path::{Path, PathBuf};

fn tempdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "clannad-e2e-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[ignore = "requires CLANNAD_LEGACY_SAVES and its matching original installation"]
fn legacy38_real_install_yields_a_complete_plan() {
    let snapshot = support::snapshot();
    let plan = plan::build(
        &snapshot,
        &Selection::All,
        Conflict::Skip,
        &std::collections::BTreeSet::new(),
    )
    .expect("plan");

    assert_eq!(plan.slots.len(), snapshot.slots.len());
    assert!(plan.importable_slots().next().is_some(), "no current bookmark can be imported");
    assert!(
        plan.slots.iter().all(|slot| slot.importable() || slot.blocked.is_some()),
        "every slot must either import or explain why not"
    );

    // Only mapped bookmarks consume positions in the new archive.
    for (index, slot) in plan.importable_slots().enumerate() {
        assert_eq!(slot.target_slot, index + 1);
    }

    // Account-wide progress comes through.
    assert_eq!(plan.progress.flags, snapshot.story_flags().unwrap());
    assert_eq!(plan.progress.cg, snapshot.unlocked_cg());
    assert_eq!(plan.progress.music, snapshot.heard_themes());
    if let Some(read) = &snapshot.read_flags {
        assert_eq!(plan.progress.read_bits, read.read_bit_count());
        assert_eq!(plan.progress.read_scenes, read.scene_count());
    }

    // Without Steam statistics no achievement may claim a timestamp.
    if snapshot.steam.is_none() {
        assert!(plan.achievements_without_time);
        assert!(plan.progress.achievements.values().all(Option::is_none));
    } else {
        assert!(!plan.achievements_without_time);
        for (&id, time) in &plan.progress.achievements {
            assert_eq!(*time, snapshot.steam.as_ref().unwrap().millis(id));
        }
    }
}

#[test]
#[ignore = "requires CLANNAD_LEGACY_SAVES and its matching original installation"]
fn legacy39_real_install_applies_idempotently_and_writes_a_manifest() {
    let snapshot = support::snapshot();
    let dir = tempdir("apply");
    let plan = plan::build(
        &snapshot,
        &Selection::All,
        Conflict::Skip,
        &apply::occupied_slots(&dir),
    )
    .expect("plan");

    let applied = apply::apply_progress(&plan, &dir).expect("first apply");
    let first: std::collections::BTreeMap<String, Vec<u8>> = files(&dir);
    apply::apply_progress(&plan, &dir).expect("second apply");
    let second = files(&dir);
    assert_eq!(first, second, "re-import must be byte identical");

    apply::write_manifest(&plan, &applied, &dir, "savedata_zh", None, "epoch:0").expect("manifest");
    let manifest = Manifest::load(&dir).expect("manifest readable");
    assert!(manifest.slots.is_empty());
    assert_eq!(manifest.progress.flags, plan.progress.flags.len());
    assert_eq!(manifest.progress.achievements, plan.progress.achievements.len());
    assert_eq!(manifest.progress.cg, plan.progress.cg.len());
    assert_eq!(manifest.progress.music, plan.progress.music.len());
    assert_eq!(manifest.progress.read_nodes, plan.progress.read_nodes.len());

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires CLANNAD_LEGACY_SAVES and its matching original installation"]
fn legacy40_selection_and_conflict_hold_on_the_real_install() {
    let snapshot = support::snapshot();
    let all = plan::build(&snapshot, &Selection::All, Conflict::Append, &Default::default()).unwrap();
    let ids: Vec<_> = all.importable_slots().map(|slot| slot.source_index).collect();
    assert!(!ids.is_empty(), "no current bookmark can be imported");
    let dir = tempdir("select");
    // Occupy the destination of the first currently importable original slot.
    std::fs::write(dir.join("slot-1.json"), b"{}").unwrap();
    let occupied = apply::occupied_slots(&dir);
    assert!(occupied.contains(&1));

    let one = plan::build(&snapshot, &Selection::One(ids[0]), Conflict::Skip, &occupied).unwrap();
    assert_eq!(one.slots.len(), 1);
    assert!(!one.slots[0].importable(), "skip must refuse the taken slot");

    let append = plan::build(&snapshot, &Selection::One(ids[0]), Conflict::Append, &occupied).unwrap();
    assert_eq!(append.slots[0].target_slot, 2);

    let selected = ids.iter().take(5).copied().collect();
    let range = plan::build(&snapshot, &Selection::Slots(selected), Conflict::Append, &occupied).unwrap();
    assert_eq!(range.slots.len(), ids.len().min(5));
    let targets: Vec<usize> = range.importable_slots().map(|slot| slot.target_slot).collect();
    assert_eq!(
        targets,
        (2..2 + range.slots.len()).collect::<Vec<_>>(),
        "append must fill forward without collisions"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy41_mode_default_is_dry_run() {
    // Guards the safety default: nothing writes unless --apply is passed.
    assert_eq!(Mode::default(), Mode::DryRun);
}

#[test]
#[ignore = "requires CLANNAD_LEGACY_SAVES and its matching original installation"]
fn legacy42_plan_report_text_mentions_every_slot() {
    let snapshot = support::snapshot();
    let plan: ImportPlan = plan::build(
        &snapshot,
        &Selection::All,
        Conflict::Skip,
        &std::collections::BTreeSet::new(),
    )
    .unwrap();
    let text = apply::describe(&plan);
    assert!(text.contains("存档位"));
    for slot in plan.importable_slots() {
        assert!(
            text.contains(&format!("{:04}", slot.source_index)),
            "report must list slot {:04}",
            slot.source_index
        );
    }
}

fn files(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                out.insert(name.to_string(), std::fs::read(&path).unwrap_or_default());
            }
        }
    }
    out
}
