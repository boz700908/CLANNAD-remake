//! Select packages newest first. A package is useful if at least one of
//! its images is missing or older, regardless of the highest local revision.
use super::*;
use crate::updates::{Catalogue, Kind, Release, version};
use std::collections::HashSet;

// The official builder writes single-disk ZIP32 with no archive comment.
// Fetch just the 22-byte footer and the central directory, never PNG data.
pub(super) fn directory(
    size: u64,
    mut range: impl FnMut(u64, u64) -> Result<Vec<u8>>,
) -> Result<Vec<String>> {
    const INVALID: &str = "美术包目录无效";
    ensure!((23..=PATCH_LIMIT).contains(&size), INVALID);
    let end = size - 22;
    let footer = range(end, size)?;
    ensure!(
        footer.len() == 22
            && footer.starts_with(b"PK\x05\x06\0\0\0\0")
            && footer[8..10] == footer[10..12]
            && footer[20..] == [0, 0],
        INVALID
    );
    let count = u16::from_le_bytes(footer[10..12].try_into()?) as usize;
    let len = u32::from_le_bytes(footer[12..16].try_into()?) as u64;
    let start = u32::from_le_bytes(footer[16..20].try_into()?) as u64;
    ensure!(
        (2..=MAX_COUNT + 1).contains(&count)
            && start > 0
            && start + len == end
            && (46 * count as u64..=1 << 20).contains(&len),
        INVALID
    );
    let bytes = range(start, end)?;
    ensure!(bytes.len() as u64 == len, INVALID);
    let mut rest = bytes.as_slice();
    let mut paths = HashSet::new();
    for _ in 0..count {
        ensure!(rest.len() >= 46 && rest.starts_with(b"PK\x01\x02"), INVALID);
        let field = |i: usize| u16::from_le_bytes([rest[i], rest[i + 1]]) as usize;
        let name_end = 46 + field(28);
        let path = std::str::from_utf8(rest.get(46..name_end).context(INVALID)?)?;
        ensure!(paths.insert(path.to_owned()), INVALID);
        rest = rest
            .get(name_end + field(30) + field(32)..)
            .context(INVALID)?;
    }
    ensure!(rest.is_empty() && paths.remove(INDEX), INVALID);
    Ok(paths.into_iter().collect())
}

fn installed_paths(root: &Path, game: &str) -> Result<Vec<String>> {
    let file = publication::open(root)?;
    ensure!(file.metadata()?.len() <= CACHE_LIMIT, "美术包过大");
    let mut zip = ZipArchive::new(file)?;
    ensure!(
        (2..=MAX_STORED + 1).contains(&zip.len()),
        "美术包文件数量异常"
    );
    let manifest: Manifest = serde_json::from_slice(&read(&mut zip, INDEX, MAX_MANIFEST)?)?;
    ensure!(
        (1..=3).contains(&manifest.schema)
            && manifest.game == game
            && manifest.revision > 0
            && manifest.images.len() + 1 == zip.len(),
        "美术包清单无效"
    );
    let mut paths = Vec::new();
    for image in manifest.images {
        let member = zip.by_name(&image.path)?;
        ensure!(
            member.is_file()
                && (1..=MAX_FILE_BYTES).contains(&member.size())
                && valid_hash(&image.sha256)
                && valid_hash(&image.base_sha256),
            "美术包记录无效"
        );
        paths.push(image.path);
    }
    Ok(paths)
}

fn newer_images(root: &Path) -> HashSet<String> {
    let mut paths = HashSet::new();
    let Some(current) = version(VERSION) else {
        return paths;
    };
    let Some(folders) = root.parent().and_then(|p| fs::read_dir(p).ok()) else {
        return paths;
    };
    for dir in folders.flatten() {
        let name = dir.file_name();
        let Some(game) = name.to_str() else { continue };
        if version(game).is_some_and(|v| v > current)
            && dir.file_type().is_ok_and(|kind| kind.is_dir())
            && let Ok(images) = installed_paths(&dir.path(), game)
        {
            paths.extend(images);
        }
    }
    paths
}

fn needed(local: &Layer, patch: &Release, covered: &HashSet<String>) -> bool {
    let n = patch.revision().unwrap();
    if !patch.delta && n <= local.cumulative {
        return false;
    }
    patch.paths.is_empty()
        || patch.paths.iter().any(|path| {
            !covered.contains(path)
                && local
                    .paths
                    .get(path)
                    .is_none_or(|i| local.entries[i].revision < n)
        })
}

