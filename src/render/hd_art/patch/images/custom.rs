//! The editor never reads a rendered frame, an original pack or a path from a
//! script. Only entries from the same allowlist as the standard art updater.
use super::*;
use image::imageops::FilterType;
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) type Asset = &'static Art;

pub(crate) fn asset(texture: usize) -> Option<Asset> {
    TARGETS
        .values()
        .find(|t| t.art.texture == texture)
        .map(|t| t.art)
}

pub(crate) fn changed(texture: usize) -> bool {
    active().is_some_and(|layer| layer.images.contains(texture))
}

pub(crate) fn has_changes() -> bool {
    active().is_some_and(|layer| !layer.images.keys.is_empty())
}

pub(crate) fn changes() -> Vec<usize> {
    active().map_or_else(Vec::new, |layer| {
        layer.images.keys.keys().copied().collect()
    })
}

pub(crate) struct Candidate {
    pub art: Asset,
    pub preview: Arc<RgbaImage>,
    pub(super) bytes: Vec<u8>,
}

pub(crate) struct Review {
    pub items: Vec<Candidate>,
    pub skipped: Vec<String>,
}

pub(crate) enum Edit {
    Apply(Arc<Review>),
    Reset(Vec<usize>),
}

impl Edit {
    pub(in crate::render::hd_art::patch) fn len(&self) -> usize {
        match self {
            Self::Apply(r) => r.items.len(),
            Self::Reset(keys) => keys.len(),
        }
    }
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect()
}

pub(crate) fn review(paths: &[PathBuf]) -> Result<Review> {
    review_inputs(paths, false)
}

pub(crate) fn review_import(paths: &[PathBuf]) -> Result<Review> {
    review_inputs(paths, true)
}

// A ZIP is a collection of user images, never an update package. Keep the same
// file open for both passes and never extract a path supplied by the archive.
fn review_inputs(paths: &[PathBuf], allow_zip: bool) -> Result<Review> {
    use zip::ZipArchive;
    ensure!(
        (1..=MAX_COUNT).contains(&paths.len()),
        "请选择 1 到 1024 个文件"
    );
    let mut archives = Vec::new();
    let mut inputs = Vec::new();
    let mut archive_bytes = 0;
    for path in paths {
        if !allow_zip
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            inputs.push((path.clone(), None));
            continue;
        }
        let file = File::open(path).context("无法打开图片压缩包")?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= PATCH_LIMIT - archive_bytes,
            "图片压缩包过大，请分批导入"
        );
        archive_bytes += metadata.len();
        let mut zip = ZipArchive::new(file).context("无法打开 ZIP，请检查压缩包是否完整")?;
        ensure!(zip.len() <= MAX_COUNT * 2, "压缩包内文件过多，请分批导入");
        ensure!(
            zip.index_for_name("patch.json").is_none(),
            "这是美术更新包，请使用对应的更新入口"
        );
        let start = inputs.len();
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).context("无法读取 ZIP 目录")?;
            if entry.is_dir() {
                continue;
            }
            let member = entry.enclosed_name().context("ZIP 中存在无效路径")?;
            if member
                .components()
                .any(|part| part.as_os_str() == "__MACOSX")
                || member
                    .file_name()
                    .is_some_and(|v| v.to_string_lossy().starts_with("._"))
                || !member.extension().is_some_and(|v| {
                    v.eq_ignore_ascii_case("png") || v.eq_ignore_ascii_case("webp")
                })
            {
                continue;
            }
            ensure!(
                entry.is_file() && !entry.is_symlink() && !entry.encrypted(),
                "ZIP 只能包含未加密的普通图片"
            );
            ensure!(
                (1..=MAX_FILE_BYTES).contains(&entry.size()),
                "ZIP 内有空图片或超过 64 MiB 的图片"
            );
            ensure!(inputs.len() < MAX_COUNT, "一次最多导入 1024 张图片");
            inputs.push((member, Some((archives.len(), i))));
        }
        ensure!(inputs.len() > start, "ZIP 内未找到 PNG 或 WebP 图片");
        archives.push(zip);
    }
    ensure!(inputs.len() <= MAX_COUNT, "一次最多导入 1024 张图片");
    let mut skipped = Vec::new();
    let mut matched = Vec::new();
    let mut seen = HashSet::new();
    for (file, member) in &inputs {
        let Some((_, target)) = identify(file)? else {
            skipped.push(filename(file));
            continue;
        };
        let art = target.art;
        ensure!(
            seen.insert(art.texture),
            "重复的素材编号 {}，请只选择一张",
            art.resource
        );
        matched.push((file, *member, art, target));
    }
    ensure!(
        !matched.is_empty(),
        "所选文件的编号均不在重制素材清单中，请保留导出时的文件名。"
    );
    // Keep full compressed bytes for the transaction. Bound the combined RGBA
    // previews even if the player drops an entire directory of portraits.
    let edge = ((24_000_000 / matched.len()) as f32).sqrt().min(800.) as u32;
    let mut total = 0;
    let mut items = Vec::new();
    for (file, member, art, target) in matched {
        let mut prepare = || -> Result<Candidate> {
            let bytes = if let Some((archive, index)) = member {
                let entry = archives[archive]
                    .by_index(index)
                    .context("无法读取压缩图片")?;
                let size = entry.size();
                ensure!(
                    size <= PATCH_LIMIT - total,
                    "图片总大小超出限制，请分批导入"
                );
                let mut bytes = Vec::new();
                entry
                    .take(size + 1)
                    .read_to_end(&mut bytes)
                    .context("图片解压失败")?;
                ensure!(bytes.len() as u64 == size, "ZIP 内的图片不完整");
                bytes
            } else {
                read_file(file)?
            };
            total += bytes.len() as u64;
            ensure!(total <= PATCH_LIMIT, "一次导入不能超过 512 MiB");
            let image = decode(&bytes, target.size, Some(format(file)?))?;
            if art.resource.starts_with("CG") {
                let rgba = image.to_rgba8();
                ensure!(rgba.pixels().any(|p| p[3] != 0), "立绘不能完全透明");
                ensure!(rgba.pixels().any(|p| p[3] == 0), "立绘需要保留透明背景");
            }
            let preview = Arc::new(image.thumbnail(edge, edge).into_rgba8());
            Ok(Candidate {
                art,
                bytes,
                preview,
            })
        };
        items.push(prepare().map_err(|e| anyhow::anyhow!("{}：{e}", filename(file)))?);
    }
    Ok(Review { items, skipped })
}

