use std::{fs::File, io};

/// Keep the descriptor open for the full transaction. Only contention is a busy error.
pub(crate) fn try_exclusive(file: &File, busy: &'static str) -> io::Result<()> {
    // std::fs::File::try_lock returns Unsupported on Android, even on a regular file.
    #[cfg(target_os = "android")]
    let result = rustix::io::retry_on_intr(|| {
        rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
    })
    .map_err(io::Error::from);
    #[cfg(not(target_os = "android"))]
    let result = file.try_lock().map_err(io::Error::from);

    result.map_err(|error| match error.kind() {
        io::ErrorKind::WouldBlock => io::Error::new(io::ErrorKind::WouldBlock, busy),
        _ => error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_writers_cannot_share_a_lock_and_close_releases_it() {
        let path = std::env::temp_dir().join(format!("clannad-import-{}.lock", std::process::id()));
        let open = || File::options().read(true).write(true).open(&path).unwrap();
        let first = File::create_new(&path).unwrap();
        let second = open();
        try_exclusive(&first, "busy").unwrap();
        let error = try_exclusive(&second, "busy").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "busy");
        drop(first);
        try_exclusive(&second, "busy").unwrap();
        drop(second);
        std::fs::remove_file(path).unwrap();
    }
}
