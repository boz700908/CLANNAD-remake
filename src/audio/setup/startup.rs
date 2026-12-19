//! A fast launch reopens the player's text tables, but never stores their contents.
//! The receipt lives in the same atomic file as the verified audio bindings.
use super::{INDEX_FILE, Index, Stamp, import};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) struct Receipt {
    revision: String,
    tools: Vec<(PathBuf, Stamp)>,
    local_audio: Vec<(PathBuf, Option<SystemTime>)>,
    media: Vec<Stamp>,
    audio_count: usize,
}

fn tools() -> io::Result<Vec<(PathBuf, Stamp)>> {
    let exe = std::env::current_exe()?;
    let files = vec![(exe.clone(), Stamp::read(&exe)?)];
    #[cfg(target_os = "macos")]
    let mut files = files;
    #[cfg(target_os = "macos")]
    {
        let dirs = [Path::new("/opt/homebrew"), Path::new("/usr/local")];
        let candidates = super::super::original::macos_ffmpeg_candidates(
            Some(&exe),
            &dirs,
            std::env::var_os("PATH").as_deref(),
        );
        for file in candidates {
            files.push((file.clone(), Stamp::read(&file)?));
        }
    }
    Ok(files)
}

pub(super) fn capture(root: &Path, roots: &[PathBuf]) -> Option<Receipt> {
    let mut local_audio = Vec::new();
    for dir in roots {
        let path = dir.join("assets/audio");
        let modified = match fs::metadata(&path) {
            Ok(m) => Some(m.modified().ok()?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        local_audio.push((path, modified));
    }
    let mut media = Vec::new();
    let tables = clannad_remake::legacy::local_text::FILES.map(|i| format!("dat/text{i:02}.dbs"));
    let pictures = crate::render::original_art::required::paths().map(str::to_owned);
    for name in tables.chain(pictures) {
        media.push(Stamp::read(&root.join(name)).ok()?);
    }
    for id in ["OP00", "SZZC"] {
        media.push(Stamp::read(&crate::movie_stream::path(root, id)).ok()?);
    }
    Some(Receipt {
        revision: concat!("1/", env!("CARGO_PKG_VERSION")).to_owned(),
        tools: tools().ok()?,
        local_audio,
        media,
        audio_count: 0,
    })
}

impl Index {
    pub(super) fn seal_current(&mut self) {
        let receipt = self.startup.take();
        self.seal(receipt);
    }

    pub(super) fn seal(&mut self, mut receipt: Option<Receipt>) {
        if let Some(ref mut r) = receipt {
            r.audio_count = self.local.len() + self.original.len();
        }
        self.startup = receipt;
    }

    fn unchanged(&self, current: &mut Receipt, cancel: &AtomicBool) -> bool {
        current.audio_count = self.local.len() + self.original.len();
        if current.audio_count == 0 || self.startup.as_ref() != Some(current) {
            return false;
        }
        // Only compare file metadata. Never follow cached paths to load game data.
        let matches = |path: &Path, stamp: &Stamp| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }

            stamp.ensure_same(path).is_ok()
        };
        self.original
            .iter()
            .all(|(p, (stamp, _))| matches(p, stamp))
            && self.local.iter().all(|(p, stamp)| matches(p, stamp))
    }
}

#[derive(Default)]
pub(super) struct Validation<'a> {
    pub path: Option<&'a Path>,
    pub prior: Index,
    pub next: Index,
}

impl<'a> Validation<'a> {
    pub fn new(
        path: Option<&'a Path>,
        root: &Path,
        automatic: bool,
        receipt: Option<Receipt>,
    ) -> Self {
        let mut prior = Index::default();
        if automatic && let Some(path) = path {
            prior = Index::load(path);
            if prior.source.as_deref() != Some(root)
                && root.ends_with(Path::new(import::FOLDER).join("current"))
            {
                prior = Index::load(&root.join(INDEX_FILE));
            }
            if prior.source.as_deref() != Some(root) || prior.startup.is_none() {
                prior = Index::default();
            }
        }
        let next = Index {
            source: Some(root.to_owned()),
            startup: receipt,
            ..Default::default()
        };
        Self { path, prior, next }
    }

    pub fn hit(&mut self, cancel: &AtomicBool) -> bool {
        let Some(current) = self.next.startup.as_mut() else {
            return false;
        };
        self.prior.unchanged(current, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(media: &Path) -> Receipt {
        Receipt {
            revision: "test".into(),
            tools: Vec::new(),
            local_audio: Vec::new(),
            media: vec![Stamp::read(media).unwrap()],
            audio_count: 0,
        }
    }

    #[test]
    fn fast_launch_requires_the_same_directory_and_unchanged_resources() {
        let root = std::env::temp_dir().join(format!("clannad-startup-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let log = root.join(INDEX_FILE);
        let audio = root.join("voice.ogg");
        let movie = root.join("OP00_HIGH.wmv");
        let bank = root.join("z0001.ovk");
        for file in [&audio, &movie, &bank] {
            fs::write(file, "verified").unwrap();
        }
        let mut index = Index {
            source: Some(root.clone()),
            ..Index::default()
        };
        index
            .local
            .insert(audio.clone(), Stamp::read(&audio).unwrap());
        index
            .original
            .insert(bank.clone(), (Stamp::read(&bank).unwrap(), "group".into()));
        let cancel = AtomicBool::new(false);
        let hit = |path: &Path, auto| {
            Validation::new(Some(&log), path, auto, Some(snapshot(&movie))).hit(&cancel)
        };
        assert!(!hit(&root, true));
        index.save(&log).unwrap();
        assert!(!hit(&root, true), "old audio-only cache");
        index.seal(Some(snapshot(&movie)));
        index.save(&log).unwrap();
        assert!(hit(&root, true));
        super::super::invalidate(&root.join("config.json"), &root);
        assert!(!hit(&root, true), "read errors revoke a previous success");
        index.save(&log).unwrap();
        assert!(
            !hit(&root, false),
            "manual verification must bypass the cache"
        );
        assert!(!hit(&root.join("elsewhere"), true));
        cancel.store(true, Ordering::Relaxed);
        assert!(!hit(&root, true));
        cancel.store(false, Ordering::Relaxed);
        fs::write(&movie, "different").unwrap();
        assert!(!hit(&root, true));
        index.seal(Some(snapshot(&movie)));
        index.save(&log).unwrap();
        fs::write(&audio, "edited").unwrap();
        assert!(!hit(&root, true));
        index
            .local
            .insert(audio.clone(), Stamp::read(&audio).unwrap());
        index.save(&log).unwrap();
        assert!(hit(&root, true));
        fs::remove_file(&bank).unwrap();
        assert!(!hit(&root, true));
        index.original.clear();
        index.save(&log).unwrap();
        assert!(!hit(&root, true), "incomplete cache");
        fs::write(&log, "{").unwrap();
        assert!(!hit(&root, true));
        fs::remove_dir_all(&root).unwrap();
    }
}
