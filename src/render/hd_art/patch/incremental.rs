//! A release is an independent set of complete images. Only the on-device
//! cache combines them, keeping one revision and one payload per texture.
use super::*;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

enum Input {
    File(PathBuf),
    Remote(Release),
}

fn temporary(root: &Path, name: &str) -> Result<(Temporary, File)> {
    let path = root.join(name);
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let file = File::create_new(&path)?;
    Ok((Temporary(path), file))
}

fn stage(
    root: &Path,
    input: Input,
    index: usize,
    progress: &Progress,
) -> Result<(Temporary, Layer)> {
    progress.package.store(index + 1, Ordering::Relaxed);
    progress.direct.store(false, Ordering::Relaxed);
    progress.validating.store(false, Ordering::Relaxed);
    progress.advance(0, 1)?;
    let (temp, mut file) = temporary(root, &format!("incoming-{index}.tmp"))?;
    match &input {
        Input::File(path) => {
            let reader = File::open(path).context("无法打开所选 ZIP")?;
            let meta = reader.metadata()?;
            ensure!(meta.is_file(), "请选择一个 ZIP 文件");
            copy(reader, &mut file, meta.len(), progress)?;
        }
        Input::Remote(patch) => {
            download::fetch(
                &mut file,
                progress,
                patch.revision().unwrap(),
                patch.bytes,
                &patch.sha256,
                download::request,
            )?;
        }
    }
    drop(file);
    let layer = Layer::open(File::open(&temp.0)?)?;
    if let Input::Remote(patch) = input {
        ensure!(
            patch.revision() == Some(layer.revision)
                && patch.delta == (layer.cumulative == 0)
                && (patch.paths.is_empty()
                    || (patch.paths.len() == layer.paths.len()
                        && patch.paths.iter().all(|p| layer.paths.contains_key(p)))),
            "下载包的图片目录或版本与发布清单不符"
        );
    }
    layer.validate(progress)?;
    Ok((temp, layer))
}

pub(super) fn install(root: &Path, source: Source, progress: &Progress) -> Result<Layer> {
    let previous = package_at(root)?;
    let inputs: Vec<_> = match source {
        Source::Local(path) => vec![Input::File(path)],
        Source::Archives(paths) => paths.into_iter().map(Input::File).collect(),
        Source::Online(items) => coverage::plan(root, &previous, items)?
            .into_iter()
            .map(Input::Remote)
            .collect(),
        _ => anyhow::bail!("请选择美术更新 ZIP"),
    };
    ensure!(!inputs.is_empty(), "这些图片均已更新");
    progress.packages.store(inputs.len(), Ordering::Relaxed);
    let mut staged = Vec::new();
    let mut layers = vec![previous];
    let mut revisions = std::collections::HashSet::new();
    for (i, input) in inputs.into_iter().enumerate() {
        let (file, layer) = stage(root, input, i, progress)?;
        ensure!(
            revisions.insert(layer.revision),
            "同一批次不能有重复的美术修订号"
        );
        staged.push(file);
        layers.push(layer);
    }
    let mut winners = BTreeMap::<usize, usize>::new();
    let mut cumulative = 0;
    for (i, layer) in layers.iter().enumerate() {
        cumulative = cumulative.max(layer.cumulative);
        for (&texture, entry) in &layer.entries {
            let owner = winners.entry(texture).or_insert(i);
            let existing = &layers[*owner].entries[&texture];
            ensure!(
                entry.revision != existing.revision || entry.sha256 == existing.sha256,
                "同一修订号包含不同版本的图片"
            );
            if entry.revision > existing.revision {
                *owner = i;
            }
        }
    }
    let applied = winners.values().filter(|&&i| i > 0).count();
    ensure!(applied > 0, "这些图片均已更新");
    let (file, mut layer) = if layers.len() == 2
        && applied == winners.len()
        && layers[1].cumulative == cumulative
        && layers[1].entries.len() == applied
    {
        (staged.pop().unwrap(), layers.pop().unwrap())
    } else {
        combine(root, &layers, winners, cumulative, progress)?
    };
    layer.applied = applied;
    layer.images = images::load(root, &layer)?;
    progress.advance(1, 1)?;
    publication::publish(root, &file.0).context("无法保存美术更新")?;
    Ok(layer)
}

