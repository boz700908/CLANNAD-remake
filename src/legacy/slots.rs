//! Remake-side bridging: write archive slots from an import plan.
//!
//! The decoder crate knows `(scene, line)`; only this binary can turn that into
//! a `story::Snapshot`, because it owns the `Director` and the embedded score.

use super::plan::PlanSlot;
use crate::direction::Director;
use crate::story::Snapshot;
use anyhow::{Context, Result, ensure};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

/// Build the remake slot snapshot for one imported bookmark.
///
/// The playback state comes from the director replaying the review route up to
/// the node, which is also what restores the original address (`namae`) flags:
/// they are side effects of that replay, never guessed independently.
pub fn slot_snapshot(
    engine: &crate::story::Engine,
    director: &mut Director,
    slot: &PlanSlot,
) -> Result<Snapshot> {
    let node_id = slot.node_id.as_deref().context("找不到剧情位置")?;
    director
        .seek_with_preferred_day(node_id, slot.review_day())
        .with_context(|| format!("无法回到 {node_id}"))?;
    // Account-wide progress is merged by apply_progress and installed by the
    // normal loader. Do not keep permanent flags earned by the review replay.
    for name in director.persistent_flags().to_vec() {
        director.state.flags.remove(&name);
    }
    slot.restore_local_flags(&mut director.state.flags);
    if !slot.return_stack.is_empty() {
        super::tables::return_sites(&slot.return_stack, &slot.scene)?;
        director.state.return_stack.clone_from(&slot.return_stack);
    }
    director.validate_snapshot(&director.snapshot(), node_id)?;
    let mut snapshot = engine.bookmark_snapshot(node_id)?;
    snapshot.direction = Some(director.snapshot());
    Ok(snapshot)
}

/// Write a bookmark in the existing archive format into an empty manual slot.
pub fn write_slot(save_dir: &Path, slot: usize, snapshot: &Snapshot) -> Result<bool> {
    ensure!(slot > 0, "无效的手动存档位");
    let bytes = serde_json::to_vec_pretty(snapshot)?;
    ensure!(
        bytes.len() as u64 <= crate::persistence::MAX_SAVE_BYTES,
        "存档内容超出容量上限"
    );
    fs::create_dir_all(save_dir)?;
    let path = save_dir.join(format!("slot-{slot}.json"));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error).with_context(|| format!("无法创建档位 {slot}")),
    };
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        fs::remove_file(&path)
            .with_context(|| format!("无法清理写入失败的档位 {slot}：{error}"))?;
        return Err(error).with_context(|| format!("无法写入档位 {slot}"));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_slot_round_trips_through_the_archive_format() {
        let dir = std::env::temp_dir().join(format!(
            "clannad-slot-import-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut director = Director::embedded().unwrap();
        let engine = crate::story::Engine::embedded().unwrap();
        let slot = PlanSlot {
            node_id: Some("chapter2.ryou.02002430".into()),
            ..Default::default()
        };
        let snapshot = slot_snapshot(&engine, &mut director, &slot).unwrap();
        assert_eq!(snapshot.node_id, "chapter2.ryou.02002430");
        assert!(snapshot.direction.is_some());

        assert!(write_slot(&dir, 7, &snapshot).unwrap());
        assert!(
            !write_slot(&dir, 7, &snapshot).unwrap(),
            "a second write must refuse to replace an existing slot"
        );
        assert!(write_slot(&dir, 0, &snapshot).is_err());
        assert!(write_slot(&dir, 10000, &snapshot).unwrap());
        assert!(!write_slot(&dir, 10000, &snapshot).unwrap());

        let read = crate::persistence::read_snapshot(&dir.join("slot-10000.json")).unwrap();
        assert_eq!(read.node_id, snapshot.node_id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imported_slot_keeps_the_address_flags_from_the_replay() {
        // The replay passes the address assignments inside `seen6425`, so those
        // flags show up when the bookmark is downstream of them. Present or
        // absent is acceptable; what must never happen is a synthesised guess.
        let mut director = Director::embedded().unwrap();
        let engine = crate::story::Engine::embedded().unwrap();
        let slot = PlanSlot {
            node_id: Some("chapter12.nagisa.18050040".into()),
            ..Default::default()
        };
        let snapshot = slot_snapshot(&engine, &mut director, &slot).unwrap();
        let flags = &snapshot.direction.as_ref().unwrap().state.flags;
        let mut replay = Director::embedded().unwrap();
        replay.seek(slot.node_id.as_deref().unwrap()).unwrap();
        let address = |values: &std::collections::HashMap<String, i32>| {
            values
                .iter()
                .filter(|(key, _)| key.contains("名前＿") || key.contains("呼称＿"))
                .map(|(key, value)| (key.clone(), *value))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        assert_eq!(
            address(flags),
            address(&replay.state.flags),
            "import must preserve the current replay's address flags"
        );
    }

    #[test]
    fn imported_bookmarks_continue_using_the_original_branch_flag() {
        let engine = crate::story::Engine::embedded().unwrap();
        let original = Director::embedded().unwrap();
        for (value, next) in [
            (0, "chapter22.ryou.02072250"),
            (1, "chapter22.ryou.02072220"),
        ] {
            let mut director = original.clone();
            let slot = PlanSlot {
                node_id: Some("chapter22.ryou.02072200".into()),
                local_flags: [("@杏とキスの練習をした".into(), value)]
                    .into_iter()
                    .collect(),
                ..Default::default()
            };
            let snapshot = slot_snapshot(&engine, &mut director, &slot).unwrap();
            let mut loaded = original.clone();
            loaded
                .restore(snapshot.direction.unwrap(), &snapshot.node_id)
                .unwrap();
            loaded.advance();
            assert_eq!(loaded.state.message.as_deref(), Some(next));
        }
    }
}
