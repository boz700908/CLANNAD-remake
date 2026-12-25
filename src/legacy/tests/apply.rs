//! Write-side tests: idempotence, conflicts, backups and manifest contents.
//!
//! Everything happens inside a temporary directory; no installation is needed.

use clannad_legacy::apply::{self, AchievementFile, ProgressFile, ReadProgressFile};
use clannad_legacy::plan::{self, Conflict, ImportPlan, Selection};
use clannad_legacy::slot::Slot;
use clannad_legacy::{Snapshot, Source};
use std::collections::BTreeSet;

fn snapshot(slots: Vec<(u32, Slot)>) -> Snapshot {
    Snapshot {
        source: Source {
            root: Default::default(),
            save_dir: Default::default(),
            mask: [0u8; 256],
        },
        global: clannad_legacy::global::Global {
            g: vec![0; 2000],
            cg: vec![0; 1000],
            bgm: vec![0; 51],
            names: Vec::new(),
        },
        slots,
        unreadable_slots: Vec::new(),
        read_flags: None,
        cg_entries: Vec::new(),
        steam: None,
    }
}

fn slot(scene: &str, line: u32) -> Slot {
    let mut local = vec![0i32; 2000];
    local[1109] = 4;
    local[1110] = 15;
    Slot {
        scene: scene.to_string(),
        line,
        local,
        return_stack: vec![],
    }
}

fn tempdir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "clannad-apply-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn planned(progress: clannad_legacy::plan::PlanProgress) -> ImportPlan {
    ImportPlan {
        slots: vec![clannad_legacy::plan::PlanSlot {
            source_index: 0,
            scene: "seen3415".into(),
            line: 130,
            node_id: Some("chapter2.ryou.02002430".into()),
            line_adjusted: false,
            day: Some(415),
            local_flags: Default::default(),
            return_stack: vec![],
            target_slot: 1,
            blocked: None,
        }],
        progress,
        rejected: Vec::new(),
        unresolved_variables: Vec::new(),
        achievements_without_time: false,
    }
}

