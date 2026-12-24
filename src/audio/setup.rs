//! Startup availability checks: actual local files plus the player's original installation.
//! Optionally import verified containers into the game directory.
mod background;
mod import;
pub use background::BackgroundImport;
mod index;
mod startup;
use super::{music, original::OriginalAudio, sources};
use index::{Index, OpenDocument, Stamp};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub const LABELS: [&str; 4] = ["音乐", "角色语音", "音效与环境声", "片头音轨"];
#[derive(Clone, Default, Debug)]
pub struct Progress {
    pub done: [usize; 4],
    pub total: [usize; 4],
    pub active: Option<usize>,
    pub errors: Vec<String>,
    pub message: String,
}
pub struct Verified {
    pub(crate) text: Option<clannad_remake::legacy::local_text::Catalogue>,
    pub(super) sources: sources::Sources,
    pub root: Option<PathBuf>,
    plan: Option<background::Plan>,
}
pub enum Event {
    Progress(Progress),
    Finished(Result<Verified, Progress>),
}
pub struct Job {
    pub receiver: mpsc::Receiver<Event>,
    pub cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Required {
    group: usize,
    id: String,
    paths: Vec<String>,
}
fn requirements() -> Vec<Required> {
    let mut required = Vec::new();
    for spec in music::specifications() {
        required.push(Required {
            group: if spec.resource == "OP00" { 3 } else { 0 },
            id: spec.resource.clone(),
            paths: vec![spec.asset.clone()],
        });
    }
    for &id in super::VOICE_IDS {
        required.push(Required {
            group: 1,
            id: id.into(),
            paths: vec![format!("assets/audio/voice-{id}.ogg")],
        });
    }
    let mut effects: BTreeSet<_> = super::EFFECT_IDS.iter().copied().collect();
    effects.extend(["TRET", "S00"]);
    for id in effects {
        required.push(Required {
            group: 2,
            id: id.into(),
            paths: super::effect_paths(id),
        });
    }
    required.sort_by_key(|r| r.group);
    required
}

const INDEX_FILE: &str = "audio-validation-v1.json";

// A real read/verification failure supersedes a previous metadata-only success.
// Keep the source so an accelerated copy cannot silently revive its bundled index.
pub(crate) fn invalidate(config: &Path, source: &Path) {
    let invalid = Index {
        source: Some(source.to_owned()),
        ..Default::default()
    };
    if let Err(error) = invalid.save(&config.with_file_name(INDEX_FILE)) {
        eprintln!("原版资源校验记录未能清除：{error}");
    }
}

pub fn startup_directory(saved: Option<PathBuf>) -> Option<PathBuf> {
    if saved
        .as_ref()
        .is_none_or(|p| p.ends_with(Path::new(import::FOLDER).join("current")))
        && let Ok(store) = import::store()
        && store.join("current").is_dir()
    {
        return Some(store.join("current"));
    }
    saved
}

pub fn check(directory: Option<PathBuf>, force: bool, copy: bool, config: Option<&Path>) -> Job {
    begin_check(directory, force, copy, config, false)
}

pub fn startup_check(directory: Option<PathBuf>, force: bool, copy: bool, config: &Path) -> Job {
    begin_check(directory, force, copy, Some(config), !force && !copy)
}

fn begin_check(
    directory: Option<PathBuf>,
    force: bool,
    copy: bool,
    config: Option<&Path>,
    automatic: bool,
) -> Job {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancellation = Arc::clone(&cancel);
    let cache = config.map(|path| path.with_file_name(INDEX_FILE));
    std::thread::spawn(move || {
        let outcome = (|| {
            let store = import::store().map_err(|e| failure("无法定位 remake 目录", e))?;
            import::cleanup(&store);
            let selected = directory.ok_or_else(|| Progress {
                message: "请选择原版游戏安装目录。".into(),
                ..Default::default()
            })?;
            let root = super::original::canonical_directory(&selected)
                .map_err(|e| failure("原版游戏位置无法访问，请重新选择。", e))?;
            #[cfg(target_os = "android")]
            let _guard = crate::android_bridge::attach_worker()
                .map_err(|e| failure("无法访问所选目录", e))?;
            let mut files = crate::movie_stream::Files::find(&root, &cancellation)
                .map_err(|e| failure("请选择完整的原版游戏目录", e))?;
            let roots = sources::local_roots();
            let receipt = (!force)
                .then(|| startup::capture(&root, &roots, &files))
                .flatten();
            let mut validation =
                startup::Validation::new(cache.as_deref(), &root, automatic, receipt);
            validation.provider = files.audio.take();
            let cancelled = || cancellation.load(Ordering::Relaxed);
            let fast = automatic && validation.hit(&cancellation);
            if cancelled() {
                return Err(failure("检查已取消", "已停止当前核验"));
            }
            if !fast {
                let _ = sender.send(Event::Progress(Progress {
                    message: "正在检查原版双语文本、图片和影片…".into(),
                    ..Default::default()
                }));
            }
            let text = clannad_remake::legacy::local_text::Catalogue::read_tables(cancelled, |i| {
                let path = files.file(&root, &format!("dat/text{i:02}.dbs"))?;
                Ok(super::original::open_file(&path)?)
            })
            .and_then(|db| {
                if fast {
                    Ok(db)
                } else {
                    clannad_remake::local_content::validate(db, cancelled)
                }
            })
            .map_err(|e| {
                failure(
                    "无法读取原版双语文本，请选择包含 dat 的官方中文版目录。",
                    format!("{e:#}"),
                )
            })?;
            if fast {
                let provider = if validation.prior.original.is_empty() {
                    None
                } else {
                    Some(
                        validation
                            .provider
                            .unwrap_or_else(|| {
                                OriginalAudio::open_cancellable(&root, &cancellation)
                            })
                            .map_err(|e| failure("无法识别所选目录中的原版资源。", e))?,
                    )
                };
                let mut sources =
                    sources::Sources::verified(roots, Some(root.clone()), false, provider);
                sources.media = files;
                #[cfg(debug_assertions)]
                eprintln!("Original resources: verified metadata unchanged");
                return Ok(Verified {
                    text: Some(text),
                    sources,
                    root: Some(root),
                    plan: None,
                });
            }
            crate::render::original_art::required::verify(&files, &root)
                .map_err(|e| failure("请检查原版游戏的 g00 目录。", format!("{e:#}")))?;
            crate::movie_stream::verify(&files, &root, &cancellation).map_err(|e| {
                failure(
                    "无法读取原版影片，请检查 mov 目录和 FFmpeg。",
                    format!("{e:#}"),
                )
            })?;
            let mut verified = run_check(
                roots,
                Some(root.clone()),
                force,
                copy.then_some(store.as_path()),
                Some(validation),
                &cancellation,
                |progress| {
                    let _ = sender.send(Event::Progress(progress.clone()));
                    #[cfg(target_os = "android")]
                    crate::runtime::wake_android();
                },
                &requirements(),
            )?;
            verified.text = Some(text);
            verified.root = Some(root);
            if let Some(plan) = &mut verified.plan {
                plan.add_local_content(&files)
                    .map_err(|e| failure("无法准备原版资源加速", e))?;
            }
            verified.sources.media = files;
            Ok(verified)
        })();
        if !cancellation.load(Ordering::Relaxed) {
            let _ = sender.send(Event::Finished(outcome));
            #[cfg(target_os = "android")]
            crate::runtime::wake_android();
        }
    });
    Job { receiver, cancel }
}
fn failure(message: &str, error: impl ToString) -> Progress {
    Progress {
        message: message.into(),
        errors: vec![error.to_string()],
        ..Default::default()
    }
}
#[cfg(test)]
fn verify_required(
    roots: Vec<PathBuf>,
    directory: Option<PathBuf>,
    force: bool,
    cancel: &AtomicBool,
    report: impl FnMut(&Progress),
    required: &[Required],
) -> Result<Verified, Progress> {
    run_check(
        roots, directory, force, None, None, cancel, report, required,
    )
}

// Most installations use OVK archives. Avoid tens of thousands of failed
// metadata lookups when no loose voice files exist. On an unreadable directory,
// keep the ordinary per-file checks so access errors are still surfaced.
fn may_have_loose_voices(roots: &[PathBuf]) -> bool {
    const PREFIX: &[u8] = b"voice-";
    roots
        .iter()
        .any(|root| match std::fs::read_dir(root.join("assets/audio")) {
            Ok(mut files) => files.any(|file| match file {
                Ok(file) => file
                    .file_name()
                    .as_encoded_bytes()
                    .get(..PREFIX.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(PREFIX)),
                Err(_) => true,
            }),
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        })
}

fn run_check(
    roots: Vec<PathBuf>,
    directory: Option<PathBuf>,
    force: bool,
    destination: Option<&Path>,
    validation: Option<startup::Validation<'_>>,
    cancel: &AtomicBool,
    mut report: impl FnMut(&Progress),
    required: &[Required],
) -> Result<Verified, Progress> {
    let local = sources::Sources::verified(roots.clone(), None, false, None);
    let startup::Validation {
        path: cache_path,
        prior: cache,
        mut next,
        provider,
    } = validation.unwrap_or_default();
    let mut progress = Progress {
        message: "正在检查本地音频…".into(),
        ..Default::default()
    };
    for item in required {
        progress.total[item.group] += 1;
    }
    report(&progress);
    let mut missing = Vec::new();
    if force || roots.is_empty() {
        missing.extend(required);
    } else {
        let loose_voices = may_have_loose_voices(&roots);
        let (local_checks, archived): (Vec<_>, Vec<_>) = required.iter().partition(|item| {
            loose_voices
                || item.group != 1
                || !matches!(
                    item.paths.as_slice(),
                    [path] if path.starts_with("assets/audio/voice-")
                )
        });
        missing = archived;
        // Loose installations can contain over 42,000 small files. Overlap the
        // header reads on cold storage while keeping work and open files bounded.
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let chunk_size = local_checks.len().div_ceil(workers).max(1);
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::channel();
            let local = &local;
            for chunk in local_checks.chunks(chunk_size) {
                let sender = sender.clone();
                let cache = &cache;
                scope.spawn(move || {
                    for &item in chunk {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let result = local.local_path(&item.paths).and_then(|path| {
                            path.map(|path| {
                                let stamp = Stamp::read(&path)?;
                                if cache.local.get(&path) != Some(&stamp) {
                                    check_local(&path)
                                        .and_then(|()| stamp.ensure_same(&path))
                                        .map_err(|e| {
                                            io::Error::new(
                                                e.kind(),
                                                format!("{}：{e}", path.display()),
                                            )
                                        })?;
                                }
                                Ok::<_, io::Error>((path, stamp))
                            })
                            .transpose()
                        });
                        if sender.send((item, result)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            for (index, (item, result)) in receiver.iter().enumerate() {
                progress.active = Some(item.group);
                match result {
                    Ok(Some((path, stamp))) => {
                        next.local.insert(path, stamp);
                        progress.done[item.group] += 1;
                    }
                    Ok(None) => missing.push(item),
                    Err(error) => record(&mut progress, format!("本地音频 {}：{error}", item.id)),
                }
                if index % 256 == 0 {
                    report(&progress);
                }
            }
        });
    }
    missing.sort_unstable_by(|a, b| (a.group, &a.id).cmp(&(b.group, &b.id)));
    if cancel.load(Ordering::Relaxed) {
        progress.message = "检查已取消".into();
        return Err(progress);
    }
    if !progress.errors.is_empty() {
        progress.message = "本地音频存在损坏或读取错误，请修复相应文件。".into();
        return Err(progress);
    }
    if missing.is_empty() {
        next.seal_current();
        save_index(cache_path, &cache, &next);
        return Ok(Verified {
            text: None,
            // Retain a supplied fallback lazily, without touching the original directory.
            sources: sources::Sources::verified(roots, directory, false, None),
            root: None,
            plan: None,
        });
    }
    let Some(directory) = directory else {
        progress.message = "请选择原版游戏安装目录。".into();
        progress.active = None;
        return Err(progress);
    };
    progress.message = "正在定位原版音频资源…".into();
    report(&progress);
    let root = match super::original::canonical_directory(&directory) {
        Ok(root) => root,
        Err(error) => {
            progress.message = "原版游戏位置无法访问，请重新选择。".into();
            record(&mut progress, format!("{}：{error}", directory.display()));
            return Err(progress);
        }
    };
    next.source = Some(root.clone());
    #[cfg(target_os = "android")]
    let _attachment = if super::documents::is_uri(&root) {
        Some(crate::android_bridge::attach_worker().map_err(|e| failure("无法访问所选目录", e))?)
    } else {
        None
    };
    let original = match provider.unwrap_or_else(|| OriginalAudio::open_cancellable(&root, cancel))
    {
        Ok(original) => original,
        Err(error) => {
            progress.message = "无法识别所选目录中的原版资源。".into();
            record(&mut progress, error.to_string());
            return Err(progress);
        }
    };
    progress.message = "正在核验原版音频…".into();
    report(&progress);
    // Verify each physical container once. A voice archive serves many dialogue bindings.
    let mut groups = BTreeMap::new();
    for item in missing {
        if cancel.load(Ordering::Relaxed) {
            return Err(failure("检查已取消", "已停止当前核验"));
        }
        match original.resource_file(item.group, &item.id) {
            Ok((name, path)) => groups
                .entry((item.group, name))
                .or_insert_with(|| (path, Vec::new()))
                .1
                .push(item),
            Err(e) => record(
                &mut progress,
                format!("{}／{}：{e}", LABELS[item.group], item.id),
            ),
        }
    }
    let mut files = Vec::new();
    for ((group, name), (path, items)) in groups {
        let checked = (|| -> io::Result<_> {
            import::interrupted(cancel)?;
            // A SAF open is an IPC round trip. Keep the same descriptor for
            // both metadata checks and the header/table read. The movie tool
            // consumes its own input, and regular paths keep their cheap stat.
            #[cfg(target_os = "android")]
            let mut document = if group != 3 && super::documents::is_uri(path) {
                Some(OpenDocument::new(super::documents::open(path)?)?)
            } else {
                None
            };
            #[cfg(not(target_os = "android"))]
            let mut document: Option<OpenDocument> = None;
            let stamp = match &document {
                Some(doc) => doc.stamp()?,
                None => Stamp::read(path)?,
            };
            let mut signature = Sha256::new();
            for item in &items {
                signature.update(item.id.as_bytes());
                signature.update([0]);
            }
            if group == 0 {
                signature.update(include_str!("../../assets/audio/music-loops.json").as_bytes());
            }
            let entry = (stamp.clone(), format!("{:x}", signature.finalize()));
            if cache.original.get(path) != Some(&entry) {
                if group == 3 {
                    check_movie_path(original.opening_path()?, cancel)?;
                    stamp.ensure_same(path)?;
                } else {
                    let check = |file: &mut File| {
                        if group == 1 {
                            original.check_voices(
                                file,
                                items.iter().map(|item| item.id.as_str()),
                                cancel,
                            )
                        } else {
                            // The NWA filename is the binding ID, so aliases share a header.
                            let item = items[0];
                            check_nwa_binding(file, stamp.bytes, item)
                                .map_err(|e| io::Error::new(e.kind(), format!("{}：{e}", item.id)))
                        }
                    };
                    if let Some(doc) = &mut document {
                        check(&mut doc.file)?;
                        doc.ensure_same(&stamp)?;
                    } else {
                        check(&mut File::open(path)?)?;
                        stamp.ensure_same(path)?;
                    }
                }
            }
            next.original.insert(path.to_owned(), entry);
            Ok(import::Input {
                path: path.to_owned(),
                name,
                stamp,
                movie: group == 3,
            })
        })();
        progress.active = Some(group);
        match checked {
            Ok(file) => {
                files.push(file);
                progress.done[group] += items.len();
            }
            Err(e) => record(
                &mut progress,
                format!("{}／{}：{e}", LABELS[group], path.display()),
            ),
        }
        report(&progress);
    }
    progress.active = None;
    if !progress.errors.is_empty() {
        progress.message = "部分资源未通过核验，请检查所选目录中的文件是否完整。".into();
        return Err(progress);
    }
    next.seal_current();
    save_index(cache_path, &cache, &next);
    let plan = destination
        .filter(|store| store.join("current").canonicalize().ok().as_ref() != Some(&root))
        .map(|store| background::Plan {
            store: store.to_owned(),
            source: root.clone(),
            roots: roots.clone(),
            force,
            files,
            index: next,
        });
    Ok(Verified {
        text: None,
        sources: sources::Sources::verified(roots, Some(root.clone()), force, Some(original)),
        root: Some(root),
        plan,
    })
}

fn save_index(path: Option<&Path>, old: &Index, new: &Index) {
    if old != new
        && let Some(path) = path
        && let Err(e) = new.save(path)
    {
        eprintln!("音频核验索引未能保存：{e}");
    }
}
fn check_nwa_binding(file: &mut File, len: u64, item: &Required) -> io::Result<()> {
    let (channels, rate, frames) = OriginalAudio::check_nwa(file, &item.id, len)?;
    if item.group == 0 {
        let spec = music::specifications()
            .iter()
            .find(|s| s.resource == item.id)
            .ok_or_else(|| io::Error::other("未找到音轨规格"))?;
        if channels != spec.channels || rate != spec.sample_rate || frames != spec.frame_count {
            return Err(io::Error::other("音轨长度、采样率或声道与受支持版本不符"));
        }
    }
    Ok(())
}

fn record(progress: &mut Progress, error: String) {
    if progress.errors.len() < 128 {
        progress.errors.push(error);
    }
}
fn check_local(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    if (header.starts_with(b"OggS") && header[4] == 0 && size >= 27)
        || (header.starts_with(b"RIFF")
            && &header[8..] == b"WAVE"
            && size >= 44
            && u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap())) + 8 <= size)
    {
        Ok(())
    } else {
        Err(io::Error::other("无法识别 Ogg／WAV 音频头"))
    }
}
fn check_movie_path(path: &Path, cancel: &AtomicBool) -> io::Result<()> {
    let mut child = super::original::movie_input(path)?
        .args(["-map", "0:a:0", "-t", "0", "-f", "null", "-"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| io::Error::other(format!("片头音轨检查需要可用的 FFmpeg：{e}")))?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("片头音轨检查已取消或超时"));
        }
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other("片头影片没有可解析的音轨"))
            };
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

