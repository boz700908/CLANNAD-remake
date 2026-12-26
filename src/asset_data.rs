//! Where standard assets live.
//!
//! Desktop builds keep them inside the executable (build.rs), so an asset is a plain
//! `&'static [u8]`. The Nintendo Switch build (`target_os = "horizon"`) embeds nothing large:
//! build.rs turns every asset into a slot in banks written by `switch/scripts/pack_assets.py`,
//! read on demand from the NSP's RomFS (`romfs:/`) or from the SD card
//! (`sdmc:/switch/clannad-remake/data/`). A few files the program reads whole at start-up
//! (fonts, large JSON) sit next to the banks under `text/`, named by
//! their repository path, so the program itself stays small.
//!
//! The approach follows the android_platform branch's packed APK banks; the Switch has no
//! file mmap, so slots are read with ordinary file I/O instead.

/// Large JSON documents: embedded on desktop, read at run time on the Switch (`text/<path>`).
#[macro_export]
macro_rules! bundled_text {
    ($path:literal) => {{
        #[cfg(target_os = "horizon")]
        {
            $crate::asset_data::read_text($path)
        }
        #[cfg(not(target_os = "horizon"))]
        {
            Ok::<std::borrow::Cow<'static, str>, anyhow::Error>(std::borrow::Cow::Borrowed(
                include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $path)),
            ))
        }
    }};
}

/// A file's bytes for the rest of the process: embedded on desktop, read once from the data
/// folder (`text/<path>`) on the Switch. build.rs collects these paths for the data folder.
#[macro_export]
macro_rules! bundled_bytes {
    ($path:literal) => {{
        #[cfg(target_os = "horizon")]
        {
            $crate::asset_data::bundled_file($path)
        }
        #[cfg(not(target_os = "horizon"))]
        {
            let bytes: &'static [u8] =
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $path));
            bytes
        }
    }};
}

/// [`bundled_bytes!`] as an [`AssetData`] (texture tables). The Switch keeps only the path and
/// reads the file the first time a frame actually uses that texture: start-up used to read all
/// of the opening's artwork up front, although only the title's few pictures are drawn first.
#[macro_export]
macro_rules! bundled_asset {
    ($path:literal) => {{
        #[cfg(target_os = "horizon")]
        {
            $crate::asset_data::file($path)
        }
        #[cfg(not(target_os = "horizon"))]
        {
            $crate::asset_data::embedded($crate::bundled_bytes!($path))
        }
    }};
}

#[cfg(not(target_os = "horizon"))]
pub type AssetData = &'static [u8];

#[cfg(not(target_os = "horizon"))]
pub const fn embedded(bytes: &'static [u8]) -> AssetData {
    bytes
}

/// The asset's bytes for the rest of the process.
#[cfg(not(target_os = "horizon"))]
pub fn resolve(data: AssetData) -> &'static [u8] {
    data
}

/// The asset's bytes for one use (decoding a texture); on the Switch the buffer is freed
/// afterwards instead of staying resident.
#[cfg(not(target_os = "horizon"))]
pub fn load(data: AssetData) -> std::borrow::Cow<'static, [u8]> {
    std::borrow::Cow::Borrowed(data)
}

#[cfg(target_os = "horizon")]
pub use horizon::*;

#[cfg(target_os = "horizon")]
mod horizon {
    use anyhow::{Context, Result, ensure};
    use std::{
        borrow::Cow,
        collections::HashMap,
        fs::File,
        io::{Read, Seek, SeekFrom},
        path::{Path, PathBuf},
        sync::{Mutex, OnceLock},
    };

