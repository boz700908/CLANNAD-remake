//! Local-only artwork overrides. The Switch uses the SD card for exchange,
//! regardless of whether the game stores its saves in NAND or on the SD card.
mod images;
use super::*;
use anyhow::Context;
use clannad_remake::assets::Art;
use image::{DynamicImage, codecs::png::PngDecoder};
pub(crate) use images::custom;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::Path,
    sync::{Arc, RwLock},
};

const MAX_COUNT: usize = 1024;
const PATCH_LIMIT: u64 = 128 << 20;
include!(concat!(env!("OUT_DIR"), "/hd_sources.rs"));
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn location() -> Result<PathBuf> {
    #[cfg(target_os = "horizon")]
    let root = PathBuf::from(clannad_remake::switch::SD_ROOT);
    #[cfg(not(target_os = "horizon"))]
    let root = clannad_remake::persistence::save_directory()?.with_file_name("switch-preview");
    Ok(root.join("art-edit"))
}

// Only the explicit, bundled opening bindings missing from the main catalogue.
// Never enumerate the rest of the base textures (title art, UI or movies).
static OPENING: LazyLock<Vec<(Art, String)>> = LazyLock::new(|| {
    let textures = crate::render::base_textures();
    crate::render::OPENING_ART
        .iter()
        .filter_map(|&(resource, scene)| {
            if clannad_remake::assets::art(resource).is_some() {
                return None;
            }
            let texture = crate::render::scene_texture(scene);
            let (Some(bytes), Some(path)) = textures[texture] else {
                return None;
            };
            // Patches and HD layers refer to the original PNG, even with Q98 bytes.
            let &(_, hash, size) = HD_SOURCES.iter().find(|&&(source, _, _)| source == path)?;
            Some((
                Art {
                    resource,
                    texture,
                    path,
                    bytes: Some(bytes),
                    size: size.map(|v| v as f32),
                    sprite_rect: [0., 0., 1280., 720.],
                },
                hash.to_owned(),
            ))
        })
        .collect()
});

// Keep the canonical path even for case-insensitive filenames.
struct Target {
    art: &'static Art,
    base: &'static str,
    size: [u32; 2],
}
static TARGETS: LazyLock<HashMap<String, Target>> = LazyLock::new(|| {
    let textures: HashMap<_, _> = clannad_remake::assets::CHAPTER_ART
        .iter()
        .map(|art| (art.path.replace('\\', "/"), art))
        .collect();
    HD_SOURCES
        .iter()
        .filter_map(|&(path, base, size)| {
            let path = path.replace('\\', "/");
            let name = path.rsplit('/').next()?;
            if !path.starts_with("assets/art/")
                || !path.ends_with(".png")
                || !["CG", "FG", "BG"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
            {
                return None;
            }
            let art = *textures.get(&path)?;
            art.bytes?;
            Some((path, Target { art, base, size }))
        })
        .chain(OPENING.iter().map(|(art, base)| {
            (
                art.path.to_owned(),
                Target {
                    art,
                    base,
                    size: art.size.map(|v| v as u32),
                },
            )
        }))
        .collect()
});

#[derive(Default)]
pub(crate) struct Layer {
    images: images::Images,
}

static ACTIVE: LazyLock<RwLock<Option<Arc<Layer>>>> = LazyLock::new(|| {
    let loaded = location()
        .and_then(|path| images::load(&path))
        .inspect_err(|e| eprintln!("读取自定义图片失败：{e}"))
        .ok()
        .filter(|images| images.len() > 0)
        .map(|images| Arc::new(Layer { images }));
    RwLock::new(loaded)
});

pub(crate) fn active() -> Option<Arc<Layer>> {
    ACTIVE.read().unwrap().clone()
}
pub(crate) fn image(index: usize) -> Option<DynamicImage> {
    active()?.images.decode(index)
}

fn install_at(root: &Path, edit: custom::Edit) -> Result<Arc<Layer>> {
    let images = images::import(root, &edit)?;
    Ok(Arc::new(Layer { images }))
}

pub(crate) fn install(edit: custom::Edit) -> Result<usize> {
    let count = edit.len();
    let layer = install_at(&location()?, edit)?;
    *ACTIVE.write().unwrap() = Some(layer);
    Ok(count)
}

pub(crate) fn pick_custom(many: bool, global: bool) -> Result<custom::Review> {
    read_selection(&location()?.join("import"), many, global)
}

fn read_selection(folder: &Path, many: bool, global: bool) -> Result<custom::Review> {
    fs::create_dir_all(folder)?;
    let mut paths = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        let path = file.path();
        if file.file_type()?.is_file()
            && path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("png")
                    || ext.eq_ignore_ascii_case("webp")
                    || (global && ext.eq_ignore_ascii_case("zip"))
            })
        {
            paths.push(path);
            ensure!(paths.len() <= MAX_COUNT, "一次最多导入 1024 张图片");
        }
    }
    ensure!(
        !paths.is_empty(),
        "请先在 SD 卡游戏目录的 art-edit/import 中放入图片"
    );
    ensure!(many || paths.len() == 1, "目录中有多张图片，请使用批量导入");
    paths.sort();
    if global {
        custom::review_import(&paths)
    } else {
        custom::review(&paths)
    }
}

pub(crate) fn export_custom(keys: &[usize], all: bool, name: &str) -> Result<()> {
    let root = location()?;
    let dir = root.join("export");
    fs::create_dir_all(root.join("import"))?;
    fs::create_dir_all(&dir)?;
    let file = dir.join(name);
    ensure!(!file.exists(), "导出文件已存在，请先移走 SD 卡上的同名文件");
    custom::export(keys, all, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_editor_sd_card_checks_names_before_applying() {
        let dir = std::env::temp_dir().join(format!("sd-editor-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let unknown = dir.join("unknown.png");
        fs::write(&unknown, b"unknown").unwrap();
        assert!(read_selection(&dir, false, false).is_err());
        let texture = clannad_remake::assets::art("BG044").unwrap().texture;
        custom::export(&[texture], false, &dir.join("BG044.png")).unwrap();
        assert!(read_selection(&dir, false, false).is_err());
        let batch = read_selection(&dir, true, false).unwrap();
        assert_eq!(batch.items.len(), 1);
        assert_eq!(batch.items[0].art.texture, texture);
        assert_eq!(batch.skipped, ["unknown.png"]);
        assert!(!dir.join("images.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
