//! A batch commits by replacing one index. ZIP member names are never used as
//! destination paths. Old layers stay usable until the entire batch is verified.
use super::*;
use std::{fs::File, io::Write, sync::mpsc::Sender};
use zip::{ZipArchive, result::ZipError};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Progress {
    pub part: usize,
    pub parts: usize,
    pub done: usize,
    pub total: usize,
    pub free_bytes: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub added: usize,
    pub skipped: usize,
    pub outdated: usize,
}

const INDEX: &str = "library.json";

pub(super) fn read_index(root: &Path) -> Result<Vec<Entry>> {
    let file = match File::open(root.join(INDEX)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    ensure!(
        file.metadata()?.len() <= MAX_MANIFEST,
        "已安装的高清清单过大"
    );
    Ok(serde_json::from_reader(std::io::BufReader::new(file))?)
}

struct Task {
    part: usize,
    member: String,
    entry: Entry,
}

#[derive(Default)]
struct Batch {
    archives: Vec<ZipArchive<File>>,
    tasks: BTreeMap<(usize, u32), Task>,
    outdated: usize,
}

// Legacy ZIPs have no release date inside. Use only the exact distribution
// pattern as a display hint. Filename metadata never authorizes a file or path.
fn distribution_date(path: &Path, scale: u32) -> Option<u32> {
    let name = path.file_name()?.to_str()?
        .strip_prefix(&format!("clannad-remake-art-{scale}x-"))?.strip_suffix(".zip")?;
    let (date, suffix) = name.split_once('-')?;
    let (part, total) = suffix.split_once("-of-")?;
    let part: u32 = part.parse().ok()?;
    let total: u32 = total.parse().ok()?;
    if !(1..=total).contains(&part) || suffix != format!("{part:02}-of-{total:02}") {
        return None;
    }
    crate::updates::date_number(date)
}

impl Batch {
    fn add(&mut self, file: File, path: &Path, catalogue: &Catalogue) -> Result<()> {
        let mut zip = ZipArchive::new(file).context("无法打开 ZIP")?;
        let mut found = false;
        for scale in SCALES {
            for base in ["art-upscaled", "assets/art-upscaled"] {
                let prefix = format!("{base}/{scale}x/");
                let manifest = match zip.by_name(&format!("{prefix}manifest.json")) {
                    Err(ZipError::FileNotFound) => continue,
                    other => {
                        let file = other?;
                        ensure!(file.is_file() && file.size() <= MAX_MANIFEST, "清单无效");
                        Manifest::read(file, scale)?
                    }
                };
                let date = match manifest.release_version.as_deref() {
                    Some(version) => crate::updates::date_number(version),
                    None => distribution_date(path, scale),
                };
                let mut checked = std::collections::HashSet::new();
                for (source, id) in &manifest.source_map {
                    let Some(entry) = manifest.results.get(id) else {
                        continue;
                    };
                    // A split ZIP may carry the full manifest but only some files.
                    let member = format!("{prefix}{}", entry.path.display());
                    let image = match zip.by_name(&member) {
                        Err(ZipError::FileNotFound) => continue,
                        other => other?,
                    };
                    found = true;
                    ensure!(
                        image.is_file()
                            && !image.encrypted()
                            && entry.usable(scale)
                            && image.size() == entry.bytes,
                        "图片条目无效或长度错误"
                    );
                    let Some(index) = catalogue.resolve(source, entry) else {
                        self.outdated += 1;
                        continue;
                    };
                    let key = (index, entry.scale.unwrap_or(scale));
                    if !checked.insert((id, index)) {
                        continue;
                    }
                    if let Some(prior) = self.tasks.get(&key) {
                        ensure!(
                            prior.entry.sha256 == entry.sha256,
                            "所选资源包中同一图片有不同版本，请选择同一批次的分包"
                        );
                        continue;
                    }
                    let mut entry = entry.clone();
                    entry.release_date = date;
                    entry.scale = Some(key.1);
                    entry.path = PathBuf::from(format!("{}.webp", entry.sha256));
                    self.tasks.insert(
                        key,
                        Task {
                            part: self.archives.len(),
                            member,
                            entry,
                        },
                    );
                }
            }
        }
        ensure!(found, "未找到匹配清单的 2× 或 4× 高清图片");
        self.archives.push(zip);
        Ok(())
    }
}

// Files in this private staging directory can be discarded on cancellation or
// error. Never remove user-selected ZIPs or files in manual install directories.
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
fn available_space(root: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut bytes = 0;
    // Both buffers live through the call. Only request space available to this user.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(bytes)
}

#[cfg(not(windows))]
fn available_space(root: &Path) -> std::io::Result<u64> {
    let stat = rustix::fs::statvfs(root)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

fn install(
    paths: &[PathBuf],
    catalogue: &Catalogue,
    root: &Path,
    manual: &[PathBuf],
    cancel: &AtomicBool,
    progress: &Sender<Progress>,
) -> Result<(Pack, Report)> {
    let check = || {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消导入");
        Ok::<_, anyhow::Error>(())
    };
    check()?;
    fs::create_dir_all(root).context("无法创建高清素材目录")?;
    let root = root.canonicalize()?;
    // A Windows directory cannot be opened and locked like a regular file.
    #[cfg(windows)]
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".import.lock"))?;
    #[cfg(not(windows))]
    let lock = File::open(&root)?;
    lock.try_lock().context("有其他游戏进程正在导入高清素材")?;
    let current = read_index(&root).context("无法读取已安装的高清清单")?;
    let installed = Pack::load(catalogue, &current, &root, manual);
    let mut batch = Batch::default();
    let mut state = Progress {
        parts: paths.len(),
        ..Default::default()
    };
    for (i, path) in paths.iter().enumerate() {
        check()?;
        state.part = i + 1;
        let _ = progress.send(state);
        let file = File::open(path).context("无法读取所选 ZIP")?;
        batch
            .add(file, path, catalogue)
            .with_context(|| format!("第 {} 个 ZIP", i + 1))?;
    }
    ensure!(
        !batch.tasks.is_empty(),
        "所选高清素材与本版游戏不匹配，请使用新版资源包"
    );
    let mut report = Report {
        outdated: batch.outdated,
        ..Default::default()
    };
    let mut entries: BTreeMap<_, _> = current
        .into_iter()
        .map(|e| ((e.input_sha256.clone(), e.scale), e))
        .collect();
    let mut tasks = Vec::new();
    let mut refreshed = false;
    for ((index, scale), task) in batch.tasks {
        check()?;
        // A lower-resolution supplement never displaces a working higher layer.
        // Verify existing files before skipping them so reimport can repair damage.
        if let Some(layer) = installed.slots[index].iter().find(|layer| {
            (layer.entry.scale > Some(scale) || layer.entry.sha256 == task.entry.sha256)
                && layer
                    .bytes()
                    .is_ok_and(|bytes| layer.entry.verify(&bytes).is_ok())
        }) {
            // An unchanged image can belong to a newer release. Record that
            // without decoding it twice or changing the manual install.
            if layer.entry.sha256 == task.entry.sha256
                && task.entry.release_date > layer.entry.release_date
                && layer.path.parent() == Some(root.as_path())
                && let Some(old) = entries.get_mut(&(task.entry.input_sha256.clone(), Some(scale)))
                && old.sha256 == task.entry.sha256
            {
                old.release_date = task.entry.release_date;
                refreshed = true;
            }
            report.skipped += 1;
        } else {
            tasks.push(task);
        }
    }
    if tasks.is_empty() && !refreshed {
        return Ok((installed, report));
    }
    tasks.sort_by_key(|t| t.part);
    let required = tasks.iter().map(|t| t.entry.bytes).sum::<u64>();
    state.free_bytes = available_space(&root).context("无法检查磁盘剩余空间")?;
    ensure!(
        state.free_bytes >= required + MAX_MANIFEST,
        "空间不足，至少需要 {:.1} GB，当前可用 {:.1} GB",
        (required + MAX_MANIFEST) as f64 / 1e9,
        state.free_bytes as f64 / 1e9
    );
    let staging = root.join(format!(".stage-{}", std::process::id()));
    fs::create_dir(&staging).context("无法创建导入临时目录")?;
    let stage = Stage(staging);
    state.total = tasks.len();
    let mut writes = std::collections::BTreeSet::new();
    for task in tasks {
        check()?;
        state.part = task.part + 1;
        let _ = progress.send(state);
        let entry = task.entry;
        let mut bytes = Vec::with_capacity(entry.bytes as usize);
        batch.archives[task.part]
            .by_name(&task.member)?
            .take(entry.bytes + 1)
            .read_to_end(&mut bytes)
            .context("ZIP 内容损坏")?;
        let decoder = entry.verify(&bytes)?;
        image::DynamicImage::from_decoder(decoder).context("高清图片解码失败")?;
        if writes.insert(entry.path.clone()) {
            let mut file = File::create_new(stage.0.join(&entry.path))?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            state.free_bytes = state.free_bytes.saturating_sub(entry.bytes);
        }
        entries.insert((entry.input_sha256.clone(), entry.scale), entry);
        state.done += 1;
    }
    let _ = progress.send(state);
    let entries: Vec<_> = entries.into_values().collect();
    let data = serde_json::to_vec(&entries)?;
    ensure!(data.len() as u64 <= MAX_MANIFEST, "安装清单过大");
    let mut index = File::create_new(stage.0.join(INDEX))?;
    index.write_all(&data)?;
    index.sync_all()?;
    check()?;
    // Blob names are content hashes, so no unverified data can replace an existing
    // image. Publish the index only once every blob is in place.
    for name in writes {
        fs::rename(stage.0.join(&name), root.join(&name))?;
    }
    fs::rename(stage.0.join(INDEX), root.join(INDEX))?;
    let _ = lock.sync_all();
    report.added = state.done;
    Ok((Pack::load(catalogue, &entries, &root, manual), report))
}

