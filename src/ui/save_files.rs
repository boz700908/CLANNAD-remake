//! Quick saves and continuation never participate in the numbered album.
use super::*;
use std::{fs, io, path::Path};

pub(super) const BRANCH_LIMIT: usize = 10;

pub(super) fn slot_path(dir: &Path, slot: usize) -> PathBuf {
    if slot == 0 {
        dir.join("quick.json")
    } else {
        dir.join(format!("slot-{slot}.json"))
    }
}

pub(super) fn resume_path_in(dir: &Path) -> PathBuf {
    dir.join("resume.json")
}

struct Branch {
    serial: u64,
    gate: usize,
    visit: u64,
    path: PathBuf,
}

impl Branch {
    fn path(dir: &Path, serial: u64, gate: usize, visit: u64) -> PathBuf {
        dir.join(format!("auto-{serial:020}-{gate}-{visit:016x}.json"))
    }

    fn parse(path: PathBuf) -> Option<Self> {
        let mut parts = path
            .file_name()?
            .to_str()?
            .strip_prefix("auto-")?
            .strip_suffix(".json")?
            .split('-');
        let serial = parts.next()?.parse().ok()?;
        let gate = parts.next()?.parse().ok()?;
        let visit = u64::from_str_radix(parts.next()?, 16).ok()?;
        // Only prune files in the exact namespace created by this writer.
        (path == Self::path(path.parent()?, serial, gate, visit)).then_some(Self {
            serial,
            gate,
            visit,
            path,
        })
    }
}

// Some devices have no usable modification times. Serial numbers also make
// consecutive writes in the same second deterministic after restarting.
fn branches(dir: &Path) -> io::Result<Vec<Branch>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        result => result?,
    };
    let mut found = vec![];
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && let Some(item) = Branch::parse(entry.path())
        {
            found.push(item);
        }
    }
    found.sort_unstable_by_key(|item| std::cmp::Reverse(item.serial));
    Ok(found)
}

pub(super) fn branch_paths_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(branches(&dir.join("auto"))?
        .into_iter()
        .take(BRANCH_LIMIT)
        .map(|entry| entry.path)
        .collect())
}

impl Ui {
    pub(super) fn resume_path(&self) -> PathBuf {
        resume_path_in(&self.save_dir)
    }

    #[cfg(test)]
    pub(super) fn branch_paths(&self) -> io::Result<Vec<PathBuf>> {
        branch_paths_in(&self.save_dir)
    }

    pub(super) fn save_before_choice(&mut self, index: usize) {
        if self.review_mode || index >= self.director.choice_options().len() {
            return;
        }
        let visit = self.timeline.journal.cursor.map_or(0, |c| c.0);
        if let Err(error) = self.save_branch(self.director.cursor(), visit) {
            self.notify(format!("分支存档失败：{error}"));
        }
    }

    pub(super) fn save_branch(&self, gate: usize, visit: u64) -> anyhow::Result<()> {
        let dir = self.save_dir.join("auto");
        let existing = branches(&dir)?;
        let newest = existing.first();
        let repeat = newest.is_some_and(|b| b.gate == gate && b.visit == visit);
        let serial = newest
            .map_or(0, |b| b.serial)
            .checked_add(u64::from(!repeat))
            .ok_or_else(|| anyhow::anyhow!("分支存档序号已用尽"))?;
        // write_snapshot syncs a temporary file and renames it. Even when the
        // disk fills, no previous slot is removed until the new one is durable.
        self.write_progress(&Branch::path(&dir, serial, gate, visit))?;
        let keep = BRANCH_LIMIT - usize::from(!repeat);
        for expired in existing.iter().skip(keep) {
            fs::remove_file(&expired.path)?;
        }
        #[cfg(target_os = "horizon")]
        if existing.len() > keep {
            clannad_remake::switch::commit_saves()?;
        }
        Ok(())
    }
}
