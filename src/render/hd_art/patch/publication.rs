//! Readers keep their ZIP handles while a new patch is installed. On Windows
//! an open destination can be renamed but cannot always be overwritten.
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

const ACTIVE: &str = "active.zip";
const PREVIOUS: &str = "previous.zip";

pub(super) fn open(root: &Path) -> io::Result<File> {
    // A reader can arrive between renames, including after a power loss.
    match File::open(root.join(ACTIVE)) {
        Err(e) if e.kind() == ErrorKind::NotFound => match File::open(root.join(PREVIOUS)) {
            Err(e) if e.kind() == ErrorKind::NotFound => File::open(root.join(ACTIVE)),
            other => other,
        },
        other => other,
    }
}

fn retire(root: &Path) -> io::Result<()> {
    // A deleted name can be reserved until the last reader closes its handle.
    // Free the recovery name immediately, even for consecutive replacements.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = root.join(format!(
        "retired-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::rename(root.join(PREVIOUS), &path)?;
    let _ = fs::remove_file(path);
    Ok(())
}

// Called only while holding the per-version installation lock.
pub(super) fn publish(root: &Path, staged: &Path) -> io::Result<()> {
    let active = root.join(ACTIVE);
    let previous = root.join(PREVIOUS);
    if previous.try_exists()? {
        if active.try_exists()? {
            retire(root)?;
        } else {
            fs::rename(&previous, &active)?;
        }
    }
    match fs::rename(staged, &active) {
        Err(e) if e.kind() == ErrorKind::PermissionDenied && active.is_file() => {
            fs::rename(&active, &previous)?;
            if let Err(error) = fs::rename(staged, &active) {
                // If rollback also fails, open() still sees the previous ZIP.
                let _ = fs::rename(&previous, &active);
                return Err(error);
            }
            let _ = retire(root);
            Ok(())
        }
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn updates_replace_open_archives_and_recover_interrupted_publish() {
        let root = std::env::temp_dir().join(format!("patch-publish-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let staged = root.join("incoming.tmp");
        let mut readers = Vec::new();
        for i in 0..6 {
            fs::write(&staged, [i]).unwrap();
            readers.push(File::open(&staged).unwrap());
            publish(&root, &staged).unwrap();
            assert_eq!(fs::read(root.join(ACTIVE)).unwrap(), [i]);
            if i == 2 {
                fs::rename(root.join(ACTIVE), root.join(PREVIOUS)).unwrap();
                let mut bytes = Vec::new();
                open(&root).unwrap().read_to_end(&mut bytes).unwrap();
                assert_eq!(bytes, [i]);
            }
        }
        for (i, mut reader) in readers.into_iter().enumerate() {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, [i as u8]);
        }
        fs::remove_dir_all(root).unwrap();
    }
}