    #[derive(Clone, Copy, Debug)]
    pub enum AssetData {
        Packed(usize),
        Embedded(&'static [u8]),
        /// A `text/` file read on first use (artwork): nothing is read until a frame needs it.
        File(&'static str),
    }

    pub const fn embedded(bytes: &'static [u8]) -> AssetData {
        AssetData::Embedded(bytes)
    }

    /// Artwork kept as a path until a frame draws it; see [`bundled_file`].
    pub const fn file(path: &'static str) -> AssetData {
        AssetData::File(path)
    }

    /// Slots build.rs assigned; the index file must describe exactly this many.
    pub const COUNT: usize = include!(concat!(env!("OUT_DIR"), "/horizon-count.rs"));
    /// Files read whole from `text/` (every `bundled_text!` / `bundled_bytes!` path).
    pub const FILES: &[&str] = &include!(concat!(env!("OUT_DIR"), "/horizon-files.rs"));
    /// FNV-1a 64 of the slot list (assets.txt) this program was built with. pack_assets.py
    /// writes the same number as `list=` into the data folder's ASSETS_VERSION.
    pub const LIST_FINGERPRINT: u64 = include!(concat!(env!("OUT_DIR"), "/horizon-fingerprint.rs"));
    /// The commit this program was built from (switch/scripts/build.sh), for messages.
    pub const BUILD_COMMIT: &str = match option_env!("CLANNAD_BUILD_COMMIT") {
        Some(commit) => commit,
        None => "unknown",
    };

    /// The SD card data folder (the slim NSP and the .nro read the game data from here).
    pub const SD_DATA: &str = "sdmc:/switch/clannad-remake/data/";
    /// Where the data is looked for, in order: the NSP's RomFS (full NSP), then the SD card.
    const ROOTS: [&str; 2] = ["romfs:/", SD_DATA];

    struct Pack {
        root: PathBuf,
        banks: Vec<Mutex<File>>,
        ranges: Vec<(u32, u32, u32)>,
        /// Slots handed out as `&'static` (audio, menu tints). Read once, kept.
        resident: Mutex<HashMap<usize, &'static [u8]>>,
    }

    static PACK: OnceLock<Pack> = OnceLock::new();
    static FILE_CACHE: Mutex<Option<HashMap<&'static str, &'static [u8]>>> = Mutex::new(None);
    /// Paths being read right now. Two threads asking for the same uncached file used to both
    /// read it (16 MB of NotoSansSC-Bold twice, 0.26 s of extra card traffic at start-up).
    static FILE_LOADING: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    /// The data folder in use (`romfs:/` or the SD card folder), once mounted.
    pub fn data_root() -> Option<&'static Path> {
        PACK.get().map(|p| p.root.as_path())
    }

    /// What this program needs, for messages.
    pub fn expected_version() -> String {
        format!("程序 {BUILD_COMMIT}，{COUNT} 个资源，清单 {LIST_FINGERPRINT:016x}")
    }

    /// Opens `standard.idx` and its banks. Call once before the UI starts.
    pub fn mount() -> std::result::Result<(), String> {
        if PACK.get().is_some() { return Ok(()); }
        let mut problems = Vec::new();
        for root in ROOTS {
            let root = Path::new(root);
            if !root.join("standard.idx").is_file() {
                continue;
            }
            let pack = match open(root) {
                Ok(pack) => pack,
                Err(error) => {
                    problems.push(format!("{}：{error:#}{}", root.display(), found_version(root)));
                    continue;
                }
            };
            let missing: Vec<&str> = FILES
                .iter()
                .copied()
                .filter(|file| !root.join("text").join(file).is_file())
                .collect();
            if !missing.is_empty() {
                problems.push(format!(
                    "{}：缺少 {} 个文件（例如 text/{}）{}",
                    root.display(),
                    missing.len(),
                    missing[0],
                    found_version(root)
                ));
                continue;
            }
            let _ = PACK.set(pack);
            return Ok(());
        }
        Err(if problems.is_empty() {
            format!(
                "找不到游戏数据。\n\n请把 data 文件夹复制到 SD 卡：\n{SD_DATA}\n\
                 （里面应有 standard.idx、standard-0.bin 等和 text 文件夹，\n\
                 用 nsp-kit 里的 make-data.sh 生成）\n\n需要的数据版本：{}",
                expected_version()
            )
        } else {
            format!(
                "游戏数据与本程序不匹配，无法启动。\n\n{}\n\n需要的数据版本：{}\n\
                 请用与本程序同一版本的 nsp-kit 运行 make-data.sh，\n重新生成 data 文件夹并复制到 {SD_DATA}",
                problems.join("\n"),
                expected_version()
            )
        })
    }

