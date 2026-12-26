use super::Records;
use anyhow::{Context, Result};
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    path::Path,
};

// Even a full set of 256 u8 keys is only a few KiB. Never read an unbounded
// file on the UI thread, or mistake a failed read for damaged JSON.
fn bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut buf = Vec::new();
    const LIMIT: u64 = 1024 * 1024;
    file.take(LIMIT + 1).read_to_end(&mut buf)?;
    anyhow::ensure!(buf.len() as u64 <= LIMIT, "成就记录文件过大");
    Ok(Some(buf))
}

impl Records {
    // Read-only during startup. Only flush(), after taking the writer lock,
    // may preserve a corrupt file and publish a repaired copy.
    pub(super) fn read(path: &Path) -> Result<(Self, Option<Vec<u8>>)> {
        let Some(raw) = bytes(path)? else {
            // Respect an intentional reset even if a backup is still present.
            return Ok((Self::default(), None));
        };
        if let Ok(records) = serde_json::from_slice(&raw) {
            return Ok((records, None));
        }
        let mut records: Self = bytes(&path.with_extension("json.bak"))?
            .and_then(|backup| serde_json::from_slice(&backup).ok())
            .unwrap_or_default();
        // A single malformed entry must not erase the other unlocks.
        if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&raw)
            && let Some(entries) = json["unlocked"].as_object()
        {
            for (key, date) in entries {
                if let Ok(id) = key.parse::<u8>()
                    && (date.is_null() || date.is_i64())
                {
                    records.unlocked.insert(id, date.as_i64());
                }
            }
        }
        Ok((records, Some(raw)))
    }

    pub(super) fn write(&self, path: &Path, damaged: Option<&[u8]>) -> Result<()> {
        if let Some(raw) = damaged {
            preserve(path, raw).context("无法保留受损成就记录")?;
        }
        crate::settings::write_json(path, self)?;
        // A backup failure must not replay a successful unlock or its notice.
        if let Err(error) = crate::settings::write_json(&path.with_extension("json.bak"), self) {
            eprintln!("成就备份失败：{error:#}");
        }
        Ok(())
    }
}

fn preserve(path: &Path, raw: &[u8]) -> Result<()> {
    for n in 0..100 {
        let copy = path.with_extension(format!("json.corrupt-{n}"));
        match File::create_new(&copy) {
            Ok(mut file) => {
                file.write_all(raw)?;
                file.sync_all()?;
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if bytes(&copy)?.as_deref() == Some(raw) {
                    return Ok(());
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    anyhow::bail!("受损成就记录备份过多")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::achievements::State;
    #[cfg(not(target_os = "horizon"))]
    use crate::ui::achievements::try_lock_records;
    use clannad_remake::profile::Progress;
    use std::fs;

    #[cfg(not(target_os = "horizon"))]
    #[test]
    fn achievement_lock_contention_keeps_unlocks_and_merges_after_release() {
        let (mut ui, root) = crate::ui::tests::temporary_ui("achievement-lock");
        let path = ui.achievements.path.clone();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lock = File::create(path.with_extension("lock")).unwrap();
        try_lock_records(&lock).unwrap();
        ui.achievements.queue(1, true);
        ui.save_achievements();
        assert!(ui.achievements.retry_at.is_some());
        assert!(ui.achievements.pending.contains_key(&1));
        assert!(ui.achievements.notices.is_empty());
        fs::write(&path, br#"{"unlocked":{"3":42}}"#).unwrap();
        drop(lock);
        ui.achievements.retry_at = None;
        ui.save_achievements();
        assert!(ui.achievements.pending.is_empty());
        assert_eq!(ui.achievements.notices, [1]);
        let (saved, damaged) = Records::read(&path).unwrap();
        assert!(damaged.is_none());
        assert!(saved.unlocked[&1].is_some());
        assert_eq!(saved.unlocked[&3], Some(42));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn achievement_repair_preserves_damaged_bytes_dates_and_new_unlocks() {
        let root = std::env::temp_dir().join(format!("achievement-repair-{}", std::process::id()));
        let load = || State::load(&root, &Progress::default());
        let mut state = load();
        state.queue(1, true);
        state.flush().unwrap();
        let path = state.path.clone();
        let stamp = state.records.unlocked[&1];
        let broken = br#"{"unlocked":{"1":"#;
        fs::write(&path, broken).unwrap();
        let mut state = load();
        assert!(state.repair);
        assert_eq!(state.records.unlocked[&1], stamp);
        assert_eq!(fs::read(&path).unwrap(), broken);
        state.queue(3, false);
        state.flush().unwrap();
        assert_eq!(
            fs::read(path.with_extension("json.corrupt-0")).unwrap(),
            broken
        );
        assert!(load().is_unlocked(3));
        let partial = br#"{"unlocked":{"1":"bad","4":45,"5":null}}"#;
        fs::write(&path, partial).unwrap();
        let mut state = load();
        state.flush().unwrap();
        assert_eq!(
            fs::read(path.with_extension("json.corrupt-1")).unwrap(),
            partial
        );
        let state = load();
        assert!(!state.repair);
        assert_eq!(state.records.unlocked[&1], stamp);
        assert_eq!(state.records.unlocked[&4], Some(45));
        assert!(state.is_unlocked(5));
        fs::remove_file(path).unwrap();
        assert_eq!(load().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }
}
