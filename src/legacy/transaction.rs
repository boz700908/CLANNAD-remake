//! Stage progress files together and restore their previous bytes on write errors.

use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_BATCH: AtomicU64 = AtomicU64::new(0);

struct Change {
    target: PathBuf,
    staged: Option<PathBuf>,
    previous: PathBuf,
    backed_up: bool,
    installed: bool,
}

pub(crate) struct Batch {
    directory: PathBuf,
    changes: Vec<Change>,
    retain: bool,
}

impl Batch {
    pub(crate) fn new(save_dir: &Path) -> Result<Self> {
        loop {
            let serial = NEXT_BATCH.fetch_add(1, Ordering::Relaxed);
            let directory =
                save_dir.join(format!(".legacy-import-{}-{serial}", std::process::id()));
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        directory,
                        changes: Vec::new(),
                        retain: false,
                    });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).context("无法创建导入暂存目录"),
            }
        }
    }

    pub(crate) fn stage(&mut self, target: PathBuf, bytes: &[u8]) -> Result<()> {
        let index = self.changes.len();
        let staged = self.directory.join(format!("{index}.new"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)?;
        file.write_all(bytes)
            .with_context(|| format!("无法暂存 {}", target.display()))?;
        file.sync_all()?;
        self.changes.push(Change {
            target,
            staged: Some(staged),
            previous: self.directory.join(format!("{index}.old")),
            backed_up: false,
            installed: false,
        });
        Ok(())
    }

    pub(crate) fn remove(&mut self, target: PathBuf) {
        let index = self.changes.len();
        self.changes.push(Change {
            target,
            staged: None,
            previous: self.directory.join(format!("{index}.old")),
            backed_up: false,
            installed: false,
        });
    }

    pub(crate) fn commit(mut self) -> Result<()> {
        let result: Result<()> = (|| {
            for change in &mut self.changes {
                match fs::symlink_metadata(&change.target) {
                    Ok(metadata) => {
                        ensure!(
                            metadata.is_file(),
                            "导入目标不是普通文件：{}",
                            change.target.display()
                        );
                        fs::rename(&change.target, &change.previous)?;
                        change.backed_up = true;
                    }
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                if let Some(staged) = &change.staged {
                    fs::rename(staged, &change.target)
                        .with_context(|| format!("无法写入 {}", change.target.display()))?;
                    change.installed = true;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut failures = Vec::new();
            for change in self.changes.iter().rev() {
                let restored = if change.backed_up {
                    fs::rename(&change.previous, &change.target)
                } else if change.installed {
                    fs::remove_file(&change.target)
                } else {
                    continue;
                };
                if let Err(failure) = restored {
                    failures.push(format!("{}：{failure}", change.target.display()));
                }
            }
            if !failures.is_empty() {
                self.retain = true;
                bail!(
                    "{error:#}；恢复失败：{}。原文件备份保留在 {}",
                    failures.join("；"),
                    self.directory.display()
                );
            }
            return Err(error).context("导入未完成，原有进度已恢复");
        }
        Ok(())
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        if !self.retain {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_commit_restores_old_files_and_removes_new_files_then_can_retry() {
        let root = std::env::temp_dir().join(format!(
            "clannad-rollback-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&root).unwrap();
        let old = root.join("existing.json");
        let new = root.join("new-marker");
        let last = root.join("last.json");
        fs::write(&old, b"original bytes").unwrap();
        fs::create_dir(&last).unwrap();
        let mut batch = Batch::new(&root).unwrap();
        batch.stage(old.clone(), b"updated").unwrap();
        batch.stage(new.clone(), b"").unwrap();
        batch.stage(last.clone(), b"last").unwrap();
        // The third destination is a directory: publication fails after two writes.
        let result = batch.commit();
        assert!(result.is_err());
        assert_eq!(fs::read(&old).unwrap(), b"original bytes");
        assert!(!new.exists());
        assert!(last.is_dir());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);

        let mut batch = Batch::new(&root).unwrap();
        batch.stage(old.clone(), b"updated").unwrap();
        batch.stage(new.clone(), b"").unwrap();
        batch.commit().unwrap();
        assert_eq!(fs::read(old).unwrap(), b"updated");
        assert!(new.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_staging_does_not_change_existing_files() {
        let root = std::env::temp_dir().join(format!(
            "clannad-staging-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&root).unwrap();
        let old = root.join("existing.json");
        fs::write(&old, b"original bytes").unwrap();
        let mut batch = Batch::new(&root).unwrap();
        batch.stage(old.clone(), b"updated").unwrap();
        // Force the next staged write to fail before commit (e.g. disk full).
        fs::create_dir(batch.directory.join("1.new")).unwrap();
        assert!(batch.stage(root.join("other.json"), b"other").is_err());
        drop(batch);
        assert_eq!(fs::read(old).unwrap(), b"original bytes");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
