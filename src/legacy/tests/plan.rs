//! Plan-level tests: selection parsing, conflicts and skip reasons.
//!
//! These use synthetic snapshots so they never need an installation.

use clannad_legacy::plan::{self, Conflict, Selection};
use clannad_legacy::slot::Slot;
use clannad_legacy::{Snapshot, Source};
use std::collections::BTreeSet;

fn slot(scene: &str, line: u32) -> Slot {
    let mut local = vec![0i32; 2000];
    local[1109] = 4; // April
    local[1110] = 15;
    local[1111] = 2;
    Slot {
        scene: scene.to_string(),
        line,
        local,
        return_stack: vec![],
    }
}

fn snapshot(slots: Vec<(u32, Slot)>) -> Snapshot {
    Snapshot {
        source: Source {
            root: Default::default(),
            save_dir: Default::default(),
            mask: [0u8; 256],
        },
        // A real global carries 2000 flags, 1000 CG and 51 BGM entries.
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

#[test]
fn legacy20_selection_parses_all_single_and_range() {
    assert!(matches!(Selection::parse("").unwrap(), Selection::All));
    assert!(matches!(Selection::parse("all").unwrap(), Selection::All));
    assert!(matches!(Selection::parse("7").unwrap(), Selection::One(7)));
    assert!(matches!(
        Selection::parse("3-17").unwrap(),
        Selection::Range(3, 17)
    ));
    assert!(Selection::parse("9-3").is_err());
    assert!(Selection::parse("abc").is_err());

    let range = Selection::Range(3, 17);
    assert!(!range.includes(2));
    assert!(range.includes(3));
    assert!(range.includes(17));
    assert!(!range.includes(18));
    assert!(Selection::All.includes(9_999));
}

#[test]
fn legacy21_plan_maps_slots_and_marks_line_adjusted_bookmarks() {
    let snap = snapshot(vec![(0, slot("seen3415", 130)), (1, slot("seen3415", 320))]);
    let plan = plan::build(&snap, &Selection::All, Conflict::Skip, &BTreeSet::new()).unwrap();
    assert_eq!(plan.slots.len(), 2);

    let exact = &plan.slots[0];
    assert_eq!(exact.node_id.as_deref(), Some("chapter2.ryou.02002430"));
    assert!(!exact.line_adjusted);
    assert_eq!(exact.target_slot, 1);
    assert_eq!(exact.day, Some(415));

    let shifted = &plan.slots[1];
    assert!(shifted.line_adjusted, "line 320 must fall forward");
    assert_eq!(shifted.node_id.as_deref(), Some("chapter2.ryou.02003070"));
    assert_eq!(shifted.target_slot, 2);
}

#[test]
fn legacy22_selection_limits_which_slots_are_planned() {
    let snap = snapshot(vec![
        (0, slot("seen3415", 130)),
        (1, slot("seen3415", 320)),
        (2, slot("seen3415", 130)),
    ]);
    let only = plan::build(&snap, &Selection::One(1), Conflict::Skip, &BTreeSet::new()).unwrap();
    assert_eq!(only.slots.len(), 1);
    assert_eq!(only.slots[0].source_index, 1);
    assert_eq!(only.slots[0].target_slot, 1);

    let range = plan::build(
        &snap,
        &Selection::Range(0, 1),
        Conflict::Skip,
        &BTreeSet::new(),
    )
    .unwrap();
    assert_eq!(
        range
            .slots
            .iter()
            .map(|slot| slot.source_index)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
}

#[test]
fn legacy23_conflict_policies_skip_and_append() {
    let snap = snapshot(vec![(0, slot("seen3415", 130)), (1, slot("seen3415", 320))]);
    let occupied: BTreeSet<usize> = [1usize].into_iter().collect();

    let skip = plan::build(&snap, &Selection::All, Conflict::Skip, &occupied).unwrap();
    assert!(!skip.slots[0].importable());
    assert!(skip.slots[1].importable());
    assert_eq!(skip.slots[1].target_slot, 2);

    let append = plan::build(&snap, &Selection::All, Conflict::Append, &occupied).unwrap();
    assert_eq!(append.slots[0].target_slot, 2);
    assert_eq!(append.slots[1].target_slot, 3);
}

#[test]
fn legacy24_pack_sparse_files_in_source_order_skipping_occupied_positions() {
    let snap = snapshot(vec![
        (9999, slot("seen3415", 130)),
        (3, slot("seen3415", 130)),
        (120, slot("seen3415", 130)),
        (80, slot("seen3415", 130)),
    ]);
    let occupied = BTreeSet::from([1, 3, 4, 6, 81]);
    let plan = plan::build(&snap, &Selection::All, Conflict::default(), &occupied).unwrap();
    assert_eq!(
        plan.importable_slots()
            .map(|s| (s.source_index, s.target_slot))
            .collect::<Vec<_>>(),
        [(3, 2), (80, 5), (120, 7), (9999, 8)]
    );
    let occupied = (1..=80).collect();
    let plan = plan::build(&snap, &Selection::All, Conflict::Append, &occupied).unwrap();
    assert_eq!(
        plan.importable_slots()
            .map(|s| s.target_slot)
            .collect::<Vec<_>>(),
        [81, 82, 83, 84]
    );
    assert!(plan.rejected.is_empty());
}

#[test]
fn legacy25_unknown_bookmark_is_blocked_with_a_reason() {
    let mut snap = snapshot(vec![
        (0, slot("seen0000", 5)),
        (1, slot("seen3415", 319)),
        (3, slot("seen3415", 320)),
    ]);
    snap.unreadable_slots.push((2, "存档文件不完整".into()));
    let plan = plan::build(&snap, &Selection::All, Conflict::Append, &BTreeSet::new()).unwrap();
    for slot in &plan.slots[..3] {
        assert!(!slot.importable());
        assert!(slot.blocked.is_some());
        assert!(slot.node_id.is_none());
    }
    assert_eq!(plan.slots[2].blocked.as_deref(), Some("存档文件不完整"));
    assert_eq!(plan.slots[3].target_slot, 1);

    let only = Selection::Slots(BTreeSet::from([2, 3]));
    let plan = plan::build(&snap, &only, Conflict::Append, &BTreeSet::new()).unwrap();
    assert_eq!(
        plan.slots
            .iter()
            .map(|slot| slot.source_index)
            .collect::<Vec<_>>(),
        [2, 3]
    );
}

#[test]
fn legacy26_achievements_keep_original_time_or_stay_none() {
    let mut snap = snapshot(Vec::new());
    snap.global.g = vec![0; 2000];
    snap.global.g[101] = 1; // id 1
    snap.global.g[103] = 1; // id 3

    let plan = plan::build(&snap, &Selection::All, Conflict::Skip, &BTreeSet::new()).unwrap();
    assert!(plan.achievements_without_time);
    assert_eq!(plan.progress.achievements.get(&1), Some(&None));
    assert_eq!(plan.progress.achievements.get(&3), Some(&None));
    assert!(!plan.progress.achievements.contains_key(&2));
}

#[test]
fn legacy27_plan_is_pure_and_reports_unresolved_variables() {
    let snap = snapshot(vec![(0, slot("seen3415", 130))]);
    let plan = plan::build(&snap, &Selection::All, Conflict::Skip, &BTreeSet::new()).unwrap();
    assert!(
        plan.unresolved_variables
            .iter()
            .any(|name| name == "@智代コンボ高さ限界")
    );
    // Building twice yields the same answer: no hidden state.
    let again = plan::build(&snap, &Selection::All, Conflict::Skip, &BTreeSet::new()).unwrap();
    assert_eq!(
        plan.slots
            .iter()
            .map(|slot| slot.target_slot)
            .collect::<Vec<_>>(),
        again
            .slots
            .iter()
            .map(|slot| slot.target_slot)
            .collect::<Vec<_>>()
    );
}

#[test]
fn local_branch_flags_survive_planning_including_zero_overrides() {
    for value in [0, 1] {
        let mut source = slot("seen3505", 846);
        source.local[309] = value; // @杏とキスの練習をした
        let plan = plan::build(
            &snapshot(vec![(0, source)]),
            &Selection::All,
            Conflict::Append,
            &BTreeSet::new(),
        )
        .unwrap();
        let bookmark = &plan.slots[0];
        assert_eq!(bookmark.local_flags["@杏とキスの練習をした"], value);
        let mut replay_flags = std::collections::HashMap::from([
            ("@杏とキスの練習をした".to_string(), 1 - value),
            ("@光".to_string(), 8),
            ("@名前＿渚＿渚".to_string(), 1),
        ]);
        bookmark.restore_local_flags(&mut replay_flags);
        assert_eq!(
            replay_flags
                .get("@杏とキスの練習をした")
                .copied()
                .unwrap_or(0),
            value
        );
        assert_eq!(replay_flags["@光"], 8);
        assert_eq!(replay_flags["@名前＿渚＿渚"], 1);
    }
}

#[test]
fn deselecting_bookmarks_reuses_gaps_before_extending_the_list() {
    let source = snapshot(
        (0..80)
            .map(|index| (index, slot("seen3415", 130)))
            .collect(),
    );
    let occupied = BTreeSet::from([1]);
    let mut plan = plan::build(&source, &Selection::All, Conflict::Append, &occupied).unwrap();
    assert_eq!(plan.slots[79].target_slot, 81);
    assert!(plan.slots[0].importable());

    let mut selected = BTreeSet::from([0]);
    plan.allocate(&selected, Conflict::Append, &occupied);
    assert_eq!(plan.slots[0].target_slot, 2);
    assert!(plan.slots[0].importable());
    assert!(plan.slots[1..].iter().all(|slot| slot.target_slot == 0));

    selected.insert(1);
    plan.allocate(&selected, Conflict::Append, &occupied);
    assert_eq!(plan.slots[1].target_slot, 3);
    assert_eq!(plan.slots[0].target_slot, 2);
    selected.remove(&1);
    plan.allocate(&selected, Conflict::Append, &occupied);
    assert_eq!(plan.slots[0].target_slot, 2);
}

#[test]
fn malformed_local_arrays_cannot_be_selected() {
    let mut source = slot("seen3415", 130);
    source.local.clear();
    let plan = plan::build(
        &snapshot(vec![(0, source)]),
        &Selection::All,
        Conflict::Append,
        &BTreeSet::new(),
    )
    .unwrap();
    assert!(!plan.slots[0].selectable());
    assert!(
        plan.slots[0]
            .blocked
            .as_deref()
            .unwrap()
            .contains("缺少局部变量")
    );
}
