//! Locate the exact build-script output without changing portable package rules.
use std::{io, path::{Component, Path, PathBuf}};

const NAME: &str = "standard.pak";

pub(super) fn find(directory: &Path, relative_output: &Path) -> io::Result<PathBuf> {
    let portable = directory.join(NAME);
    if portable.try_exists()? {
        return Ok(portable);
    }
    // Cargo may run test binaries from deps/ or from a nested build output.
    // Build metadata contains only a relative path, not a developer's OUT_DIR.
    // Even under a Cargo anchor, reject paths that could escape that profile.
    if relative_output.as_os_str().is_empty() || relative_output.components()
        .any(|part| !matches!(part, Component::Normal(_))) {
        return Ok(portable);
    }
    for profile in directory.ancestors() {
        if !profile.join(".cargo-lock").is_file() {
            continue;
        }
        let profile = profile.canonicalize()?;
        let Ok(build_output) = profile.join(relative_output).canonicalize() else { break };
        if build_output.starts_with(&profile) {
            return Ok(build_output.join(NAME));
        }
        break;
    }
    Ok(portable)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("clannad-pack-path-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn directory(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { std::fs::remove_dir_all(&self.0).unwrap(); }
    }
    #[test]
    fn windows_pack_portable_file_always_wins_without_reading_build_output() {
        let fixture = Fixture::new();
        let portable = fixture.directory("game");
        std::fs::write(portable.join(NAME), b"fixture").unwrap();
        assert_eq!(find(&portable, &fixture.0.join("missing-build")).unwrap(), portable.join(NAME));
    }
    #[test]
    fn windows_pack_cargo_bins_use_the_exact_library_output_in_every_layout() {
        let fixture = Fixture::new();
        let profile = fixture.directory("target/debug");
        std::fs::write(profile.join(".cargo-lock"), b"").unwrap();
        for output in ["build/library/fingerprint/out", "build/library-fingerprint/out"] {
            let path = fixture.directory(&format!("target/debug/{output}"));
            let expected = path.canonicalize().unwrap().join(NAME);
            for relative in ["target/debug", "target/debug/deps",
                             "target/debug/build/binary/different-fingerprint/out"] {
                let binary = fixture.directory(relative);
                assert_eq!(find(&binary, Path::new(output)).unwrap(), expected);
            }
        }
    }
    #[test]
    fn windows_pack_installed_game_never_falls_back_to_a_developer_directory() {
        let fixture = Fixture::new();
        let portable = fixture.directory("installed-game");
        fixture.directory("installed-game/build/library/out");
        assert_eq!(find(&portable, Path::new("build/library/out")).unwrap(), portable.join(NAME));
    }
    #[test]
    fn windows_pack_other_profiles_and_missing_outputs_are_not_substituted() {
        let fixture = Fixture::new();
        let profile = fixture.directory("target/debug");
        std::fs::write(profile.join(".cargo-lock"), b"").unwrap();
        let binary = fixture.directory("target/debug/deps");
        let foreign = fixture.directory("target/release/build/library/out");
        assert_eq!(find(&binary, &foreign).unwrap(), binary.join(NAME));
        assert_eq!(find(&binary, Path::new("../release/build/library/out")).unwrap(), binary.join(NAME));
        assert_eq!(find(&binary, Path::new("build/absent/out")).unwrap(), binary.join(NAME));
    }
}
