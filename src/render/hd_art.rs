//! Optional artwork overrides. The bundled artwork still defines layout and UVs.
pub(crate) mod patch;
use anyhow::{Result, ensure};
use image::{ImageDecoder, RgbaImage, codecs::webp::WebPDecoder};
use serde::Deserialize;
use sha2::{Digest, Sha256};
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::HashMap,
    io::Cursor,
    path::{Component, PathBuf},
    sync::{Arc, LazyLock, RwLock},
};
#[cfg(not(target_os = "android"))]
use std::{env, fs};

#[cfg(target_os = "android")]
pub(crate) mod android;
#[cfg(target_os = "android")]
mod zip_reader;

#[cfg(not(target_os = "android"))]
const PACK_DIR: &str = "assets/art-upscaled";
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

// Keep both indices: a path can be shared by different aliases in each manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Candidates {
    primary: Option<usize>,
    fallback: Option<usize>,
}

pub(super) struct Pack {
    release_version: Option<String>,
    lower: Option<Box<Pack>>,
    lower_in_use: bool,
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
    let pack = if pack.scale == scale {
        &*pack
    } else if pack.lower_in_use {
        pack.lower.as_deref().filter(|lower| lower.scale == scale)?
    } else {
        return None;
    };
    Some(pack.release_version.clone().unwrap_or_default())
}

pub(crate) fn installed_quality() -> Option<(u32, bool)> {
    installed().map(|pack| (pack.scale, pack.lower_in_use))
}

pub(crate) fn available() -> bool {
    installed().is_some()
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
    #[cfg(target_os = "ios")]
    if let Ok(documents) = crate::asset_data::documents()
        && let Some(pack) = Pack::layers(documents.join(PACK_DIR))
    {
        return Some(pack);
    }
    let exe = env::current_exe().ok()?;
    let directory = exe.parent()?;
    if let Some(pack) = Pack::layers(directory.join(PACK_DIR)) {
        return Some(pack);
    }
    let target = directory.parent()?;
    (target.file_name()? == "target")
        .then(|| Pack::layers(target.parent()?.join(PACK_DIR)))
        .flatten()
}

