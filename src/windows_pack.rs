//! File-backed standard media for the Windows portable distribution.
use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use std::{
    env,
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    sync::LazyLock,
};

include!(concat!(env!("OUT_DIR"), "/pack_id.rs"));
mod path;

struct Pack {
    map: Mmap,
    // Keep writers and replacements excluded for the lifetime of all slices.
    _file: File,
}

fn open() -> Result<Pack> {
    let exe = env::current_exe()?;
    let path = path::find(exe.parent().context("无法定位游戏目录")?, Path::new(env!("CLANNAD_BUILD_OUTPUT")))?;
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