impl Verified {
    pub fn will_import(&self) -> bool {
        self.plan.is_some()
    }
}
pub fn install(verified: Verified) -> BackgroundImport {
    sources::install(verified.sources);
    BackgroundImport::new(verified.plan)
}
pub fn check_headless(directory: Option<PathBuf>, force: bool) -> anyhow::Result<()> {
    let directory = if force {
        directory
    } else {
        directory.or_else(|| startup_directory(None))
    };
    let job = check(directory, force, false, None);
    loop {
        match job.receiver.recv_timeout(Duration::from_secs(60))? {
            Event::Progress(_) => continue,
            Event::Finished(Ok(verified)) => {
                install(verified);
                println!(
                    "audio_setup result=passed embedded_original_fallback=disabled text=external movies=external"
                );
                return Ok(());
            }
            Event::Finished(Err(progress)) => {
                anyhow::bail!("{}\n{}", progress.message, progress.errors.join("\n"))
            }
        }
    }
}
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Saved {
    version: u32,
    pub original_directory: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub import_requested: bool,
}
pub fn remembered(path: &Path) -> Result<Option<Saved>, String> {
    let saved: Option<Saved> = crate::settings::read_json(path).map_err(|e| e.to_string())?;
    Ok(saved.filter(|s| s.version == 1))
}
pub fn remember(path: &Path, root: &Path, import_requested: bool) -> Result<(), String> {
    index::write_atomic(
        path,
        &Saved {
            version: 1,
            original_directory: root.to_owned(),
            import_requested,
        },
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn loose_voice_in_a_second_root_is_checked_before_the_archive() {
        let root = std::env::temp_dir().join(format!("clannad-loose-voice-{}", std::process::id()));
        let audio = root.join("assets/audio");
        fs::create_dir_all(&audio).unwrap();
        let roots = vec![root.join("absent"), root.clone()];
        let items = [Required {
            group: 1,
            id: "041400260".into(),
            paths: vec!["assets/audio/voice-041400260.ogg".into()],
        }];
        let cancel = AtomicBool::new(false);
        let check = || verify_required(roots.clone(), None, false, &cancel, |_| {}, &items);
        assert!(!may_have_loose_voices(&roots));
        assert!(check().is_err());
        let voice = audio.join("voice-041400260.ogg");
        fs::write(&voice, b"broken").unwrap();
        let Err(error) = check() else {
            panic!("bad loose voice was accepted")
        };
        assert!(!error.errors.is_empty());
        let mut ogg = [0; 27];
        ogg[..4].copy_from_slice(b"OggS");
        fs::write(voice, ogg).unwrap();
        assert!(check().is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn embedded_originals_do_not_bypass_the_setup_gate() {
        let cancel = AtomicBool::new(false);
        let result = verify_required(Vec::new(), None, false, &cancel, |_| {}, &requirements());
        let Err(progress) = result else {
            panic!("embedded bytes bypassed startup");
        };
        assert!(progress.done.iter().all(|n| *n == 0));
        assert!(progress.total[1] > 40_000);
        assert_eq!(progress.message, "请选择原版游戏安装目录。");
    }
    #[test]
    fn every_story_and_conditional_voice_has_external_binding_metadata() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let story: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(root.join("assets/story/opening.json")).unwrap(),
        )
        .unwrap();
        for node in story["nodes"].as_array().unwrap() {
            if let Some(id) = node["voice"].as_str() {
                assert!(super::super::voice_bound(id), "missing voice metadata {id}");
            }
        }
        let score: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(root.join("assets/direction/opening.json")).unwrap(),
        )
        .unwrap();
        for step in score["steps"].as_array().unwrap() {
            if step["kind"] == "voice" {
                let id = step["clip_id"].as_str().unwrap();
                assert!(
                    super::super::voice_bound(id),
                    "missing conditional voice metadata {id}"
                );
            }
        }
    }
    #[test]
    fn mixed_local_and_original_sources_only_require_the_missing_resource() {
        let base =
            std::env::temp_dir().join(format!("clannad-audio-setup-mixed-{}", std::process::id()));
        fs::create_dir_all(base.join("local/assets/audio")).unwrap();
        fs::create_dir_all(base.join("original/任意/音效")).unwrap();
        let mut ogg = vec![0; 27];
        ogg[..4].copy_from_slice(b"OggS");
        fs::write(base.join("local/assets/audio/local.ogg"), ogg).unwrap();
        let mut nwa = vec![0u8; 46];
        nwa[..2].copy_from_slice(&1u16.to_le_bytes());
        nwa[2..4].copy_from_slice(&16u16.to_le_bytes());
        nwa[4..8].copy_from_slice(&22050u32.to_le_bytes());
        nwa[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        nwa[20..24].copy_from_slice(&2u32.to_le_bytes());
        nwa[28..32].copy_from_slice(&1u32.to_le_bytes());
        fs::write(base.join("original/任意/音效/TRET.NWA"), nwa).unwrap();
        let items = vec![
            Required {
                group: 2,
                id: "S00".into(),
                paths: vec!["assets/audio/local.ogg".into()],
            },
            Required {
                group: 2,
                id: "TRET".into(),
                paths: vec!["assets/audio/missing.wav".into()],
            },
        ];
        let cancel = AtomicBool::new(false);
        let result = verify_required(
            vec![base.join("local")],
            Some(base.join("original")),
            false,
            &cancel,
            |_| {},
            &items,
        );
        assert!(result.is_ok());
        let result = verify_required(
            vec![base.join("local")],
            Some(base.join("original")),
            true,
            &cancel,
            |_| {},
            &items,
        );
        assert!(result.is_err());
        let result = verify_required(
            vec![base.join("local")],
            Some(base.join("not-an-install")),
            false,
            &cancel,
            |_| {},
            &items[..1],
        );
        assert!(result.is_ok());
        assert!(result.ok().unwrap().root.is_none());
        let store = base.join(import::FOLDER);
        let run_import = || {
            run_check(
                vec![base.join("local")],
                Some(base.join("original")),
                false,
                Some(&store),
                None,
                &cancel,
                |_| {},
                &items,
            )
            .unwrap()
        };
        let ready = run_import();
        assert!(
            ready
                .sources
                .original()
                .unwrap()
                .unwrap()
                .effect("TRET")
                .unwrap()
                .starts_with(b"RIFF")
        );
        assert!(!store.exists());
        drop(ready);
        let plan = run_import().plan.unwrap();
        let config = base.join("player/audio-sources.json");
        remember(&config, &plan.source, true).unwrap();
        let imported = plan.copy(&cancel, &config).unwrap();
        fs::remove_dir_all(base.join("original")).unwrap();
        let provider = imported.original().unwrap().unwrap();
        assert!(provider.effect("TRET").unwrap().starts_with(b"RIFF"));
        assert!(!store.join("current/S00.nwa").exists());
        let live = store.join("current");
        let saved = remembered(&config).unwrap().unwrap();
        assert_eq!(saved.original_directory, live);
        assert!(!saved.import_requested);
        let restarted = run_check(
            vec![base.join("local")],
            Some(live.clone()),
            false,
            Some(&store),
            None,
            &cancel,
            |_| {},
            &items,
        )
        .unwrap();
        assert_eq!(restarted.root, Some(live));
        assert!(!restarted.will_import());
        fs::remove_dir_all(base).unwrap();
    }
}

pub fn normalize_path(text: &str) -> Result<PathBuf, String> {
    let text = text.trim();
    let text = if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        &text[1..text.len() - 1]
    } else {
        text
    };
    if text.is_empty() || text.contains(['\0', '\r', '\n']) {
        return Err("请输入有效的安装目录路径。".into());
    }
    if let Some(rest) = text.strip_prefix("~/") {
        let home = std::env::var_os("HOME").ok_or("无法定位用户目录，请输入完整路径。")?;
        return Ok(PathBuf::from(home).join(rest));
    }
    Ok(PathBuf::from(text))
}