impl Pack {
    #[cfg(not(target_os = "android"))]
    fn layers(root: PathBuf) -> Option<Self> {
        let read = |scale| {
            Self::read(root.join(format!("{scale}x")))
                .ok()
                .filter(|p| p.scale == scale)
        };
        let lower = read(2);
        if let Some(mut pack) = read(4) {
            // Keep covered 2× files for decode fallback, but don't prompt for
            // their updates unless at least one is used in normal rendering.
            pack.lower_in_use = lower.as_ref().is_some_and(|low| {
                low.sources.iter().any(|(source, &index)| {
                    low.scale(index) == 2
                        && pack.sources.get(source).is_none_or(|&i| pack.scale(i) < 2)
                })
            });
            pack.lower = lower.map(Box::new);
            Some(pack)
        } else {
            lower
        }
    }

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
            lower: None,
            lower_in_use: false,
            scale: manifest.scale,
            release_version: manifest.release_version,
            #[cfg(not(target_os = "android"))]
            root,
            entries,
            sources,
            #[cfg(target_os = "android")]
            generation: 0,
            #[cfg(target_os = "android")]
            incomplete: AtomicBool::new(incomplete),
        })
    }

    pub(super) fn entry(&self, source: &str) -> Option<Candidates> {
        #[cfg(windows)]
        let source = &*source.replace('\\', "/");
        let layer = patch::active();
        let compatible = |p: &Self| {
            p.sources.get(source).copied().filter(|&i| {
                layer.as_ref().is_none_or(|l| l.compatible(source, &p.entries[i].input_sha256))
            })
        };
        let primary = compatible(self);
        let fallback = self.lower.as_deref().and_then(compatible);
        (primary.is_some() || fallback.is_some()).then_some(Candidates { primary, fallback })
    }

    fn ranked(&self, key: Candidates) -> impl Iterator<Item = (&Self, usize)> {
        let mut options = [
            key.primary.map(|i| (self, i)),
            self.lower.as_deref().zip(key.fallback),
        ];
        // A 1x placeholder in the 4x manifest must not hide a real 2x image.
        options.sort_by_key(|p| std::cmp::Reverse(p.map(|(pack, i)| pack.scale(i))));
        options.into_iter().flatten()
    }

    fn scale(&self, index: usize) -> u32 {
        self.entries[index].scale.unwrap_or(self.scale)
    }

    #[cfg(debug_assertions)]
    pub(super) fn path(&self, key: Candidates) -> &std::path::Path {
        let (pack, i) = self.ranked(key).next().expect("indexed HD artwork");
        &pack.entries[i].path
    }

    pub(super) fn decode_best(
        &self,
        key: Candidates,
        standard: &[u8],
        source: Option<&str>,
        edge: u32,
    ) -> Result<(RgbaImage, u32)> {
        let mut result = Err(anyhow::anyhow!("没有可用的高清图"));
        for (pack, index) in self.ranked(key) {
            match pack.decode(index, standard, source, edge) {
                Ok(image) => return Ok((image, pack.scale(index))),
                Err(error) => result = Err(error),
            }
        }
        result
    }

    pub(super) fn decode(
        &self,
        index: usize,
        standard: &[u8],
        source: Option<&str>,
        edge: u32,
    ) -> Result<RgbaImage> {
        let result = self.decode_image(index, standard, source, edge);
        #[cfg(target_os = "android")]
        if result.is_err() {
            self.incomplete.store(true, Ordering::Relaxed);
        }
        result
    }

    fn decode_image(
        &self,
        index: usize,
        standard: &[u8],
        source: Option<&str>,
        edge: u32,
    ) -> Result<RgbaImage> {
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
        let bytes = android::read(self.generation, entry.path.to_str().unwrap(), entry.bytes)?;
        ensure!(
            bytes.len() as u64 == entry.bytes,
            "Wrong HD artwork file length"
        );
        ensure!(
            hash_matches(&bytes, &entry.sha256),
            "HD artwork hash mismatch"
        );
        let decoder = WebPDecoder::new(Cursor::new(bytes))?;
        let (width, height) = decoder.dimensions();
        ensure!([width, height] == entry.size, "Wrong HD artwork dimensions");
        let rgba = image::DynamicImage::from_decoder(decoder)?.into_rgba8();
        let largest = width.max(height);
        if largest <= edge {
            return Ok(rgba);
        }
        let scaled =
            |length| ((u64::from(length) * u64::from(edge) / u64::from(largest)) as u32).max(1);
        Ok(image::imageops::resize(
            &rgba,
            scaled(width),
            scaled(height),
            image::imageops::FilterType::Triangle,
        ))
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

impl Entry {
    fn usable(&self, pack_scale: u32) -> bool {
        let scale = self.scale.unwrap_or(pack_scale);
        (scale == 1 || scale == pack_scale)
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
    static SOURCES: &[(&str, &str)] = include!(concat!(std::env!("OUT_DIR"), "/q98-hashes.rs"));
    let digest = format!("{:x}", Sha256::digest(bytes));
    match SOURCES.binary_search_by(|(webp, _)| webp.cmp(&digest.as_str())) {
        Ok(i) => SOURCES[i].1 == expected,
        Err(_) => digest == expected,
    }
}

fn hash_matches(bytes: &[u8], expected: &str) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == expected
}

fn source_matches(bytes: &[u8], expected: &str, original_hash: Option<&str>) -> bool {
    original_hash.map_or_else(
        || standard_matches(bytes, expected),
        |hash| hash == expected,
    )
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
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
        assert_eq!(
            pack.entry("assets/art/test/portrait.png")
                .and_then(|e| e.primary),
            Some(0)
        );
        assert_eq!(
            pack.decode(0, b"original PNG", None, 2)
                .unwrap()
                .dimensions(),
            (2, 2)
        );
        assert!(
            pack.decode(0, b"redrawn PNG", None, 2)
                .unwrap_err()
                .to_string()
                .contains("out of date")
        );
        fs::write(&path, vec![0; encoded.len()]).unwrap();
        assert!(
            pack.decode(0, b"original PNG", None, 2)
                .unwrap_err()
                .to_string()
                .contains("hash mismatch")
        );
        fs::remove_file(&path).unwrap();
        assert!(pack.decode(0, b"original PNG", None, 2).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod layered_tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::webp::WebPEncoder};
    use serde_json::json;

    #[test]
    fn prefers_largest_valid_image_and_recovers_per_source() {
        let root = std::env::temp_dir().join(format!(
            "hd-layers-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let write = |scale: u32, stored: u32| {
            let path = root.join(format!("{scale}x"));
            fs::create_dir_all(&path).unwrap();
            let mut bytes = Vec::new();
            WebPEncoder::new_lossless(&mut bytes)
                .write_image(
                    &vec![255; (stored * stored * 4) as usize],
                    stored,
                    stored,
                    ExtendedColorType::Rgba8,
                )
                .unwrap();
            fs::write(path.join("portrait.webp"), &bytes).unwrap();
            let mut map = json!({"portrait":"id"});
            if scale == 2 {
                map["other"] = json!("id");
            }
            let manifest = json!({"format_version":1,"pack_id":format!("clannad-art-animesharp-{scale}x"),"scale":scale,
                "source_map":map, "results":{"id":{"path":"portrait.webp","scale":stored,
                "status":"ready","lossless_verified":true,"bytes":bytes.len(),"input_size":[1,1],
                "size":[stored,stored],"input_sha256":format!("{:x}",Sha256::digest(b"original")),
                "sha256":format!("{:x}",Sha256::digest(&bytes))}}});
            fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
        };
        let read = |name: &str, standard: &[u8]| {
            let pack = Pack::layers(root.clone()).unwrap();
            pack.decode_best(pack.entry(name).unwrap(), standard, Some(name), 16)
                .map(|(img, scale)| (img.width(), scale))
                .ok()
        };
        write(2, 2);
        assert_eq!(read("portrait", b"original"), Some((2, 2)));
        write(4, 4);
        assert!(Pack::layers(root.clone()).unwrap().lower_in_use);
        assert_eq!(read("portrait", b"original"), Some((4, 4)));
        assert_eq!(read("other", b"original"), Some((2, 2)));
        let path = root.join("2x/manifest.json");
        let mut lower: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        lower["source_map"].as_object_mut().unwrap().remove("other");
        fs::write(path, lower.to_string()).unwrap();
        assert!(!Pack::layers(root.clone()).unwrap().lower_in_use);
        assert_eq!(read("portrait", b"changed"), None);
        fs::write(root.join("4x/portrait.webp"), b"broken").unwrap();
        assert_eq!(read("portrait", b"original"), Some((2, 2)));
        write(4, 1);
        assert!(Pack::layers(root.clone()).unwrap().lower_in_use);
        assert_eq!(read("portrait", b"original"), Some((2, 2)));
        fs::remove_dir_all(root).unwrap();
    }
}
