//! Optional artwork overrides. The bundled artwork still defines layout and UVs.
pub(crate) mod patch;
use anyhow::{Result, ensure};
use image::RgbaImage;
use serde::Deserialize;
use sha2::{Digest, Sha256};
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::HashMap,
    path::{Component, PathBuf},
    sync::{Arc, LazyLock, RwLock},
};
#[cfg(not(target_os = "android"))]
use std::{env, fs};

#[cfg(target_os = "android")]
pub(crate) mod android;
#[cfg(target_os = "android")]
mod zip_reader;
mod downscale;
mod webp;

#[cfg(not(target_os = "android"))]
const PACK_DIR: &str = "assets/art-upscaled/4x";
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 8192;
static INSTALLED: LazyLock<RwLock<Option<Arc<Pack>>>> =
    LazyLock::new(|| RwLock::new(find_pack().map(Arc::new)));

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    release_version: Option<String>,
    format_version: u32,
    pack_id: String,
    scale: u32,
    source_map: HashMap<String, String>,
    results: HashMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: PathBuf,
    status: String,
    lossless_verified: bool,
    bytes: u64,
    input_size: [u32; 2],
    size: [u32; 2],
    input_sha256: String,
    sha256: String,
    #[serde(default)]
    scale: Option<u32>,
}

pub(super) struct Pack {
    release_version: Option<String>,
    #[cfg(not(target_os = "android"))]
    root: PathBuf,
    scale: u32,
    entries: Vec<Entry>,
    sources: HashMap<String, usize>,
    #[cfg(target_os = "android")]
    generation: i64,
    #[cfg(target_os = "android")]
    incomplete: AtomicBool,
}

// None means absent. An empty version belongs to an older, undated pack.
pub(crate) fn installed_version(scale: u32) -> Option<String> {
    let pack = installed()?;
    if pack.scale != scale { return None; }
    Some(pack.release_version.clone().unwrap_or_default())
}

pub(crate) fn available() -> bool {
    installed().is_some()
}

#[cfg(target_os = "android")]
pub(crate) fn installed_scale() -> Option<u32> {
    installed().map(|pack| pack.scale)
}

#[cfg(target_os = "android")]
pub(crate) fn needs_supplement() -> bool {
    installed().is_some_and(|pack| pack.incomplete.load(Ordering::Relaxed))
}

pub(super) fn installed() -> Option<Arc<Pack>> {
    INSTALLED.read().ok()?.clone()
}

#[cfg(target_os = "android")]
fn find_pack() -> Option<Pack> {
    None
}

#[cfg(not(target_os = "android"))]
fn find_pack() -> Option<Pack> {
    let exe = env::current_exe().ok()?;
    let directory = exe.parent()?;
    let local = directory.join(PACK_DIR);
    if local.join("manifest.json").exists() {
        return Pack::read(local).ok();
    }
    // Cargo puts the development binary in target/debug or target/release.
    let target = directory.parent()?;
    (target.file_name()? == "target")
        .then(|| Pack::read(target.parent()?.join(PACK_DIR)).ok())
        .flatten()
}

impl Pack {
    #[cfg(not(target_os = "android"))]
    fn read(root: PathBuf) -> Result<Self> {
        let root = root.canonicalize()?;
        let manifest_path = root.join("manifest.json");
        ensure!(
            manifest_path.metadata()?.len() <= 16 * 1024 * 1024,
            "HD manifest too large"
        );
        let pack = Self::from_manifest(root, &fs::read(manifest_path)?)?;
        ensure!(
            pack.sources
                .values()
                .any(|&i| pack.root.join(&pack.entries[i].path).is_file()),
            "HD artwork files are missing"
        );
        Ok(pack)
    }

    fn from_manifest(root: PathBuf, bytes: &[u8]) -> Result<Self> {
        #[cfg(target_os = "android")]
        let _ = root;
        ensure!(bytes.len() <= 16 * 1024 * 1024, "HD manifest too large");
        let manifest: Manifest = serde_json::from_slice(bytes)?;
        ensure!(
            manifest.format_version == 1
                && matches!(manifest.scale, 2 | 4)
                && manifest.pack_id == format!("clannad-art-animesharp-{}x", manifest.scale),
            "Unsupported HD artwork pack"
        );
        let mut entries = Vec::new();
        let mut identifiers = HashMap::new();
        for (id, entry) in manifest.results {
            if entry.usable(manifest.scale) {
                identifiers.insert(id, entries.len());
                entries.push(entry);
            }
        }
        #[cfg(target_os = "android")]
        let incomplete = incomplete_sources(
            &manifest.source_map,
            &entries,
            &identifiers,
            crate::asset_data::original_art_sha256,
        );
        let sources = manifest
            .source_map
            .into_iter()
            .filter_map(|(path, id)| identifiers.get(&id).map(|&index| (path, index)))
            .collect::<HashMap<_, _>>();
        ensure!(!sources.is_empty(), "HD artwork files are missing");
        Ok(Self {
            #[cfg(not(target_os = "android"))]
            root,
            scale: manifest.scale,
            release_version: manifest.release_version,
            entries,
            sources,
            #[cfg(target_os = "android")]
            generation: 0,
            #[cfg(target_os = "android")]
            incomplete: AtomicBool::new(incomplete),
        })
    }

