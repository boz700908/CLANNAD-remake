//! Save codec for a SiglusEngine-era CLANNAD installation.
//!
//! Encoding returns bytes and never writes to the source installation.
//!
//! * [`locate`] — find and validate the 256-byte mask inside the user's own
//!   engine executable instead of trusting a hard-coded offset.
//! * [`global`] / [`slot`] / [`read_flags`] / [`cg`] / [`steam`] — decode the
//!   original containers.
//! * [`tables`] — mapping tables derived from the original scripts, compiled
//!   into the binary as index-only JSON.
//!
//! Everything here is pure and testable without the remake's embedded assets,
//! which is why it lives in its own crate: the main application embeds roughly
//! three gigabytes of art and cannot link a test binary on Windows.

pub mod apply;
pub mod cg;
pub mod export;
pub mod global;
pub mod local_text;
pub mod locate;
pub mod lzss;
pub mod manifest;
pub mod plan;
pub mod read_flags;
pub mod slot;
pub mod steam;
pub mod tables;
mod transaction;

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// The executable that carries the mask table.
pub const ENGINE_EXE: &str = "SiglusEngine_Steam.exe";

/// Save directories, in the order the Steam release uses them.
pub const SAVE_DIRS: [&str; 2] = ["savedata_zh", "SAVEDATA"];

/// A located, read-only view of one original installation.
#[derive(Debug, Clone)]
pub struct Source {
    pub root: PathBuf,
    pub save_dir: PathBuf,
    pub mask: [u8; 256],
}

impl Source {
    /// Open an original installation or one of its save folders for reading.
    pub fn open(location: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_installation(location.as_ref(), None)
    }

    /// Portable saves obtain the engine and gallery index from the linked game.
    pub fn open_with_installation(location: &Path, installation: Option<&Path>) -> Result<Self> {
        #[cfg(target_os = "horizon")]
        let location = location.to_owned();
        #[cfg(not(target_os = "horizon"))]
        let location = std::path::absolute(location)?;
        let is_save_dir = location.join("global.sav").is_file()
            || location
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    SAVE_DIRS
                        .iter()
                        .any(|folder| name.eq_ignore_ascii_case(folder))
                });
        let root = if is_save_dir {
            location
                .parent()
                .context("找不到原版游戏安装目录")?
                .to_path_buf()
        } else {
            location.clone()
        };
        let save_base = root.clone();
        let root = if !root.join(ENGINE_EXE).is_file() {
            installation.map(Path::to_path_buf).unwrap_or(root)
        } else {
            root
        };
        let exe = root.join(ENGINE_EXE);
        if !exe.is_file() {
            bail!(
                "找不到 {}，请选择《CLANNAD》原版安装目录或其中的存档文件夹",
                exe.display()
            );
        }
        let save_dir = if is_save_dir {
            if !location.join("global.sav").is_file() {
                bail!("{} 中没有找到 global.sav", location.display());
            }
            location
        } else {
            SAVE_DIRS
                .iter()
                .map(|name| save_base.join(name))
                .find(|dir| dir.join("global.sav").is_file())
                .with_context(|| {
                    format!(
                        "{} 下没有找到 global.sav（savedata_zh / SAVEDATA）",
                        save_base.display()
                    )
                })?
        };
        let mask = locate::mask_for_save(&exe, &save_dir.join("global.sav"))?;
        Ok(Self {
            root,
            save_dir,
            mask,
        })
    }

    pub fn global_sav(&self) -> PathBuf {
        self.save_dir.join("global.sav")
    }

    pub fn read_sav(&self) -> PathBuf {
        self.save_dir.join("read.sav")
    }

    pub fn cg_table(&self) -> PathBuf {
        self.root.join("dat").join("mode.cgm")
    }

    /// Original `NNNN.sav` slot files, ascending by number.
    pub fn slot_files(&self) -> Result<Vec<(u32, PathBuf)>> {
        let entries = std::fs::read_dir(&self.save_dir)
            .with_context(|| format!("无法读取 {}", self.save_dir.display()))?;
        let mut slots = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let Some(stem) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".sav"))
            else {
                continue;
            };
            if stem.len() == 4 && stem.bytes().all(|byte| byte.is_ascii_digit()) {
                slots.push((stem.parse()?, path));
            }
        }
        slots.sort();
        Ok(slots)
    }
}

/// Load every decoded piece of one installation.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub source: Source,
    pub global: global::Global,
    pub slots: Vec<(u32, slot::Slot)>,
    pub unreadable_slots: Vec<(u32, String)>,
    pub read_flags: Option<read_flags::ReadFlags>,
    pub cg_entries: Vec<cg::Entry>,
    pub steam: Option<steam::Stats>,
}

impl Snapshot {
    /// Decode an installation. `steam_stats` is the optional binary VDF path.
    pub fn read(location: impl AsRef<Path>, steam_stats: Option<PathBuf>) -> Result<Self> {
        Self::from_source(Source::open(location)?, steam_stats)
    }

    pub fn from_source(source: Source, steam_stats: Option<PathBuf>) -> Result<Self> {
        let global = global::Global::read(&source.global_sav(), &source.mask)?;
        let mut slots = Vec::new();
        let mut unreadable_slots = Vec::new();
        for (index, path) in source.slot_files()? {
            match slot::Slot::read(&path, &source.mask) {
                Ok(slot) => slots.push((index, slot)),
                Err(error) => unreadable_slots.push((index, format!("{error:#}"))),
            }
        }
        let read_flags = source
            .read_sav()
            .exists()
            .then(|| read_flags::ReadFlags::read(&source.read_sav(), &source.mask))
            .transpose()?;
        let cg_path = source.cg_table();
        let cg_entries = if cg_path.is_file() {
            cg::read(&cg_path, &source.mask)?
        } else {
            Vec::new()
        };
        let steam = steam_stats
            .map(|path| steam::Stats::read(&path))
            .transpose()?;
        Ok(Self {
            source,
            global,
            slots,
            unreadable_slots,
            read_flags,
            cg_entries,
            steam,
        })
    }

    /// Permanent story flags the remake understands, from `g[]`.
    pub fn story_flags(&self) -> Result<std::collections::BTreeMap<String, i32>> {
        Ok(self.global.flags(&tables::global_slots()?))
    }

    /// Remake node id for a decoded slot bookmark.
    pub fn node_id(&self, slot: &slot::Slot) -> Option<&'static str> {
        tables::node_id(&slot.scene, slot.line)
    }

    /// CG resource names the original had unlocked.
    pub fn unlocked_cg(&self) -> Vec<String> {
        cg::unlocked_names(&self.cg_entries, &self.global.cg)
    }

    /// Music-room themes the original could already play.
    pub fn heard_themes(&self) -> Vec<String> {
        tables::heard_themes(&self.global.bgm)
    }
}
