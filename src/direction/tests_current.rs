//! Current exported routes are the source of test paths. No retired script copy
//! or historical message count is required to cover the running game.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Default)]
struct Branch {
    messages: BTreeSet<String>,
    children: BTreeMap<usize, Branch>,
}

#[derive(Default)]
struct Coverage {
    messages: HashSet<String>,
    choices: usize,
    waits: usize,
    snapshots: usize,
    gates: usize,
    endings: usize,
}

fn inspect(
    d: &mut Director,
    verifier: &mut Director,
    cues: Vec<Cue>,
    coverage: &mut Coverage,
    required: &mut BTreeSet<String>,
) {
    for cue in cues {
        if let Cue::Message(id) = cue {
            let saved = d
                .take_message_snapshot(&id)
                .expect("message cue must carry its real stage");
            verifier
                .restore(saved.clone(), &id)
                .unwrap_or_else(|error| panic!("current message {id}: {error:#}"));
            assert_eq!(
                verifier.snapshot(),
                saved,
                "restore changed the live stage: {id}"
            );
            coverage.messages.insert(id.clone());
            required.remove(&id);
            coverage.snapshots += 1;
        }
    }
}

fn walk(
    mut d: Director,
    mut branch: Branch,
    cues: Vec<Cue>,
    verifier: &mut Director,
    coverage: &mut Coverage,
) {
    inspect(&mut d, verifier, cues, coverage, &mut branch.messages);
    for _ in 0..d.score.steps.len() * 2 {
        if branch.messages.is_empty() && branch.children.is_empty() {
            if matches!(d.gate, Gate::Finished | Gate::Choice) {
                coverage.endings += usize::from(d.gate == Gate::Finished);
                return;
            }
        }
        if let Some(id) = d.state.message.as_deref() {
            let saved = d.snapshot();
            verifier
                .restore(saved.clone(), id)
                .unwrap_or_else(|error| panic!("current gate {:?}, {id}: {error:#}", d.gate));
            assert_eq!(
                verifier.snapshot(),
                saved,
                "restore changed current gate at {id}"
            );
            coverage.gates += 1;
        }
        let cues = match d.gate {
            Gate::Message => d.advance(),
            Gate::Time { until_ms, .. } => {
                coverage.waits += 1;
                d.tick(until_ms.saturating_sub(d.now_ms))
            }
            Gate::Ready => d.pump(),
            Gate::Choice => {
                assert!(
                    branch.messages.is_empty(),
                    "route crossed another choice before reaching {:?}",
                    branch.messages
                );
                assert!(
                    !branch.children.is_empty(),
                    "route needs an undeclared choice at {:?}",
                    d.state.message
                );
                let before = d.snapshot();
                for (option, child) in branch.children {
                    let mut next = d.clone();
                    let cues = next.choose(option).unwrap();
                    coverage.choices += 1;
                    walk(next, child, cues, verifier, coverage);
                    assert_eq!(
                        d.snapshot(),
                        before,
                        "checking a branch mutated its sibling"
                    );
                }
                return;
            }
            Gate::Finished => panic!(
                "route finished before {:?}; {} choice branches remain",
                branch.messages,
                branch.children.len()
            ),
        };
        inspect(&mut d, verifier, cues, coverage, &mut branch.messages);
    }
    panic!(
        "current route exceeded its score bound at {:?}",
        d.state.message
    );
}

#[test]
fn current_score_all_declared_paths_restore_every_message_and_choice() {
    let base = Director::embedded().unwrap();
    type Key = (usize, Vec<(String, i32)>);
    let mut groups: BTreeMap<Key, Branch> = BTreeMap::new();
    for (id, route) in &base.score.review_routes {
        let mut flags: Vec<_> = route
            .initial_flags
            .iter()
            .map(|(key, value)| (key.clone(), *value))
            .collect();
        flags.sort();
        let mut branch = groups.entry((route.start_cursor, flags)).or_default();
        for option in &route.choices {
            branch = branch.children.entry(*option).or_default();
        }
        branch.messages.insert(id.clone());
    }
    let expected: HashSet<_> = base.score.review_routes.keys().cloned().collect();
    let mut coverage = Coverage::default();
    let mut verifier = base.clone();
    for ((cursor, flags), branch) in groups {
        let mut d = base.clone();
        let title = base
            .score
            .entry_points
            .values()
            .find(|entry| entry.cursor == cursor)
            .map(|entry| entry.title.clone());
        let cues = d.begin_at(cursor, flags.into_iter().collect(), title);
        walk(d, branch, cues, &mut verifier, &mut coverage);
        eprintln!(
            "current routes: {} messages, {} choices, {} waits, {} restored stages, {} live gates, {} endings",
            coverage.messages.len(),
            coverage.choices,
            coverage.waits,
            coverage.snapshots,
            coverage.gates,
            coverage.endings,
        );
    }
    let missing: Vec<_> = expected.difference(&coverage.messages).collect();
    assert!(
        missing.is_empty(),
        "unreached current messages: {missing:?}"
    );
    assert!(coverage.choices > 0 && coverage.waits > 0);
    assert!(coverage.snapshots >= expected.len());
}

#[test]
fn current_score_upgrades_retained_position_samples_without_historical_script_copies() {
    let mut director = Director::embedded().unwrap();
    let saved: crate::story::Snapshot =
        serde_json::from_str(include_str!("fixtures/pre-calendar.json")).unwrap();
    let position = saved.direction.unwrap();
    let expected = director.upgrade_snapshot(position.clone()).unwrap();
    director.restore(position, &saved.node_id).unwrap();
    assert_eq!(director.snapshot(), expected);
    assert_eq!(director.state.flags, expected.state.flags);
    for (id, position) in saved.history.iter().zip(saved.direction_history) {
        let expected = director.upgrade_snapshot(position.clone()).unwrap();
        director.restore(position, id).unwrap();
        assert_eq!(director.snapshot(), expected);
    }
    let endings: BTreeMap<String, PlaybackSnapshot> =
        serde_json::from_str(include_str!("fixtures/ending-positions.json")).unwrap();
    for (label, position) in endings {
        let id = position.state.message.clone().unwrap();
        let expected = director.upgrade_snapshot(position.clone()).unwrap();
        director
            .restore(position, &id)
            .unwrap_or_else(|error| panic!("{label}: {error:#}"));
        assert_eq!(
            director.snapshot(),
            expected,
            "retained save changed at {label}"
        );
    }
}