    pub(super) fn entry(&self, source: &str) -> Option<usize> {
        #[cfg(windows)]
        let source = &*source.replace('\\', "/");
        let index = *self.sources.get(source)?;
        patch::active()
            .is_none_or(|layer| layer.compatible(source, &self.entries[index].input_sha256))
            .then_some(index)
    }

    pub(super) fn scale(&self, index: usize) -> u32 {
        self.entries[index].scale.unwrap_or(self.scale)
    }

    /// 图集里这张图的相对路径。副屏的色相指纹要靠它反查资源名，
    /// 所以不能只在 debug 里可用——生产包里同样需要。
    pub(super) fn path(&self, index: usize) -> &std::path::Path {
        &self.entries[index].path
    }

    // Check before reading the ZIP or allocating the lossless decoder. Running
    // out of memory is temporary and must not mark an installed pack incomplete.
    pub(super) fn decode_bytes(&self, index: usize) -> u64 {
        let entry = &self.entries[index];
        decode_bytes(entry.size, entry.bytes)
    }

    pub(super) fn texture_bytes(&self, index: usize, edge: u32) -> u64 {
        let (w, h) = webp::dimensions(self.entries[index].size, edge);
        u64::from(w) * u64::from(h) * 4
    }

    #[cfg(target_os = "android")]
    pub(super) fn mark_incomplete(&self) {
        self.incomplete.store(true, Ordering::Relaxed);
    }

    // Cancellation is not a broken resource. Only the renderer knows if an
    // error still belongs to a visible image in the current pack.
    pub(super) fn decode(
        &self,
        index: usize,
        standard: &[u8],
        source: Option<&str>,
        edge: u32,
        cancelled: impl Fn() -> bool,
    ) -> Result<Option<RgbaImage>> {
        if cancelled() {
            return Ok(None);
        }
        let entry = &self.entries[index];
        #[cfg(target_os = "android")]
        let original_hash = source.and_then(crate::asset_data::original_art_sha256);
        #[cfg(not(target_os = "android"))]
        let original_hash = {
            let _ = source;
            None
        };
        ensure!(
            patch::active()
                .as_ref()
                .and_then(|layer| source.and_then(|path| layer.hash(path)))
                .map_or_else(
                    || source_matches(standard, &entry.input_sha256, original_hash),
                    |hash| hash == entry.input_sha256,
                ),
            "HD source is out of date"
        );
        #[cfg(not(target_os = "android"))]
        let bytes = {
            let path = self.root.join(&entry.path).canonicalize()?;
            ensure!(
                path.starts_with(&self.root),
                "HD artwork is outside the pack"
            );
            ensure!(
                path.metadata()?.len() == entry.bytes,
                "Wrong HD artwork file length"
            );
            fs::read(path)?
        };
        #[cfg(target_os = "android")]
        let Some(bytes) = android::read(
            self.generation,
            self.scale,
            entry.path.to_str().unwrap(),
            entry.bytes,
            &cancelled,
        )?
        else {
            return Ok(None);
        };
        ensure!(
            bytes.len() as u64 == entry.bytes,
            "Wrong HD artwork file length"
        );
        let mut digest = Sha256::new();
        for chunk in bytes.chunks(256 * 1024) {
            if cancelled() {
                return Ok(None);
            }
            digest.update(chunk);
        }
        ensure!(
            format!("{:x}", digest.finalize()) == entry.sha256,
            "HD artwork hash mismatch"
        );
        webp::decode(bytes, entry.size, edge, &cancelled)
    }
}

// The SAF-filtered results contain accessible files; source_map still describes
// the full set, including missing ZIP parts. Aliases need no separate counting.
#[cfg(any(target_os = "android", test))]
fn incomplete_sources<'a>(
    sources: &HashMap<String, String>,
    entries: &[Entry],
    identifiers: &HashMap<String, usize>,
    original_hash: impl Fn(&str) -> Option<&'a str>,
) -> bool {
    sources.iter().any(|(path, id)| {
        identifiers.get(id).is_none_or(|&index| {
            original_hash(path)
                .is_some_and(|hash| !entries[index].input_sha256.eq_ignore_ascii_case(hash))
        })
    })
}