pub(crate) fn import_zips(
    paths: &[PathBuf],
    cancel: &AtomicBool,
    progress: &Sender<Progress>,
) -> Result<Report> {
    let _guard = INSTALL.try_lock().map_err(|_| anyhow::anyhow!("正在更新美术资源，请稍后再试"))?;
    let current = installed();
    let (pack, report) = install(
        paths,
        &current.catalogue,
        &managed_root()?,
        &manual_roots(),
        cancel,
        progress,
    )?;
    *INSTALLED.write().unwrap() = Arc::new(pack);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};
    use serde_json::json;
    use std::sync::mpsc;
    use zip::{ZipWriter, write::SimpleFileOptions};

    struct Fixture {
        base: PathBuf,
        catalogue: Catalogue,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }
    impl Fixture {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("hd-test-{name}-{}", std::process::id()));
            fs::create_dir(&base).unwrap();
            let mut catalogue = Catalogue::default();
            for id in ["a", "b"] {
                catalogue.add(
                    &format!("assets/art/test/{id}.png"),
                    &digest(id.as_bytes()),
                    [2, 2],
                );
            }
            catalogue.add("assets/art/test/alias.png", &digest(b"a"), [2, 2]);
            Self { base, catalogue }
        }
        fn root(&self) -> PathBuf {
            self.base.join("installed")
        }
        fn import(&self, paths: &[PathBuf]) -> Result<(Pack, Report)> {
            install(
                paths,
                &self.catalogue,
                &self.root(),
                &[],
                &AtomicBool::new(false),
                &mpsc::channel().0,
            )
        }
        // Full manifest with selectable split contents.
        fn zip(&self, name: &str, scale: u32, parts: &str, fault: &str) -> PathBuf {
            let path = self.base.join(name);
            let mut writer = ZipWriter::new(File::create(&path).unwrap());
            let mut entries = BTreeMap::new();
            let mut sources = BTreeMap::new();
            let prefix = format!("art-upscaled/{scale}x/");
            let options = SimpleFileOptions::default().compression_method(if scale == 4 {
                zip::CompressionMethod::Deflated
            } else {
                zip::CompressionMethod::Stored
            });
            for id in ["a", "b"] {
                let size = 2 * scale;
                let mut cursor = Cursor::new(vec![]);
                RgbaImage::from_pixel(size, size, Rgba([id.as_bytes()[0], 150, 17, 110]))
                    .write_to(&mut cursor, ImageFormat::WebP)
                    .unwrap();
                let bytes = cursor.into_inner();
                let member = if fault == "unsafe" {
                    "../escape.webp".into()
                } else {
                    format!("{id}.webp")
                };
                let sha = if fault == "corrupt" && id == "b" {
                    digest(b"broken")
                } else {
                    digest(&bytes)
                };
                let source = if fault == "stale" {
                    digest(b"old")
                } else {
                    digest(id.as_bytes())
                };
                entries.insert(
                    id,
                    json!({"input_sha256":source,"sha256":sha,
                    "status":"ready","lossless_verified":true, "bytes":bytes.len(),
                    "size":[size,size],"input_size":[2,2],"path":member}),
                );
                sources.insert(format!("assets/art/test/{id}.png"), id);
                if parts.contains(id) {
                    writer
                        .start_file(format!("{prefix}{member}"), options)
                        .unwrap();
                    writer.write_all(&bytes).unwrap();
                }
            }
            writer
                .start_file(format!("{prefix}manifest.json"), options)
                .unwrap();
            serde_json::to_writer(&mut writer,&json!({"format_version":1, "scale":scale,
                "pack_id":format!("clannad-art-animesharp-{scale}x"), "source_map":sources,"results":entries})).unwrap();
            writer.finish().unwrap();
            path
        }
    }

    #[test]
    fn updates_only_date_verified_layers_and_remember_unchanged_images() {
        use Installed::*;
        let f = Fixture::new("release-dates");
        let (pack, _) = f.import(&[f.zip("renamed.zip", 2, "ab", "")]).unwrap();
        assert_eq!(pack.releases(), [Undated, Missing]);
        let low = f.zip("clannad-remake-art-2x-20261214-01-of-03.zip", 2, "ab", "");
        let (pack, report) = f.import(&[low]).unwrap();
        assert_eq!((report.added, report.skipped), (0, 2));
        assert_eq!(pack.releases(), [Dated(20261214), Missing]);
        let high = f.zip("clannad-remake-art-4x-20261219-01-of-10.zip", 4, "ab", "");
        f.import(&[high]).unwrap();
        // Match load_layers: canonical paths on Windows carry the verbatim prefix.
        let root = f.root().canonicalize().unwrap();
        let reopened = Pack::load(&f.catalogue, &read_index(&root).unwrap(), &root, &[]);
        assert_eq!(reopened.releases(), [Missing, Dated(20261219)]);
        for name in [
            "clannad-remake-art-4x-20261214-01-of-03.zip",
            "clannad-remake-art-2x-20260229-01-of-03.zip",
            "clannad-remake-art-2x-20261214-04-of-03.zip",
        ] {
            assert_eq!(distribution_date(Path::new(name), 2), None);
        }
    }

    #[test]
    fn supplement_upgrade_reopen_and_fallback_by_image() {
        let f = Fixture::new("upgrade");
        let low = f.zip("first.zip", 2, "a", "");
        let high = f.zip("another.zip", 4, "b", "");
        let (p, _) = f.import(std::slice::from_ref(&low)).unwrap();
        assert_eq!(
            p.coverage(),
            Coverage {
                total: 2,
                double: 1,
                quad: 0
            }
        );
        assert_eq!(p.decode(0, 16).unwrap().0.dimensions(), (4, 4));
        let (p, r) = f.import(&[high, low]).unwrap();
        assert_eq!((r.added, r.skipped), (1, 1));
        assert_eq!(
            p.coverage(),
            Coverage {
                total: 2,
                double: 1,
                quad: 1
            }
        );
        let (p, _) = f.import(&[f.zip("upgrade.zip", 4, "a", "")]).unwrap();
        assert_eq!(p.coverage().quad, 2);
        let (_, r) = f.import(&[f.zip("lower.zip", 2, "ab", "")]).unwrap();
        assert_eq!((r.added, r.skipped), (0, 2));
        let p = Pack::load(
            &f.catalogue,
            &read_index(&f.root()).unwrap(),
            &f.root().canonicalize().unwrap(),
            &[],
        );
        assert_eq!(p.decode(0, 16).unwrap().1, 4);
        let path = &p.slots[0][0].path;
        fs::write(path, vec![0; fs::metadata(path).unwrap().len() as usize]).unwrap();
        assert_eq!(p.decode(0, 16).unwrap().1, 2);
        assert_eq!(p.coverage().double, 1);
        let (repaired, r) = f.import(&[f.base.join("upgrade.zip")]).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(repaired.decode(0, 16).unwrap().1, 4);
        fs::remove_file(&p.slots[1][0].path).unwrap();
        assert!(p.decode(1, 16).is_err());
        assert_eq!(p.coverage().missing(), 1);
    }

    #[test]
    fn broken_or_cancelled_batches_never_replace_the_live_index() {
        let f = Fixture::new("failure");
        f.import(&[f.zip("good.zip", 2, "a", "")]).unwrap();
        let original = fs::read(f.root().join(INDEX)).unwrap();
        for fault in ["corrupt", "unsafe", "stale"] {
            let path = f.zip(
                &format!("{fault}.zip"),
                4,
                if fault == "unsafe" { "a" } else { "ab" },
                fault,
            );
            assert!(f.import(&[path]).is_err());
            assert_eq!(original, fs::read(f.root().join(INDEX)).unwrap());
        }
        let path = f.zip("cancel.zip", 4, "ab", "");
        assert!(
            install(
                &[path],
                &f.catalogue,
                &f.root(),
                &[],
                &AtomicBool::new(true),
                &mpsc::channel().0
            )
            .is_err()
        );
        assert_eq!(original, fs::read(f.root().join(INDEX)).unwrap());
        assert_eq!(
            fs::read_dir(f.root()).unwrap().count(),
            2 + usize::from(cfg!(windows))
        );
        assert!(!f.base.join("escape.webp").exists());
    }

    #[test]
    fn manual_install_and_import_can_be_combined() {
        let f = Fixture::new("manual");
        let path = f.zip("manual.zip", 4, "a", "");
        ZipArchive::new(File::open(path).unwrap())
            .unwrap()
            .extract(&f.base)
            .unwrap();
        let low = f.zip("part.zip", 2, "ab", "");
        let (pack, r) = install(
            &[low],
            &f.catalogue,
            &f.root(),
            &[f.base.join("art-upscaled")],
            &AtomicBool::new(false),
            &mpsc::channel().0,
        )
        .unwrap();
        assert_eq!(
            pack.coverage(),
            Coverage {
                total: 2,
                double: 1,
                quad: 1
            }
        );
        assert_eq!((r.skipped, r.added), (1, 1));
        assert_eq!(pack.decode(0, 16).unwrap().1, 4);
        assert_eq!(pack.decode(1, 16).unwrap().1, 2);
    }
}