// One publish after all checks, including multi-package catch-up. Stream a
// single PNG at a time without transcoding or redistributing historical ZIPs.
fn combine(
    root: &Path,
    layers: &[Layer],
    winners: BTreeMap<usize, usize>,
    cumulative: u32,
    progress: &Progress,
) -> Result<(Temporary, Layer)> {
    ensure!(winners.len() <= MAX_STORED, "本地美术缓存图片数量超限");
    let (temp, file) = temporary(root, "combined.tmp")?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut manifest = Manifest {
        schema: 3,
        game: VERSION.to_owned(),
        revision: 0,
        cumulative: Some(cumulative),
        images: Vec::with_capacity(winners.len()),
    };
    let mut total = 0;
    for (&texture, &owner) in &winners {
        progress.advance(manifest.images.len() as u64, winners.len() as u64)?;
        let source = &layers[owner];
        let entry = &source.entries[&texture];
        let data = source.bytes(entry)?;
        total += data.len() as u64;
        ensure!(total <= CACHE_LIMIT, "本地美术缓存过大");
        writer.start_file(&entry.path, options)?;
        writer.write_all(&data)?;
        manifest.revision = manifest.revision.max(entry.revision);
        manifest.images.push(Picture {
            path: entry.path.clone(),
            sha256: entry.sha256.clone(),
            base_sha256: TARGETS[&entry.path].base.to_owned(),
            revision: Some(entry.revision),
        });
    }
    writer.start_file(INDEX, options)?;
    serde_json::to_writer(&mut writer, &manifest)?;
    writer.finish()?.sync_all()?;
    let layer = Layer::read_archive(File::open(&temp.0)?, true)?;
    Ok((temp, layer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(root: &Path, revision: u32, paths: &[&str], schema: u8) -> (PathBuf, Release) {
        let file = root.join(format!("release-{revision}.zip"));
        let mut writer = ZipWriter::new(File::create(&file).unwrap());
        let options = SimpleFileOptions::default();
        let mut pictures = Vec::new();
        for &path in paths {
            let target = &TARGETS[path];
            let [w, h] = target.size;
            let mut data = Cursor::new(Vec::new());
            RgbaImage::from_pixel(w, h, image::Rgba([revision as u8, 11, 22, 255]))
                .write_to(&mut data, image::ImageFormat::Png)
                .unwrap();
            writer.start_file(path, options).unwrap();
            writer.write_all(data.get_ref()).unwrap();
            pictures.push(Picture {
                path: path.into(),
                sha256: digest(data.get_ref()),
                base_sha256: target.base.into(),
                revision: None,
            });
        }
        writer.start_file(INDEX, options).unwrap();
        serde_json::to_writer(
            &mut writer,
            &Manifest {
                schema,
                revision,
                game: VERSION.into(),
                images: pictures,
                cumulative: None,
            },
        )
        .unwrap();
        writer.finish().unwrap();
        let data = fs::read(&file).unwrap();
        let mut release: Release = serde_json::from_value(serde_json::json!({
            "tag": format!("patch-v{VERSION}-{revision}"), "published_at": "2026-12-01",
            "bytes": data.len(), "sha256": digest(&data), "paths": paths,
        }))
        .unwrap();
        release.delta = schema == 2;
        (file, release)
    }

    #[test]
    fn updates_new_revision_replaces_same_image_only_and_survives_restart() {
        let folder = std::env::temp_dir().join(format!("art-new-fix-{}", std::process::id()));
        let root = folder.join(VERSION);
        fs::create_dir_all(&root).unwrap();
        let smallest = |except| {
            TARGETS
                .iter()
                .filter(|(_, t)| Some(t.art.texture) != except)
                .min_by_key(|(_, t)| t.size[0] * t.size[1])
                .unwrap()
                .0
                .as_str()
        };
        let a = smallest(None);
        let b = smallest(Some(TARGETS[a].art.texture));
        let (old_file, old) = fixture(&root, 1, &[a, b], 2);
        let (new_file, new) = fixture(&root, 2, &[b], 2);
        let apply = |path| install_at(&root, Source::Local(path), &Progress::default()).unwrap();
        let first = apply(old_file.clone());
        let todo = coverage::plan(&root, &first, vec![new.clone(), old.clone()]).unwrap();
        assert_eq!(todo.len(), 1);
        assert_eq!(todo[0].revision(), Some(2));
        assert_eq!(apply(new_file).applied, 1);
        let updated = package_at(&root).unwrap();
        assert_eq!(updated.hash(a), first.hash(a));
        assert_ne!(updated.hash(b), first.hash(b));
        let pixel = |layer: &Layer| {
            layer
                .decode(&layer.entries[&layer.paths[b]])
                .unwrap()
                .to_rgba8()
                .get_pixel(0, 0)[0]
        };
        assert_eq!(pixel(&first), 1);
        assert_eq!(pixel(&updated), 2);
        assert!(
            coverage::plan(&root, &updated, vec![new, old])
                .unwrap()
                .is_empty()
        );
        assert!(install_at(&root, Source::Local(old_file), &Progress::default()).is_err());
        assert_eq!(pixel(&package_at(&root).unwrap()), 2);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn updates_incremental_out_of_order_and_atomic_catch_up() {
        let root = std::env::temp_dir()
            .join(format!("art-deltas-{}", std::process::id()))
            .join(VERSION);
        fs::create_dir_all(&root).unwrap();
        let mut targets: Vec<_> = TARGETS.keys().map(String::as_str).collect();
        targets.sort_by_key(|path| {
            let [w, h] = TARGETS[*path].size;
            (w * h, TARGETS[*path].art.texture)
        });
        targets.dedup_by_key(|path| TARGETS[*path].art.texture);
        let [a, b, c] = [targets[0], targets[1], targets[2]];
        let (one, p1) = fixture(&root, 1, &[a, b], 2);
        let (two, p2) = fixture(&root, 2, &[b, c], 2);
        let (three, p3) = fixture(&root, 3, &[b], 2);
        let install = |paths| install_at(&root, Source::selected(paths), &Progress::default());
        let current = install(vec![two.clone()]).unwrap();
        let select = |layer: &Layer, patches| {
            coverage::plan(&root, layer, patches)
                .unwrap()
                .iter()
                .map(|p| p.revision().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            select(&current, vec![p3.clone(), p2.clone(), p1.clone()]),
            [3, 1]
        );
        let merged = install(vec![one.clone()]).unwrap();
        assert_eq!(merged.applied, 1);
        assert_eq!(merged.hash(b), current.hash(b));
        assert_eq!(merged.hash(c), current.hash(c));
        assert!(install(vec![one.clone()]).is_err());
        let verify = |layer: &Layer, revisions: [u32; 3]| {
            for (path, revision) in [a, b, c].into_iter().zip(revisions) {
                let entry = &layer.entries[&layer.paths[path]];
                assert_eq!(entry.revision, revision);
                assert_eq!(
                    layer.decode(entry).unwrap().to_rgba8().get_pixel(0, 0)[0],
                    revision as u8
                );
            }
        };
        let restored = package_at(&root).unwrap();
        verify(&restored, [1, 2, 2]);
        assert!(select(&restored, vec![p2.clone(), p1.clone()]).is_empty());
        assert!(Layer::open(File::open(root.join("active.zip")).unwrap()).is_err());
        let broken = root.join("bad.zip");
        fs::write(&broken, b"bad").unwrap();
        assert!(install(vec![three.clone(), broken]).is_err());
        verify(&package_at(&root).unwrap(), [1, 2, 2]);
        assert!(!root.join("incoming-0.tmp").exists());
        let fixed = install(vec![three.clone()]).unwrap();
        verify(&fixed, [1, 3, 2]);
        verify(&restored, [1, 2, 2]);
        let fresh = root.join("fresh");
        let all = install_at(
            &fresh,
            Source::selected(vec![two, three, one]),
            &Progress::default(),
        )
        .unwrap();
        verify(&all, [1, 3, 2]);
        assert_eq!(all.applied, 3);
        let (_, p4) = fixture(&root, 4, &[a, c], 2);
        assert_eq!(select(&Layer::default(), vec![p4, p3, p2, p1]), [4, 3]);
        let (legacy, _) = fixture(&root, 5, &[a], 1);
        let (delta, _) = fixture(&root, 6, &[b], 2);
        let legacy_root = root.join("legacy");
        install_at(&legacy_root, Source::Local(legacy), &Progress::default()).unwrap();
        install_at(&legacy_root, Source::Local(delta), &Progress::default()).unwrap();
        let upgraded = package_at(&legacy_root).unwrap();
        assert_eq!(upgraded.cumulative, 5);
        assert_eq!(upgraded.entries[&upgraded.paths[a]].revision, 5);
        assert_eq!(upgraded.entries[&upgraded.paths[b]].revision, 6);
        fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }
}
