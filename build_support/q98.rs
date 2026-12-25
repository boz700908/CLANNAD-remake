//! The standard artwork payload is 2x WebP. Layout, paths and HD packs
//! continue to refer to the original PNG, including aliases.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

// Opaque Q98 encodes have a simple VP8 key frame. Images with an alpha
// plane use the extended VP8X header, including a 24-bit canvas minus one.
fn webp_canvas(data: &[u8]) -> Option<([u32; 2], bool)> {
    if data.len() < 30
        || &data[..4] != b"RIFF"
        || u32::from_le_bytes(data[4..8].try_into().ok()?) as usize != data.len() - 8
    {
        return None;
    }
    match &data[8..16] {
        b"WEBPVP8 " if data[20] & 1 == 0 && data[23..26] == [0x9d, 0x01, 0x2a] => {
            let edge = |i: usize| u32::from(u16::from_le_bytes([data[i], data[i + 1]]) & 0x3fff);
            Some(([edge(26), edge(28)], false))
        }
        b"WEBPVP8X" => {
            let edge = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], 0]) + 1;
            Some(([edge(24), edge(27)], data[20] & 0x10 != 0))
        }
        _ => None,
    }
}

pub struct Artwork {
    root: PathBuf,
    manifest: Value,
}

impl Artwork {
    pub fn load(base: &Path) -> Self {
        println!("cargo:rerun-if-changed=assets/art-q98");
        let root = base.join("assets/art-q98");
        let manifest: Value = serde_json::from_slice(
            &fs::read(root.join("manifest.json")).expect("missing assets/art-q98/manifest.json"),
        )
        .expect("invalid Q98 manifest");
        assert!(
            manifest["format_version"] == 1
                && manifest["pack_id"] == "clannad-art-q98-2x"
                && manifest["webp_quality"] == 98
                && manifest["scale"] == 2
                && manifest["complete"] == true,
            "unsupported or incomplete Q98 art pack"
        );
        Self { root, manifest }
    }

    // The opening and title are separate from CHAPTER_ART. Emit their
    // bindings using the same artwork! paths the HD inventory enumerates.
    pub fn base_art(&self, base: &Path, hd: &mut String, mut bind: impl FnMut(&Path) -> String) {
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        println!("cargo:rerun-if-changed=src/render.rs");
        let renderer = fs::read_to_string(base.join("src/render.rs")).unwrap();
        for call in renderer.split("artwork!(\"").skip(1) {
            let path = call.split('"').next().unwrap();
            assert!(
                path.starts_with("assets/art/") && !path.contains("..") && path.ends_with(".png")
            );
            println!("cargo:rerun-if-changed={path}");
            let png = base.join(path);
            let data = fs::read(&png).unwrap();
            assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
            let size = [16, 20].map(|i| u32::from_be_bytes(data[i..i + 4].try_into().unwrap()));
            let hash = format!("{:x}", Sha256::digest(&data));
            hd.push_str(&format!("({path:?}, {hash:?}, {size:?}),\n"));
            let payload = self.payload(path, size, &hash).unwrap_or(png);
            let target = out.join(format!("{path}.rs"));
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, bind(&payload)).unwrap();
        }
    }

    pub fn payload(&self, source: &str, size: [u32; 2], png_hash: &str) -> Option<PathBuf> {
        let key = source.replace('\\', "/");
        let Some(id) = self.manifest["source_map"][&key].as_str() else {
            println!("cargo:warning=No Q98 art for {source}, using PNG");
            return None;
        };
        let entry = &self.manifest["results"][id];
        // A newly edited image must never be hidden by a stale derivative.
        if entry["input_sha256"] != png_hash || entry["input_size"] != serde_json::json!(size) {
            println!("cargo:warning=Stale Q98 art for {source}, using PNG");
            return None;
        }
        let relative = Path::new(entry["path"].as_str().expect("Q98 WebP path"));
        assert!(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
                && relative.extension().is_some_and(|ext| ext == "webp"),
            "invalid Q98 path for {source}"
        );
        let file = self.root.join(relative);
        let data = fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let canvas = size.map(|n| n * 2);
        assert!(
            entry["status"] == "ready"
                && entry["bytes"] == data.len()
                && entry["size"] == serde_json::json!(canvas)
                && webp_canvas(&data)
                    == Some((canvas, entry["alpha"].as_bool().expect("Q98 alpha")))
                && entry["sha256"] == format!("{:x}", Sha256::digest(&data)),
            "invalid Q98 art for {source}: {}",
            file.display()
        );
        Some(file)
    }
}

// Legacy HD loaders receive bundled bytes instead of a PNG source catalogue.
impl Artwork {
    pub fn write_source_hashes(&self, out: &Path) {
        let mut hashes = Vec::new();
        for item in self.manifest["results"].as_object().unwrap().values() {
            hashes.push((
                item["sha256"].as_str().unwrap(),
                item["input_sha256"].as_str().unwrap(),
            ));
        }
        hashes.sort_unstable();
        fs::write(out.join("q98-hashes.rs"), format!("&{hashes:?}")).unwrap();
    }
}