    fn manifest_field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        text.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim())
        })
    }

    /// " (data 的版本：…)" from ASSETS_VERSION, or nothing.
    fn found_version(root: &Path) -> String {
        match std::fs::read_to_string(root.join("ASSETS_VERSION")) {
            Ok(text) => format!(
                "（data 的版本：{}，{} 个资源，清单 {}）",
                manifest_field(&text, "commit").unwrap_or("未知"),
                manifest_field(&text, "slots").unwrap_or("?"),
                manifest_field(&text, "list").unwrap_or("?")
            ),
            Err(_) => "（data 没有 ASSETS_VERSION）".into(),
        }
    }

    fn check_version(root: &Path, index: &[u8]) -> Result<()> {
        use sha2::{Digest, Sha256};
        let text = std::fs::read_to_string(root.join("ASSETS_VERSION")).context("缺少资源版本记录")?;
        let commit = manifest_field(&text, "commit").unwrap_or_default();
        let (short, long) = if commit.len() < BUILD_COMMIT.len() {
            (commit, BUILD_COMMIT)
        } else {
            (BUILD_COMMIT, commit)
        };
        ensure!(short.len() >= 7 && long.starts_with(short) && long.bytes().all(|c| c.is_ascii_hexdigit()),
            "资源构建版本与程序不符");
        let list = manifest_field(&text, "list").and_then(|s| u64::from_str_radix(s, 16).ok());
        ensure!(list == Some(LIST_FINGERPRINT), "资源排列与程序不符");
        let checksum = format!("{:x}", Sha256::digest(index));
        ensure!(manifest_field(&text, "standard_idx_sha256") == Some(checksum.as_str()), "资源索引校验失败");
        Ok(())
    }

    fn open(root: &Path) -> Result<Pack> {
        let mut index = Vec::new();
        File::open(root.join("standard.idx"))
            .with_context(|| format!("{}standard.idx", root.display()))?
            .read_to_end(&mut index)?;
        ensure!(index.len() >= 8 && &index[..4] == b"CLN1", "standard.idx 格式无效");
        ensure!(
            index.len() == 8 + COUNT * 12,
            "standard.idx 有 {} 个资源，本程序需要 {COUNT} 个",
            index.len().saturating_sub(8) / 12
        );
        check_version(root, &index)?;
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        let count = word(&index[4..8]) as usize;
        ensure!((1..=64).contains(&count), "standard.idx 的 bank 数量无效");
        let mut banks = Vec::with_capacity(count);
        let mut lengths = Vec::with_capacity(count);
        for i in 0..count {
            let path = root.join(format!("standard-{i}.bin"));
            let file = File::open(&path).with_context(|| format!("缺少 {}", path.display()))?;
            lengths.push(file.metadata()?.len());
            banks.push(Mutex::new(file));
        }
        let mut ranges = Vec::with_capacity(COUNT);
        for row in index[8..].chunks_exact(12) {
            let (bank, start, length) = (word(&row[..4]), word(&row[4..8]), word(&row[8..]));
            ensure!(
                lengths
                    .get(bank as usize)
                    .is_some_and(|&len| u64::from(start) + u64::from(length) <= len),
                "standard-{bank}.bin 不完整（文件被截断或复制未完成）"
            );
            ranges.push((bank, start, length));
        }
        Ok(Pack {
            root: root.to_path_buf(),
            banks,
            ranges,
            resident: Mutex::new(HashMap::new()),
        })
    }

    fn read_slot(index: usize) -> Result<Vec<u8>> {
        let pack = PACK.get().context("游戏数据尚未加载")?;
        let &(bank, start, length) = pack.ranges.get(index).context("资源编号越界")?;
        let mut file = pack.banks[bank as usize].lock().unwrap_or_else(|e| e.into_inner());
        let mut bytes = vec![0; length as usize];
        file.seek(SeekFrom::Start(u64::from(start)))
            .and_then(|_| file.read_exact(&mut bytes))
            .with_context(|| format!("读取资源 {index}"))?;
        Ok(bytes)
    }

    /// A slot's length, without reading it.
    pub fn slot_len(data: AssetData) -> usize {
        match data {
            AssetData::Embedded(bytes) => bytes.len(),
            AssetData::File(path) => bundled_file(path).len(),
            AssetData::Packed(index) => {
                PACK.get().expect("Switch asset banks mounted before use").ranges[index].2 as usize
            }
        }
    }

    /// `len` bytes from `offset` inside a slot (one picture of the ending film's banks).
    pub fn read_range(data: AssetData, offset: usize, len: usize) -> Vec<u8> {
        match data {
            AssetData::Embedded(bytes) => bytes[offset..offset + len].to_vec(),
            AssetData::File(path) => bundled_file(path)[offset..offset + len].to_vec(),
            AssetData::Packed(index) => {
                let pack = PACK.get().expect("Switch asset banks mounted before use");
                let (bank, start, length) = pack.ranges[index];
                assert!(offset + len <= length as usize, "range outside asset slot {index}");
                let mut file = pack.banks[bank as usize].lock().unwrap();
                let mut bytes = vec![0; len];
                file.seek(SeekFrom::Start(u64::from(start) + offset as u64))
                    .and_then(|_| file.read_exact(&mut bytes))
                    .unwrap_or_else(|error| panic!("read asset slot {index}: {error}"));
                bytes
            }
        }
    }

    /// Bytes kept for the rest of the process. Used for audio and small lookups; textures go
    /// through [`load`] so their compressed bytes are not kept.
    pub fn resolve(data: AssetData) -> &'static [u8] {
        match data {
            AssetData::Embedded(bytes) => bytes,
            AssetData::File(path) => bundled_file(path),
            AssetData::Packed(index) => {
                let pack = PACK.get().expect("Switch asset banks mounted before use");
                if let Some(bytes) = pack.resident.lock().unwrap().get(&index) {
                    return bytes;
                }
                let bytes: &'static [u8] = Vec::leak(read_slot(index).expect("read resident asset"));
                *pack.resident.lock().unwrap().entry(index).or_insert(bytes)
            }
        }
    }

    /// Bytes for one use: a texture upload reads its PNG/JPEG and drops it after decoding.
    pub fn load(data: AssetData) -> Cow<'static, [u8]> {
        // The card can become unreadable after mounting. An empty buffer
        // follows the normal decoder error path and is never cached here.
        try_load(data).unwrap_or_else(|error| {
            eprintln!("无法读取图片：{error:#}");
            Cow::Borrowed(&[])
        })
    }

    fn try_load(data: AssetData) -> Result<Cow<'static, [u8]>> {
        match data {
            AssetData::Embedded(bytes) => Ok(Cow::Borrowed(bytes)),
            AssetData::File(path) => Ok(Cow::Borrowed(try_bundled_file(path)?)),
            AssetData::Packed(index) => {
                let pack = PACK.get().context("游戏数据尚未加载")?;
                if let Some(&bytes) = pack.resident.lock().unwrap_or_else(|e| e.into_inner()).get(&index) {
                    return Ok(Cow::Borrowed(bytes));
                }
                Ok(Cow::Owned(read_slot(index)?))
            }
        }
    }

    fn mounted_root() -> Result<&'static Path> {
        if PACK.get().is_none() {
            let _ = mount();
        }
        data_root().context("游戏数据尚未加载")
    }

    /// Large JSON copied by pack_assets.py under `text/`, parsed then dropped by the caller.
    pub fn read_text(path: &str) -> Result<Cow<'static, str>> {
        let file = mounted_root()?.join("text").join(path);
        let started = std::time::Instant::now();
        let text = std::fs::read_to_string(&file)
            .with_context(|| format!("读取 {}", file.display()))?;
        crate::startup_mark(&format!(
            "  读取 {path} {:.1} MB 用时 {:.2}s",
            text.len() as f64 / 1048576.0,
            started.elapsed().as_secs_f64()
        ));
        Ok(Cow::Owned(text))
    }

    /// A `bundled_bytes!` file from `text/`, read once and kept (fonts, start-up artwork).
    /// The card is read outside the cache lock: holding it across the read made the font thread
    /// and the renderer wait on each other. A path being read is claimed in `FILE_LOADING`, so a
    /// second thread asking for the same file waits for the first instead of reading it again;
    /// different files are still read in parallel.
    pub fn bundled_file(path: &'static str) -> &'static [u8] {
        try_bundled_file(path).unwrap_or_else(|error| panic!("{path}: {error:#}"))
    }

    fn try_bundled_file(path: &'static str) -> Result<&'static [u8]> {
        let file = mounted_root()?.join("text").join(path);
        loop {
            if let Some(&bytes) = FILE_CACHE.lock().unwrap().as_ref().and_then(|cache| cache.get(path)) {
                return Ok(bytes);
            }
            {
                let mut loading = FILE_LOADING.lock().unwrap();
                if loading.contains(&path) {
                    drop(loading);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                loading.push(path);
            }
            let started = std::time::Instant::now();
            let bytes = std::fs::read(&file).map_err(|error| {
                FILE_LOADING.lock().unwrap().retain(|&claimed| claimed != path);
                error
            }).with_context(|| format!("读取 {}", file.display()))?;
            if bytes.len() > 1 << 20 {
                crate::startup_mark(&format!(
                    "  读取 {path} {:.1} MB 用时 {:.2}s",
                    bytes.len() as f64 / 1048576.0,
                    started.elapsed().as_secs_f64()
                ));
            }
            let bytes: &'static [u8] = Vec::leak(bytes);
            let kept = {
                let mut cache = FILE_CACHE.lock().unwrap();
                *cache.get_or_insert_with(HashMap::new).entry(path).or_insert(bytes)
            };
            FILE_LOADING.lock().unwrap().retain(|&claimed| claimed != path);
            return Ok(kept);
        }
    }
}