fn png(texture: usize) -> Result<Vec<u8>> {
    let art = asset(texture).context("只能导出重制素材")?;
    let [w, h] = TARGETS[&art.path.replace('\\', "/")].size;
    let mut image = match super::super::image(texture) {
        Some(image) => image,
        None => {
            let data = clannad_remake::asset_data::load(art.bytes.context("缺少重制素材")?)?;
            let data = data.as_ref();
            // Preserve standard PNGs exactly, including the hash used for resets.
            if data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Ok(data.to_vec());
            }
            image::load_from_memory(data)?
        }
    };
    // Q98 is a 2x display payload. The edit canvas is the canonical patch size.
    if [image.width(), image.height()] != [w, h] {
        image = image.resize_exact(w, h, FilterType::Triangle);
    }
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, ImageFormat::Png)?;
    Ok(output.into_inner())
}

pub(crate) fn export(keys: &[usize], archive: bool, destination: &Path) -> Result<()> {
    ensure!(
        !keys.is_empty() && (archive || keys.len() == 1),
        "没有可导出的图片"
    );
    let assets = keys
        .iter()
        .map(|&key| asset(key).context("只能导出重制素材"))
        .collect::<Result<Vec<_>>>()?;
    let mut name = destination.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let mut file = File::create_new(&name).context("无法创建导出文件")?;
    let temp = Temporary(PathBuf::from(name));
    if archive {
        let mut zip = ZipWriter::new(&mut file);
        for art in assets {
            zip.start_file(
                format!("{}.png", art.resource),
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )?;
            zip.write_all(&png(art.texture)?)?;
        }
        zip.finish()?;
    } else {
        file.write_all(&png(keys[0])?)?;
    }
    file.sync_all()?;
    drop(file);
    fs::rename(&temp.0, destination).context("无法保存导出的图片")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clannad_remake::assets::{CHAPTER_ART, art};

    #[test]
    fn art_editor_opening_uses_story_ids_and_never_exposes_the_title() {
        for &(id, scene) in crate::render::OPENING_ART {
            let tex = art(id).map_or_else(|| crate::render::scene_texture(scene), |a| a.texture);
            let (_, t) = identify(Path::new(&format!("{id}.png"))).unwrap().unwrap();
            assert_eq!(t.art.texture, tex);
            assert_eq!(asset(tex).unwrap().resource, id);
        }
        assert!(asset(crate::render::TITLE_BACKGROUND_TEXTURE).is_none());
        assert!(identify(Path::new("nagisa-c.png")).unwrap().is_none());
        assert!(identify(Path::new("grove.png")).unwrap().is_none());
    }
    #[test]
    fn art_editor_settings_rejects_non_image_archives_and_unsafe_paths() {
        let root = std::env::temp_dir().join(format!("art-zip-check-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("input.zip");
        let create = |name: &str| {
            let mut writer = ZipWriter::new(File::create(&path).unwrap());
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"placeholder").unwrap();
            writer.finish().unwrap();
        };
        for (entry, reason) in [
            ("../CGNG10.png", "无效路径"),
            ("patch.json", "美术更新包"),
            ("folder/readme.txt", "未找到"),
            ("folder/UNKNOWN.png", "清单"),
        ] {
            create(entry);
            let error = review_import(std::slice::from_ref(&path)).err().unwrap();
            assert!(error.to_string().contains(reason), "{entry}: {error}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn art_editor_only_exports_editable_remake_images_and_imports_reviewed_bytes() {
        let root =
            std::env::temp_dir().join(format!("art-editor-roundtrip-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let a = art("CGNG10").unwrap();
        let background = art("BG044").unwrap();
        let excluded = CHAPTER_ART.iter().find(|a| a.bytes.is_none()).unwrap();
        let file = root.join("cgng10.png");
        let unknown = root.join("not-in-the-catalog.png");
        let zip = root.join("scene.zip");
        assert!(export(&[excluded.texture], false, &file).is_err());
        assert!(export(&[a.texture, excluded.texture], true, &zip).is_err());
        assert!(!file.exists() && !zip.exists());
        assert!(asset(0).is_none());
        export(&[a.texture, background.texture], true, &zip).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        assert_eq!(archive.len(), 2);
        let mut first = archive.by_name("CGNG10.png").unwrap();
        let mut pixels = vec![];
        first.read_to_end(&mut pixels).unwrap();
        export(&[a.texture], false, &file).unwrap();
        assert_eq!(pixels, fs::read(&file).unwrap());
        let imported = review_import(std::slice::from_ref(&zip)).unwrap();
        assert_eq!(imported.items.len(), 2);
        assert_eq!(imported.items[0].bytes, pixels);
        assert!(review_import(&[zip.clone(), file.clone()]).is_err());
        assert!(review(std::slice::from_ref(&zip)).is_err());
        assert_eq!(
            image::image_dimensions(&file).unwrap(),
            (a.size[0] as u32, a.size[1] as u32)
        );
        assert!(review(std::slice::from_ref(&unknown)).is_err());
        assert!(review(&[file.clone(), root.join("CGNG10.webp")]).is_err());
        let batch = review(&[unknown, file.clone()]).unwrap();
        assert_eq!(batch.skipped, ["not-in-the-catalog.png"]);
        assert_eq!(batch.items.len(), 1);
        assert_eq!(batch.items[0].art.texture, a.texture);
        let mut img = RgbaImage::from_pixel(
            a.size[0] as u32,
            a.size[1] as u32,
            image::Rgba([23, 61, 71, 255]),
        );
        img.save(&file).unwrap();
        assert!(review(std::slice::from_ref(&file)).is_err());
        img.put_pixel(0, 0, image::Rgba([0; 4]));
        img.save(&file).unwrap();
        let batch = review(std::slice::from_ref(&file)).unwrap();
        let bytes = fs::read(&file).unwrap();
        fs::write(&file, b"invalid").unwrap();
        assert!(review(std::slice::from_ref(&file)).is_err());
        let install = |edit| install_at(&root, Source::Custom(edit), &Progress::default()).unwrap();
        let layer = install(Edit::Apply(Arc::new(batch)));
        assert_eq!(layer.images.hash(a.path), Some(digest(&bytes).as_str()));
        assert_eq!(layer.images.decode(a.texture).unwrap().into_rgba8(), img);
        assert!(
            !install(Edit::Reset(vec![a.texture]))
                .images
                .contains(a.texture)
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
