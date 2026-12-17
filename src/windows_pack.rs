//! File-backed standard media for the Windows portable distribution.
use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use std::{
    env,
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

include!(concat!(env!("OUT_DIR"), "/pack_id.rs"));
const NAME: &str = "standard.pak";

struct Pack {
    map: Mmap,
    // Keep writers and replacements excluded for the lifetime of all slices.
    _file: File,
}

fn pack_path(directory: &Path) -> Result<PathBuf> {
    let portable = directory.join(NAME);
    if portable.try_exists()? {
        return Ok(portable);
    }
    // cargo run/test keep build-script outputs under the active profile.
    let profile = if directory.ends_with("deps") {
        directory.parent().unwrap_or(directory)
    } else {
        directory
    };
    if profile.join(".cargo-lock").is_file() {
        return Ok(profile
            .join("build")
            .join(env!("CLANNAD_BUILD_DIR"))
            .join("out")
            .join(NAME));
    }
    Ok(portable)
}

fn open() -> Result<Pack> {
    let exe = env::current_exe()?;
    let path = pack_path(exe.parent().context("无法定位游戏目录")?)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1 /* FILE_SHARE_READ */)
        .open(&path)
        .with_context(|| format!("无法打开 {}，请完整解压游戏 ZIP。", path.display()))?;
    let mismatch = "standard.pak 不完整或与程序版本不符，请从同一个 ZIP 重新解压。";
    ensure!(
        file.metadata()?.len() == (PAYLOAD_LEN + PACK_ID.len()) as u64,
        mismatch
    );
    // SAFETY: the shared-read-only file handle excludes writers for the entire mapping.
    let map = unsafe { Mmap::map(&file) }.context("无法映射标准资源包")?;
    ensure!(map[PAYLOAD_LEN..] == PACK_ID, mismatch);
    Ok(Pack { map, _file: file })
}

static PACK: LazyLock<Result<Pack>> = LazyLock::new(open);

pub fn initialize() -> Result<()> {
    PACK.as_ref()
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("{e:#}"))
}

pub(crate) fn bytes() -> &'static [u8] {
    &PACK.as_ref().expect("load standard.pak").map[..PAYLOAD_LEN]
}

/// The package check reads the full payload. Normal startup only checks its footer.
pub fn verify() -> Result<()> {
    use sha2::{Digest, Sha256};
    initialize()?;
    ensure!(
        Sha256::digest(bytes())[..] == PACK_ID,
        "标准资源包内容校验失败"
    );
    Ok(())
}