// Keep the conservative source-size ceiling for VP8L transforms and working
// memory even when the final output is smaller. No extra 4x images are admitted.
fn decode_bytes([w, h]: [u32; 2], compressed: u64) -> u64 {
    u64::from(w) * u64::from(h) * 12 + compressed * 3
}

impl Entry {
    fn usable(&self, pack_scale: u32) -> bool {
        let scale = self.scale.unwrap_or(pack_scale);
        (scale == pack_scale || scale == 1)
            && self.status == "ready"
            && self.lossless_verified
            && (1..=MAX_FILE_BYTES).contains(&self.bytes)
            && self
                .path
                .extension()
                .is_some_and(|extension| extension == "webp")
            && self
                .path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            && self
                .path
                .to_str()
                .is_some_and(|path| !path.contains(['\\', '\0']))
            && [&self.input_sha256, &self.sha256]
                .iter()
                .all(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
            && self
                .input_size
                .iter()
                .zip(self.size)
                .all(|(&input, output)| {
                    (1..=MAX_IMAGE_EDGE).contains(&output)
                        && input.checked_mul(scale) == Some(output)
                })
    }
}

// Resolve the standard WebP bytes to the PNG digest used by HD manifests.
fn standard_matches(bytes: &[u8], expected: &str) -> bool {
    static SOURCES: &[(&str, &str)] = include!(concat!(::std::env!("OUT_DIR"), "/q98-hashes.rs"));
    let digest = format!("{:x}", Sha256::digest(bytes));
    match SOURCES.binary_search_by(|(webp, _)| webp.cmp(&digest.as_str())) {
        Ok(i) => SOURCES[i].1 == expected,
        Err(_) => digest == expected,
    }
}

fn source_matches(bytes: &[u8], expected: &str, original_hash: Option<&str>) -> bool {
    original_hash.map_or_else(|| standard_matches(bytes, expected), |hash| hash == expected)
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    #[test]
    fn pressure_can_skip_4x_without_disabling_small_images() {
        assert!(decode_bytes([6688, 3764], 6 << 20) > 128 << 20);
        assert!(decode_bytes([3344, 1882], 3 << 20) <= 128 << 20);
        assert!(decode_bytes([6688, 3764], 6 << 20) <= 448 << 20);
        assert!(decode_bytes([32, 32], 256) > 0);
    }

    use super::*;
    use serde_json::json;

    fn manifest(path: &str) -> serde_json::Value {
        json!({"format_version":1,"pack_id":"clannad-art-animesharp-4x","scale":4,
            "source_map":{"assets/art/test/portrait.png":"portrait"},
            "results":{"portrait":{"path":path,"status":"ready","lossless_verified":true,
                "bytes":1,"input_size":[1,1],"size":[4,4],
                "input_sha256":format!("{:x}",Sha256::digest(b"original PNG")),
                "sha256":"0".repeat(64)}}})
    }

    #[test]
    fn repacked_android_bytes_use_original_png_identity() {
        let hash = format!("{:x}", Sha256::digest(b"original PNG"));
        assert!(source_matches(
            b"losslessly encoded WebP",
            &hash,
            Some(&hash)
        ));
        assert!(!source_matches(
            b"losslessly encoded WebP",
            &hash,
            Some(&"1".repeat(64))
        ));
        assert!(!source_matches(b"losslessly encoded WebP", &hash, None));
        assert!(source_matches(b"original PNG", &hash, None));
    }

    #[test]
    fn completeness_detects_missing_parts_and_stale_sources_without_counting_aliases() {
        let m = manifest("test/portrait.webp");
        let parsed: Manifest = serde_json::from_value(m).unwrap();
        let entries = vec![parsed.results.into_values().next().unwrap()];
        let identifiers = HashMap::from([("portrait".into(), 0)]);
        let hash = entries[0].input_sha256.clone();
        let mut sources = parsed.source_map;
        sources.insert("assets/art/alias.png".into(), "portrait".into());
        assert!(!incomplete_sources(
            &sources,
            &entries,
            &identifiers,
            |_| Some(&hash)
        ));
        // Unknown source paths from other builds cannot establish staleness.
        assert!(!incomplete_sources(
            &sources,
            &entries,
            &identifiers,
            |_| None
        ));
        let stale = "f".repeat(64);
        assert!(incomplete_sources(&sources, &entries, &identifiers, |_| {
            Some(&stale)
        }));
        sources.insert("assets/art/missing.png".into(), "missing-part".into());
        assert!(incomplete_sources(&sources, &entries, &identifiers, |_| {
            Some(&hash)
        }));
    }

    #[test]
    fn entries_follow_pack_scale_and_allow_standard_size_overrides() {
        for scale in [2, 4] {
            let mut m = manifest("test/portrait.webp");
            m["scale"] = json!(scale);
            m["pack_id"] = json!(format!("clannad-art-animesharp-{scale}x"));
            let load = |value: &serde_json::Value| {
                Pack::from_manifest(Default::default(), &serde_json::to_vec(value).unwrap())
            };
            m["results"]["portrait"]["size"] = json!([scale, scale]);
            assert_eq!(load(&m).unwrap().scale(0), scale);
            for entry_scale in [1, 2, 4] {
                m["results"]["portrait"]["scale"] = json!(entry_scale);
                m["results"]["portrait"]["size"] = json!([entry_scale, entry_scale]);
                if entry_scale == 1 || entry_scale == scale {
                    assert_eq!(load(&m).unwrap().scale(0), entry_scale);
                } else {
                    assert!(load(&m).is_err());
                }
            }
        }
    }

    #[test]
    fn invalid_or_incompatible_manifests_are_rejected() {
        for path in [
            "../escape.webp",
            "/absolute.webp",
            "folder\\escape.webp",
            "bad.png",
        ] {
            let bytes = serde_json::to_vec(&manifest(path)).unwrap();
            assert!(
                Pack::from_manifest(Default::default(), &bytes).is_err(),
                "{path}"
            );
        }
        for (key, value) in [
            ("format_version", json!(2)),
            ("scale", json!(2)),
            ("pack_id", json!("clannad-art-animesharp-2x")),
            ("pack_id", json!("other")),
        ] {
            let mut value_manifest = manifest("test/portrait.webp");
            value_manifest[key] = value;
            assert!(
                Pack::from_manifest(
                    Default::default(),
                    &serde_json::to_vec(&value_manifest).unwrap()
                )
                .is_err()
            );
        }
        assert!(Pack::from_manifest(Default::default(), &vec![0; 16 * 1024 * 1024 + 1]).is_err());
    }

    #[test]
    fn dimensions_and_hashes_are_checked_before_allocating_images() {
        for value in [json!([8193, 4]), json!([5, 4])] {
            let mut m = manifest("test/portrait.webp");
            m["results"]["portrait"]["size"] = value;
            assert!(
                Pack::from_manifest(Default::default(), &serde_json::to_vec(&m).unwrap()).is_err()
            );
        }
        let mut m = manifest("test/portrait.webp");
        m["results"]["portrait"]["sha256"] = json!("invalid");
        assert!(Pack::from_manifest(Default::default(), &serde_json::to_vec(&m).unwrap()).is_err());
    }

    #[test]
    fn decode_checks_stale_missing_and_corrupt_files_and_resizes_valid_art() {
        let root = env::temp_dir().join(format!("clannad-hd-test-{}", std::process::id()));
        fs::create_dir_all(root.join("test")).unwrap();
        let path = root.join("test/portrait.webp");
        let picture = RgbaImage::from_pixel(4, 4, image::Rgba([20, 120, 80, 255]));
        let mut encoded = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
            .encode(&picture, 4, 4, image::ExtendedColorType::Rgba8)
            .unwrap();
        fs::write(&path, &encoded).unwrap();
        let mut m = manifest("test/portrait.webp");
        m["results"]["portrait"]["bytes"] = json!(encoded.len());
        m["results"]["portrait"]["sha256"] = json!(format!("{:x}", Sha256::digest(&encoded)));
        let pack = Pack::from_manifest(
            root.canonicalize().unwrap(),
            &serde_json::to_vec(&m).unwrap(),
        )
        .unwrap();
        assert_eq!(pack.entry("assets/art/test/portrait.png"), Some(0));
        assert!(
            pack.decode(0, b"redrawn PNG", None, 2, || true)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            pack.decode(0, b"original PNG", None, 2, || false)
                .unwrap()
                .unwrap()
                .dimensions(),
            (2, 2)
        );
        assert!(
            pack.decode(0, b"redrawn PNG", None, 2, || false)
                .unwrap_err()
                .to_string()
                .contains("out of date")
        );
        fs::write(&path, vec![0; encoded.len()]).unwrap();
        assert!(
            pack.decode(0, b"original PNG", None, 2, || false)
                .unwrap_err()
                .to_string()
                .contains("hash mismatch")
        );
        fs::remove_file(&path).unwrap();
        assert!(pack.decode(0, b"original PNG", None, 2, || false).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