// Also run under the installation lock. The menu may be stale by this point.
pub(super) fn plan(root: &Path, local: &Layer, candidates: Vec<Release>) -> Result<Vec<Release>> {
    let mut covered = newer_images(root);
    let mut pending = Vec::new();
    for mut patch in candidates {
        let n = patch.revision().context("美术包版本无效")?;
        if !needed(local, &patch, &covered) {
            continue;
        }
        // Older cumulative releases and very large feeds lack inline paths.
        // Only request a directory when it can affect the decision.
        if patch.paths.is_empty() && (patch.delta || !covered.is_empty() || local.revision >= n) {
            patch.paths = download::paths(n, patch.bytes)
                .context("无法核对美术包目录，请稍后重试")
                .context(DownloadFailed(n))?;
            if !needed(local, &patch, &covered) {
                continue;
            }
        }
        covered.extend(patch.paths.iter().cloned());
        pending.push(patch);
    }
    Ok(pending)
}

fn update_summary(catalogue: &mut Catalogue, pending: Vec<Release>) {
    if let Some(first) = pending.first() {
        let mut summary = first.clone();
        summary.bytes = pending.iter().map(|p| p.bytes).sum();
        summary.pending = pending;
        catalogue.insert(Kind::Patch, summary);
    } else {
        catalogue.remove(&Kind::Patch);
    }
}

pub(crate) fn filter_updates(mut catalogue: Catalogue) -> Catalogue {
    if let Some(patch) = catalogue.get(&Kind::Patch)
        && let Ok(root) = location()
        && let Ok(local) = package_at(&root)
        && let Ok(pending) = plan(&root, &local, patch.pending.clone())
    {
        update_summary(&mut catalogue, pending);
    }
    catalogue
}

// A manual import must not trigger a network request.
pub(crate) fn refresh(catalogue: &mut Catalogue) {
    if let Some(summary) = catalogue.get_mut(&Kind::Patch)
        && let Some(local) = active()
    {
        let mut pending = std::mem::take(&mut summary.pending);
        let covered = HashSet::new();
        pending.retain(|p| needed(&local, p, &covered));
        update_summary(catalogue, pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn archive(game: &str, paths: &[&str]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        let mut images = Vec::new();
        for path in paths {
            zip.start_file(*path, options).unwrap();
            zip.write_all(b"picture").unwrap();
            images.push(serde_json::json!({
                "path":path, "base_sha256":digest(b"base"), "sha256":digest(b"picture")
            }));
        }
        zip.start_file(INDEX, options).unwrap();
        let manifest = serde_json::json!({"schema":1, "game":game, "revision":1, "images":images});
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn updates_compare_only_directory_without_downloading_images() {
        let files = ["assets/art/c/BG021E.png", "assets/art/c/BG315.png"];
        let data = archive(VERSION, &files);
        let mut requests = Vec::new();
        let size = data.len() as u64;
        let mut got = directory(size, |start, end| {
            requests.push((start, end));
            Ok(data[start as usize..end as usize].to_vec())
        })
        .unwrap();
        got.sort();
        assert_eq!(got, files);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0], (size - 22, size));
        assert_eq!(requests[1].1, size - 22);
        assert_eq!(
            requests[1].0 as usize,
            data.windows(4).position(|w| w == b"PK\x01\x02").unwrap()
        );
        assert!(directory(size, |_, _| Ok(data.clone())).is_err());
        assert!(
            directory(size, |start, end| Ok(data
                [start as usize..end as usize - 1]
                .to_vec()))
            .is_err()
        );
        assert!(
            directory(size, |start, end| {
                let mut segment = data[start as usize..end as usize].to_vec();
                if end != size {
                    segment[28..30].copy_from_slice(&u16::MAX.to_le_bytes());
                }
                Ok(segment)
            })
            .is_err()
        );
    }

    #[test]
    fn updates_only_full_coverage_by_installed_newer_builds_counts() {
        let base = std::env::temp_dir().join(format!("patch-coverage-{}", std::process::id()));
        let root = base.join(VERSION);
        let write = |game: &str, bytes: Vec<u8>| {
            let path = base.join(game);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("active.zip"), bytes).unwrap();
        };
        let a = "assets/art/c/BG021E.png";
        let b = "assets/art/c/BG315.png";
        write("0.1.0", archive("0.1.0", &[a, b]));
        write("99.7.0", b"broken".to_vec());
        write("99.8.0", archive("99.6.0", &[a]));
        let covered = |paths: &[&str]| {
            let mut remote: Release = serde_json::from_value(serde_json::json!({
                "tag": format!("patch-v{VERSION}-2"), "published_at": "2026-12-01",
                "bytes": 100, "sha256": "a".repeat(64), "paths": paths,
            }))
            .unwrap();
            remote.delta = true;
            plan(&root, &Layer::default(), vec![remote])
                .unwrap()
                .is_empty()
        };
        assert!(!covered(&[a, b]));
        write("99.9.0", archive("99.9.0", &[b]));
        assert!(!covered(&[a]));
        write("99.10.0", archive("99.10.0", &[a]));
        assert!(covered(&[a]));
        assert!(covered(&[a, b]));
        fs::remove_file(base.join("99.9.0/active.zip")).unwrap();
        assert!(!covered(&[a, b]));
        fs::remove_dir_all(base).unwrap();
    }
}
