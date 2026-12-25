//! Reviewed overrides live in a local index bound to the bundled PNG hashes.
pub(crate) mod custom;
use super::*;
use image::ImageFormat;
use std::collections::HashSet;

const INDEX: &str = "images.json";
const LIMIT: u64 = 1 << 20;

#[derive(Serialize, Deserialize)]
struct Record {
    replaces: String,
    sha256: String,
}

#[derive(Default)]
pub(super) struct Images {
    dir: PathBuf,
    records: BTreeMap<String, Record>,
    keys: HashMap<usize, &'static str>,
    obsolete: HashSet<String>,
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).context("无法打开图片")?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && (1..=MAX_FILE_BYTES).contains(&meta.len()),
        "请选择不超过 64 MiB 的图片"
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len(), "图片读取不完整");
    Ok(bytes)
}

fn decode(data: &[u8], size: [u32; 2], expected: Option<ImageFormat>) -> Result<DynamicImage> {
    let format = image::guess_format(data).context("无法识别图片")?;
    ensure!(
        expected.is_none_or(|f| f == format),
        "图片内容与扩展名不匹配"
    );
    fn decode_with(decoder: impl ImageDecoder, [w, h]: [u32; 2]) -> Result<DynamicImage> {
        ensure!(
            decoder.dimensions() == (w, h),
            "需要 {w}×{h} 像素的原尺寸图片"
        );
        DynamicImage::from_decoder(decoder).context("图片解码失败")
    }
    match format {
        ImageFormat::Png => {
            let decoder = PngDecoder::new(Cursor::new(data)).context("PNG 文件损坏")?;
            ensure!(!decoder.is_apng()?, "请选择静态图片");
            decode_with(decoder, size)
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(Cursor::new(data)).context("WebP 文件损坏")?;
            ensure!(!decoder.has_animation(), "请选择静态图片");
            decode_with(decoder, size)
        }
        _ => anyhow::bail!("仅支持 PNG 或 WebP 图片"),
    }
}

impl Images {
    pub(super) fn len(&self) -> usize {
        self.records.len()
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.keys.contains_key(&index)
    }

    pub(super) fn hash(&self, path: &str) -> Option<&str> {
        self.records.get(path).map(|r| r.sha256.as_str())
    }

    pub(super) fn decode(&self, index: usize) -> Option<DynamicImage> {
        let path = *self.keys.get(&index)?;
        let hash = self.hash(path)?;
        let result = (|| {
            let bytes = read_file(&self.dir.join(hash))?;
            ensure!(digest(&bytes) == hash, "本地图片校验失败");
            decode(&bytes, TARGETS[path].size, None)
        })();
        result
            .inspect_err(|err| eprintln!("无法读取本地图片 {path}：{err}"))
            .ok()
    }

    fn save(&self, root: &Path) -> Result<()> {
        crate::settings::write_json(&root.join(INDEX), &self.records)
            .context("无法保存本地图片索引，请检查剩余空间")?;
        for hash in &self.obsolete {
            if !self.records.values().any(|r| r.sha256 == *hash) {
                let _ = fs::remove_file(self.dir.join(hash));
            }
        }
        Ok(())
    }
}

pub(super) fn load(root: &Path) -> Result<Images> {
    let mut images = Images {
        dir: root.join("images"),
        ..Default::default()
    };
    let file = match File::open(root.join(INDEX)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(images),
        other => other.context("无法读取本地图片索引")?,
    };
    ensure!(file.metadata()?.len() <= LIMIT, "本地图片索引过大");
    let records: BTreeMap<String, Record> =
        serde_json::from_reader(file.take(LIMIT)).context("本地图片索引损坏")?;
    for (path, record) in records {
        if !valid_hash(&record.sha256) {
            continue;
        }
        if let Some((key, target)) = TARGETS.get_key_value(&path)
            && target.base == record.replaces
            && images.dir.join(&record.sha256).is_file()
        {
            images.keys.insert(target.art.texture, key);
            images.records.insert(path, record);
        } else {
            images.obsolete.insert(record.sha256);
        }
    }
    Ok(images)
}

fn format(file: &Path) -> Result<ImageFormat> {
    let ext = file
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    Ok(match ext.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        "zip" => anyhow::bail!("请单独选择一个 ZIP，不能与图片混选"),
        _ => anyhow::bail!("请选择 PNG 或 WebP 图片"),
    })
}

fn identify(file: &Path) -> Result<Option<(&'static str, &'static Target)>> {
    let Some(id) = file.file_stem().and_then(|s| s.to_str()) else {
        return Ok(None);
    };
    let mut matches = TARGETS
        .iter()
        .filter(|(_, t)| t.art.resource.eq_ignore_ascii_case(id));
    let first = matches.next();
    ensure!(matches.next().is_none(), "图片编号不唯一");
    Ok(first.map(|(key, t)| (key.as_str(), t)))
}

pub(super) fn import(root: &Path, edit: &custom::Edit) -> Result<Images> {
    let mut images = load(root)?;
    fs::create_dir_all(&images.dir).context("无法创建本地图片目录")?;
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    for i in 0..edit.len() {
        let (index, data) = match edit {
            custom::Edit::Apply(review) => {
                let entry = &review.items[i];
                (entry.art.texture, Some(entry.bytes.as_slice()))
            }
            custom::Edit::Reset(keys) => (keys[i], None),
        };
        let art = custom::asset(index).context("不能修改此素材")?;
        let (path, target) = TARGETS
            .get_key_value(&art.path.replace('\\', "/"))
            .context("未找到对应的重制素材")?;
        let path = path.as_str();
        ensure!(
            seen.insert(target.art.texture),
            "一次只能选一张相同编号的图片"
        );
        let replaces = target.base;
        if let Some(old) = images.records.remove(path) {
            images.obsolete.insert(old.sha256);
            images.keys.remove(&target.art.texture);
        }
        let Some(data) = data else { continue };
        let hash = digest(data);
        if hash != replaces {
            let tmp = Temporary(images.dir.join(format!("{}.tmp", target.art.texture)));
            let mut output = File::create(&tmp.0)?;
            output.write_all(data)?;
            output.sync_all()?;
            pending.push((tmp, images.dir.join(&hash)));
            images.records.insert(
                path.to_owned(),
                Record {
                    sha256: hash,
                    replaces: replaces.to_owned(),
                },
            );
            images.keys.insert(target.art.texture, path);
        }
    }
    for (tmp, dest) in pending {
        fs::rename(&tmp.0, dest).context("无法保存图片，请检查剩余空间")?;
    }
    images.save(root)?;
    Ok(images)
}
