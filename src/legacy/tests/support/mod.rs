//! Explicit, read-only inputs for tests that need a player's current saves.
use clannad_legacy::{Snapshot, Source};
use std::path::PathBuf;

pub fn snapshot() -> Snapshot {
    let saves = PathBuf::from(std::env::var_os("CLANNAD_LEGACY_SAVES")
        .expect("set CLANNAD_LEGACY_SAVES to a current original save directory"));
    let install = std::env::var_os("CLANNAD_LEGACY_INSTALL")
        .or_else(|| std::env::var_os("CLANNAD_TEST_ORIGINAL"))
        .map(PathBuf::from);
    let stats = std::env::var_os("CLANNAD_LEGACY_STEAM_STATS").map(PathBuf::from);
    if let Some(path) = &stats {
        assert!(path.is_file(), "Steam statistics file does not exist: {}", path.display());
    }
    let source = Source::open_with_installation(&saves, install.as_deref())
        .expect("open current original saves with their matching installation");
    let count = std::fs::read_dir(&source.save_dir).unwrap().map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file()
            && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sav"))
            && path.file_stem().is_some_and(|stem| stem.to_string_lossy().parse::<u32>().is_ok()))
        .count();
    assert!(count > 0, "the current save directory must contain at least one numbered .sav file");
    let snapshot = Snapshot::from_source(source, stats).expect("read current original saves");
    assert_eq!(snapshot.slots.len() + snapshot.unreadable_slots.len(), count,
        "every numbered save must be accounted for");
    assert!(snapshot.unreadable_slots.is_empty(), "unreadable saves: {:?}", snapshot.unreadable_slots);
    snapshot
}