#[test]
fn legacy28_progress_keeps_the_larger_flag_value() {
    let dir = tempdir("flags");
    // Remake already reached 9 lights; the original has 8.
    std::fs::write(
        dir.join("story-progress.json"),
        br#"{"flags":{"@\u5149":9,"@\u6e1a\u30b7\u30ca\u30ea\u30aa\u3092\u30af\u30ea\u30a2\u3057\u305f":1}}"#,
    )
    .unwrap();

    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.flags.insert("@光".into(), 8);
    progress.flags.insert("@ラップ回数".into(), 3);
    let applied = apply::apply_progress(&planned(progress), &dir).unwrap();
    assert_eq!(applied.flags, 3);

    let stored: ProgressFile =
        serde_json::from_slice(&std::fs::read(dir.join("story-progress.json")).unwrap()).unwrap();
    assert_eq!(stored.flags["@光"], 9, "existing higher value must win");
    assert_eq!(stored.flags["@ラップ回数"], 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy29_achievements_keep_original_timestamps_and_never_use_now() {
    let dir = tempdir("ach");
    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.achievements.insert(1, Some(1_688_456_154_000));
    progress.achievements.insert(3, None);

    apply::apply_progress(&planned(progress), &dir).unwrap();
    let stored: AchievementFile =
        serde_json::from_slice(&std::fs::read(dir.join("achievements.json")).unwrap()).unwrap();
    assert_eq!(stored.unlocked[&1], Some(1_688_456_154_000));
    assert_eq!(
        stored.unlocked[&3], None,
        "no Steam data means no timestamp"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy30_achievements_keep_earlier_times_and_upgrade_missing_ones() {
    let dir = tempdir("ach-keep");
    std::fs::write(
        dir.join("achievements.json"),
        br#"{"unlocked":{"1":111000,"3":null}}"#,
    )
    .unwrap();

    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.achievements.insert(1, Some(999_000));
    progress.achievements.insert(3, Some(500_000));
    progress.achievements.insert(5, Some(700_000));
    apply::apply_progress(&planned(progress), &dir).unwrap();

    let stored: AchievementFile =
        serde_json::from_slice(&std::fs::read(dir.join("achievements.json")).unwrap()).unwrap();
    assert_eq!(stored.unlocked[&1], Some(111_000), "existing time wins");
    // A first import without Steam statistics stores `None`; a later import that
    // does carry them must be able to fill the moment in, or one early attempt
    // would poison every retry.
    assert_eq!(stored.unlocked[&3], Some(500_000), "null is upgraded");
    assert_eq!(stored.unlocked[&5], Some(700_000), "missing id is added");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy31_cg_and_music_and_read_progress_import_by_union() {
    let dir = tempdir("union");
    std::fs::write(dir.join("heard-music.json"), br#"["town"]"#).unwrap();
    std::fs::write(
        dir.join("read-progress.json"),
        br#"{"nodes":["hill.question"]}"#,
    )
    .unwrap();

    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.cg = vec!["FGNG01A".into(), "BG029C".into()];
    progress.music = vec!["town".into(), "nagisa".into()];
    progress.read_nodes = ["hill.question".to_string(), "chapter1.01100".to_string()]
        .into_iter()
        .collect();
    let applied = apply::apply_progress(&planned(progress), &dir).unwrap();

    assert_eq!(applied.cg, 2);
    assert_eq!(apply::cg_markers(&dir).len(), 2);
    assert!(dir.join("seen-cg/FGNG01A").is_file());

    let heard: Vec<String> =
        serde_json::from_slice(&std::fs::read(dir.join("heard-music.json")).unwrap()).unwrap();
    assert_eq!(heard, vec!["nagisa".to_string(), "town".to_string()]);

    let read: ReadProgressFile =
        serde_json::from_slice(&std::fs::read(dir.join("read-progress.json")).unwrap()).unwrap();
    assert_eq!(read.nodes.len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy32_reapplying_the_same_plan_changes_nothing() {
    let dir = tempdir("idempotent");
    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.flags.insert("@光".into(), 8);
    progress.achievements.insert(1, Some(1_688_456_154_000));
    progress.cg = vec!["FGNG01A".into()];
    progress.music = vec!["town".into()];
    progress.read_nodes = ["hill.question".to_string()].into_iter().collect();

    let plan = planned(progress);
    apply::apply_progress(&plan, &dir).unwrap();
    let first: Vec<Vec<u8>> = [
        "story-progress.json",
        "achievements.json",
        "heard-music.json",
        "read-progress.json",
    ]
    .iter()
    .map(|name| std::fs::read(dir.join(name)).unwrap())
    .collect();

    apply::apply_progress(&plan, &dir).unwrap();
    let second: Vec<Vec<u8>> = [
        "story-progress.json",
        "achievements.json",
        "heard-music.json",
        "read-progress.json",
    ]
    .iter()
    .map(|name| std::fs::read(dir.join(name)).unwrap())
    .collect();
    assert_eq!(first, second, "second import must be byte-identical");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy33_manifest_lists_slots_progress_and_skips() {
    let dir = tempdir("manifest");
    let mut plan = planned(Default::default());
    plan.slots.push(clannad_legacy::plan::PlanSlot {
        source_index: 9,
        scene: "seen0414".into(),
        line: 10,
        node_id: None,
        line_adjusted: false,
        day: None,
        local_flags: Default::default(),
        return_stack: vec![],
        target_slot: 0,
        blocked: Some("找不到对应节点".into()),
    });

    let applied = apply::Applied {
        slots: vec![1],
        ..Default::default()
    };
    apply::write_manifest(
        &plan,
        &applied,
        &dir,
        "savedata_zh",
        Some("stats.bin"),
        "2026-12-07T17:00:00+08:00",
    )
    .unwrap();
    let manifest = clannad_legacy::manifest::Manifest::load(&dir).expect("manifest");
    assert_eq!(manifest.slots.len(), 1);
    assert_eq!(manifest.slots[0].slot, 1);
    assert_eq!(manifest.slots[0].source_index, 0);
    assert_eq!(manifest.skipped.len(), 1);
    assert_eq!(manifest.skipped[0].source_index, 9);
    assert_eq!(manifest.source.steam_stats.as_deref(), Some("stats.bin"));
    assert!(manifest.imported_slots().contains(&1));
    assert!(clannad_legacy::manifest::Manifest::covers(&dir, 1));
    assert!(!clannad_legacy::manifest::Manifest::covers(&dir, 2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy34_manifest_is_optional_for_plain_saves() {
    let dir = tempdir("no-manifest");
    assert!(clannad_legacy::manifest::Manifest::load(&dir).is_none());
    assert!(!clannad_legacy::manifest::Manifest::covers(&dir, 1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy35_large_import_requires_distinct_positions() {
    let mut plan = planned(Default::default());
    plan.slots = (0..120)
        .map(|index| clannad_legacy::plan::PlanSlot {
            source_index: index,
            scene: "seen3415".into(),
            line: 130,
            node_id: Some("chapter2.ryou.02002430".into()),
            line_adjusted: false,
            day: None,
            local_flags: Default::default(),
            return_stack: vec![],
            target_slot: index as usize + 1,
            blocked: None,
        })
        .collect();
    assert!(apply::ensure_unique_targets(&plan).is_ok());
    plan.slots[119].target_slot = 81;
    assert!(apply::ensure_unique_targets(&plan).is_err());
}

#[test]
fn legacy36_occupied_slots_reflect_the_directory() {
    let dir = tempdir("occupied");
    std::fs::write(dir.join("slot-1.json"), b"{}").unwrap();
    std::fs::write(dir.join("slot-80.json"), b"{}").unwrap();
    for file in [
        "slot-81.json",
        "slot-10000.json",
        "slot-0.json",
        "slot-03.json",
        "slot-+4.json",
        "slot-2.json.tmp",
        "slot-.json",
    ] {
        std::fs::write(dir.join(file), b"{}").unwrap();
    }
    let occupied = apply::occupied_slots(&dir);
    assert_eq!(occupied, BTreeSet::from([1, 80, 81, 10000]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy37_plan_conflict_against_real_directory() {
    let dir = tempdir("conflict");
    std::fs::write(dir.join("slot-1.json"), b"{}").unwrap();
    let snap = snapshot(vec![(0, slot("seen3415", 130))]);
    let occupied = apply::occupied_slots(&dir);
    let plan = plan::build(&snap, &Selection::All, Conflict::Skip, &occupied).unwrap();
    assert!(!plan.slots[0].importable());
    let plan = plan::build(&snap, &Selection::All, Conflict::Append, &occupied).unwrap();
    assert_eq!(plan.slots[0].target_slot, 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_cg_write_preserves_all_existing_progress_and_retry_succeeds() {
    let dir = tempdir("failed-cg");
    let originals = [
        ("story-progress.json", r#"{"flags":{"@光":1}}"#),
        ("achievements.json", r#"{"unlocked":{"3":null}}"#),
        ("heard-music.json", r#"["town"]"#),
        ("read-progress.json", r#"{"nodes":["hill.question"]}"#),
    ];
    for (name, bytes) in originals {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    // A file in place of the CG directory used to fail after progress was written.
    std::fs::write(dir.join("seen-cg"), b"blocked").unwrap();
    let mut progress = clannad_legacy::plan::PlanProgress::default();
    progress.flags.insert("@光".into(), 9);
    progress.achievements.insert(1, None);
    progress.cg.push("FGNG01A".into());
    progress.music.push("nagisa".into());
    progress.read_nodes.insert("chapter1.01100".into());
    let plan = planned(progress);
    assert!(apply::apply_progress(&plan, &dir).is_err());
    for (name, bytes) in originals {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), bytes.as_bytes());
    }
    assert!(std::fs::read_dir(&dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".legacy-import-")
    }));

    std::fs::remove_file(dir.join("seen-cg")).unwrap();
    apply::apply_progress(&plan, &dir).unwrap();
    let stored: ProgressFile =
        serde_json::from_slice(&std::fs::read(dir.join("story-progress.json")).unwrap()).unwrap();
    assert_eq!(stored.flags["@光"], 9);
    assert!(dir.join("seen-cg/FGNG01A").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_preserves_spent_lights_and_protects_newer_files() {
    let dir = tempdir("undo");
    let old = serde_json::to_vec(&ProgressFile {
        flags: [("@光".into(), 3), ("@風子のために光を使った".into(), 1)].into(),
    })
    .unwrap();
    std::fs::write(dir.join("story-progress.json"), &old).unwrap();
    let incoming = planned(clannad_legacy::plan::PlanProgress {
        flags: [("@光".into(), 9), ("@風子の光を取り戻した".into(), 1)].into(),
        cg: vec!["FGNG01A".into()],
        ..Default::default()
    });
    let mut undo = apply::Undo::capture(&dir, &incoming).unwrap();
    let mut applied = apply::apply_progress(&incoming, &dir).unwrap();
    let current: ProgressFile =
        serde_json::from_slice(&std::fs::read(dir.join("story-progress.json")).unwrap()).unwrap();
    assert_eq!(current.flags["@光"], 3);
    assert!(!current.flags.contains_key("@風子の光を取り戻した"));
    let slot = dir.join("slot-3.json");
    std::fs::write(&slot, b"imported").unwrap();
    applied.slots.push(3);
    undo.finish(&applied).unwrap();
    std::fs::write(&slot, b"changed").unwrap();
    assert!(undo.restore().is_err());
    assert_eq!(std::fs::read(&slot).unwrap(), b"changed");
    std::fs::write(&slot, b"imported").unwrap();
    undo.restore().unwrap();
    assert_eq!(std::fs::read(dir.join("story-progress.json")).unwrap(), old);
    assert!(!dir.join("seen-cg/FGNG01A").exists());
    assert!(!dir.join("read-progress.json").exists());
    assert!(!slot.exists());
    std::fs::remove_dir_all(dir).unwrap();
}
