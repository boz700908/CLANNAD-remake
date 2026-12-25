//! Startup availability checks: actual local files plus the player's original installation.
//! Optionally import verified containers into the game directory.
mod background;
mod import;
#[cfg(windows)]
pub(in crate::audio) mod windows;
pub(crate) use import::is_managed as is_imported_audio_directory;
pub use background::BackgroundImport;
mod index;
mod startup;
mod record;
pub use record::{remember, remembered};
use super::{music, original::OriginalAudio, sources};
use index::{Index, Stamp};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

pub const LABELS: [&str; 4] = ["音乐", "角色语音", "音效与环境声", "片头音轨"];
#[derive(Clone, Default, Debug)]
pub struct Progress {
    pub done: [usize; 4],
    pub total: [usize; 4],
    pub active: Option<usize>,
    pub opening_failed: bool,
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
    Found(Result<Vec<PathBuf>, String>),
    Picked(Result<Option<PathBuf>, String>),
}
pub struct Job {
    pub receiver: mpsc::Receiver<Event>,
    pub cancel: Arc<AtomicBool>,
}
impl Job {
    pub fn directory_result(&self) -> Option<Result<Option<PathBuf>, String>> {
        match self.receiver.try_recv() {
            Ok(Event::Picked(result)) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("目录选择窗口已中断，请重新选择。".into()))
            }
            Ok(_) => Some(Err("目录选择窗口返回了无效结果，请重新选择。".into())),
        }
    }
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
        .is_none_or(|p| import::is_managed(p))
    {
        let store = import::store().ok();
        // Preserve previous imports for reading, without writing into the app
        // or silently moving files. New imports always target user data.
        #[cfg(target_os = "macos")]
        let legacy = import::legacy_store().ok();
        #[cfg(not(target_os = "macos"))]
        let legacy: Option<PathBuf> = None;
        return import::select_current(saved, store.as_deref(), legacy.as_deref());
    }
    saved
}

pub fn clean_interrupted_import() {
    if let Ok(store) = import::store()
        && import::needs_cleanup(&store)
    {
        std::thread::spawn(move || import::cleanup(&store));
    }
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
            #[cfg(target_os = "macos")]
            let store = match import::store() {
                Ok(store) => Some(store),
                Err(error) if !copy => {
                    // Optional acceleration must not prevent direct, read-only
                    // use of a valid original installation.
                    eprintln!("无法定位用户导入目录：{error}");
                    None
                }
                Err(error) => return Err(failure("无法定位用户导入目录", error)),
            };
            #[cfg(not(target_os = "macos"))]
            let store = Some(import::store().map_err(|e| failure("无法定位 remake 目录", e))?);
            if let Some(store) = &store {
                import::cleanup(store);
            }
            let root = directory.ok_or_else(|| Progress {
                message: "请选择原版游戏安装目录。".into(), ..Default::default()
            })?.canonicalize().map_err(|e|failure("原版游戏位置无法访问，请重新选择。",e))?;
            let roots = sources::local_roots();
            let receipt = (!force).then(|| startup::capture(&root, &roots)).flatten();
            let mut validation =
                startup::Validation::new(cache.as_deref(), &root, automatic, receipt);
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
            let text = if fast {
                clannad_remake::legacy::local_text::Catalogue::load(&root, cancelled)
            } else {
                clannad_remake::local_content::load(&root, cancelled)
            }
            .map_err(|e| {
                failure(
                    "无法读取原版双语文本，请选择包含 dat 的官方中文版目录。",
                    format!("{e:#}"),
                )
            })?;
            if fast {
                // Prepare bindings here so the first voice does not scan directories on the UI thread.
                let provider = if validation.prior.original.is_empty() {
                    None
                } else {
                    Some(
                        OriginalAudio::open_cancellable(&root, &cancellation)
                            .map_err(|e| failure("无法识别所选目录中的原版资源。", e))?,
                    )
                };
                let sources =
                    sources::Sources::verified(roots, Some(root.clone()), false, provider);
                #[cfg(debug_assertions)]
                eprintln!("Original resources: verified metadata unchanged");
                return Ok(Verified {
                    text: Some(text),
                    sources,
                    root: Some(root),
                    plan: None,
                });
            }
            crate::render::original_art::required::verify(&root)
                .map_err(|e| failure("请检查原版游戏的 g00 目录。", format!("{e:#}")))?;
            crate::movie_stream::verify(&root, &cancellation).map_err(|e| {
                failure(
                    "无法读取原版影片，请检查 mov 目录和 FFmpeg。",
                    format!("{e:#}"),
                )
            })?;
            let mut verified = run_check(
                roots,
                Some(root.clone()),
                force,
                if copy { store.as_deref() } else { None },
                Some(validation),
                &cancellation,
                |progress| {
                    let _ = sender.send(Event::Progress(progress.clone()));
                },
                &requirements(),
            )?;
            verified.text = Some(text);
            verified.root = Some(root);
            if let Some(plan) = &mut verified.plan {
                plan.add_local_content()
                    .map_err(|e| failure("无法准备原版资源加速", e))?;
            }
            Ok(verified)

        })();
        if !cancellation.load(Ordering::Relaxed) {
            let _ = sender.send(Event::Finished(outcome));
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
        .any(|root| match fs::read_dir(root.join("assets/audio")) {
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
    let mut opening_audio = sources::OpeningAudio::LocalFirst;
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
                    Err(_) if item.group == 3 => {
                        // A bad loose OP must not mask a working soundtrack in the movie.
                        opening_audio = sources::OpeningAudio::OriginalOnly;
                        missing.push(item);
                    }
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
    let root = match directory.canonicalize().and_then(|path| {
        if path.is_dir() {
            Ok(path)
        } else {
            Err(io::Error::other("请选择文件夹，而不是文件"))
        }
    }) {
        Ok(root) => root,
        Err(error) => {
            progress.message = "原版游戏位置无法访问，请重新选择。".into();
            record(&mut progress, format!("{}：{error}", directory.display()));
            return Err(progress);
        }
    };
    next.source = Some(root.clone());
    let original = match OriginalAudio::open_cancellable(&root, cancel) {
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
            let stamp = Stamp::read(path)?;
            let mut signature = Sha256::new();
            for item in &items {
                signature.update(item.id.as_bytes());
                signature.update([0]);
            }
            if group == 0 {
                signature.update(include_str!("../../assets/audio/music-loops.json").as_bytes());
            }
            let entry = (stamp.clone(), format!("{:x}", signature.finalize()));
            if cache.original.get(path) != Some(&entry) || (cfg!(target_os = "macos") && group == 3) {
                for item in &items {
                    import::interrupted(cancel)?;
                    if let Err(e) = check_binding(&original, item, cancel) {
                        if item.group != 3 {
                            return Err(io::Error::new(e.kind(), format!("{}：{e}", item.id)));
                        }
                        import::interrupted(cancel)?;
                        // The video is checked independently. Accept the movie without
                        // sound for this session, but retry its audio on the next launch.
                        opening_audio = sources::OpeningAudio::Silent;
                        progress.opening_failed = true;
                    }
                }
                stamp.ensure_same(path)?;
            }
            if group != 3 || opening_audio != sources::OpeningAudio::Silent {
                next.original.insert(path.to_owned(), entry);
            }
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
        progress.message = "资源核验未通过，请展开详情检查缺失、损坏或版本问题。".into();
        return Err(progress);
    }
    if opening_audio != sources::OpeningAudio::LocalFirst {
        // Retry a failed OP track on the next launch.
        next.startup = None;
    }
    next.seal_current();
    save_index(cache_path, &cache, &next);
    let plan = destination
        .filter(|store| import::active(store).and_then(|p| p.canonicalize().ok()).as_ref() != Some(&root))
        .map(|store| background::Plan {
            store: store.to_owned(),
            source: root.clone(),
            roots: roots.clone(),
            force,
            opening_audio,
            files,
            index: next,
        });
    let mut sources = sources::Sources::verified(roots, Some(root.clone()), force, Some(original));
    sources.opening_audio = opening_audio;
    Ok(Verified {
        text: None,
        sources,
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
fn check_binding(original: &OriginalAudio, item: &Required, cancel: &AtomicBool) -> io::Result<()> {
    match item.group {
        0 => original
            .check_nwa(&item.id, true)
            .and_then(|(channels, rate, frames)| {
                let spec = music::specifications()
                    .iter()
                    .find(|s| s.resource == item.id)
                    .unwrap();
                if channels == spec.channels
                    && rate == spec.sample_rate
                    && frames == spec.frame_count
                {
                    Ok(())
                } else {
                    Err(io::Error::other("音轨长度、采样率或声道与受支持版本不符"))
                }
            }),
        1 => original.contains_voice(&item.id).and_then(|found| {
            if found {
                Ok(())
            } else {
                Err(io::Error::other("缺少语音编号"))
            }
        }),
        2 => original.check_nwa(&item.id, false).map(|_| ()),
        _ => check_movie_path(original.opening_path()?, cancel),
    }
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
#[cfg(target_os = "macos")]
fn check_movie_path(path: &Path, cancel: &AtomicBool) -> io::Result<()> {
    // Selection already validates actual decoding of a sample from this file.
    super::original::ffmpeg(path, cancel, super::original::FfmpegPurpose::Decode).map(|_| ())
}

#[cfg(not(target_os = "macos"))]
fn check_movie_path(path: &Path, cancel: &AtomicBool) -> io::Result<()> {
    use std::{process::Stdio, time::Instant};
    let mut child = super::original::ffmpeg(path, cancel, super::original::FfmpegPurpose::Decode)?
        .args(["-nostdin", "-v", "error", "-threads", "1", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-t", "0", "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| io::Error::other(format!("无法启动片头音轨读取工具：{e}")))?;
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
#[cfg(test)]
pub(crate) fn test_verified(root: PathBuf) -> Verified {
    Verified {
        text: None,
        sources: sources::Sources::verified(Vec::new(), Some(root.clone()), false, None),
        root: Some(root),
        plan: None,
    }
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
            _ => {}
        }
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

pub fn find_steam() -> Job {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancellation = Arc::clone(&cancel);
    std::thread::spawn(move || {
        let result = steam_installs(&cancellation);
        if !cancellation.load(Ordering::Relaxed) {
            let _ = sender.send(Event::Found(result));
        }
    });
    Job { receiver, cancel }
}
pub fn choose_directory(
    initial: Option<PathBuf>,
    parent: Option<Arc<winit::window::Window>>,
) -> Job {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancellation = Arc::clone(&cancel);
    // Winit exposes the AppKit window handle only on the main thread. Prepare
    // the parented dialog here (called from the UI) before starting its worker.
    // Rfd dispatches the synchronous macOS panel back to the AppKit main thread.
    #[cfg(all(not(test), target_os = "macos"))]
    let dialog = {
        let mut dialog = rfd::FileDialog::new().set_title("请选择原版游戏安装目录");
        if let Some(window) = &parent {
            dialog = dialog.set_parent(window.as_ref());
        }
        if let Some(path) = initial.as_ref().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(path);
        }
        dialog
    };
    std::thread::spawn(move || {
        // Game-model tests simulate cancellation at the OS boundary. Real
        // native dialogs have separate host integration checks and must never
        // be left waiting for a person by a headless regression run.
        #[cfg(test)]
        let result: Result<Option<PathBuf>, String> = {
            let _ = (initial, parent);
            Ok(None)
        };
        #[cfg(all(not(test), any(windows, target_os = "linux")))]
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut dialog = rfd::FileDialog::new().set_title("请选择原版游戏安装目录");
            if let Some(window) = &parent {
                dialog = dialog.set_parent(window.as_ref());
            }
            if let Some(path) = initial.as_ref().filter(|p| p.is_dir()) {
                dialog = dialog.set_directory(path);
            }
            dialog.pick_folder()
        }))
        .map_err(|_| "无法打开系统文件夹选择器，请手动输入或粘贴路径。".into());
        #[cfg(all(not(test), target_os = "macos"))]
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _parent = parent;
            dialog.pick_folder()
        })).map_err(|_| "无法打开系统文件夹选择器，请手动输入或粘贴路径。".into());
        #[cfg(all(not(test), not(any(windows, target_os = "linux", target_os = "macos"))))]
        let result: Result<Option<PathBuf>, String> = {
            let _ = (initial, parent);
            Err("当前平台的系统文件夹选择尚未接入，请手动输入路径。".into())
        };
        if !cancellation.load(Ordering::Relaxed) {
            let _ = sender.send(Event::Picked(result));
        }
    });
    Job { receiver, cancel }
}

#[derive(Debug)]
enum Value {
    Text(String),
    Map(Vec<(String, Value)>),
}
impl Value {
    fn get(&self, name: &str) -> Option<&Value> {
        if let Self::Map(items) = self {
            items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        } else {
            None
        }
    }
    fn text(&self) -> Option<&str> {
        if let Self::Text(s) = self {
            Some(s)
        } else {
            None
        }
    }
}
fn vdf(text: &str) -> Result<Value, String> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if c == '/' && chars.peek() == Some(&'/') {
            for c in chars.by_ref() {
                if c == '\n' {
                    break;
                }
            }
            continue;
        }
        if matches!(c, '{' | '}') {
            tokens.push(c.to_string());
            continue;
        }
        if c != '"' {
            return Err("Steam 安装记录格式无法识别。".into());
        }
        let mut value = String::new();
        let mut ended = false;
        while let Some(c) = chars.next() {
            if c == '"' {
                ended = true;
                break;
            }
            if c == '\\' && chars.peek().is_some_and(|c| matches!(c, '\\' | '"')) {
                value.push(chars.next().unwrap());
            } else {
                value.push(c);
            }
        }
        if !ended {
            return Err("Steam 安装记录不完整。".into());
        }
        tokens.push(format!("\0{value}"));
    }
    fn parse(
        tokens: &[String],
        at: &mut usize,
        depth: usize,
        nested: bool,
    ) -> Result<Value, String> {
        if depth > 16 {
            return Err("Steam 安装记录嵌套过深。".into());
        }
        let mut items = Vec::new();
        while let Some(token) = tokens.get(*at) {
            if token == "}" {
                if !nested {
                    return Err("Steam 安装记录括号无效。".into());
                }
                *at += 1;
                return Ok(Value::Map(items));
            }
            let key = token
                .strip_prefix('\0')
                .ok_or("Steam 安装记录键名无效。")?
                .to_string();
            *at += 1;
            let token = tokens.get(*at).ok_or("Steam 安装记录缺少内容。")?;
            *at += 1;
            let value = if token == "{" {
                parse(tokens, at, depth + 1, true)?
            } else {
                Value::Text(
                    token
                        .strip_prefix('\0')
                        .ok_or("Steam 安装记录值无效。")?
                        .into(),
                )
            };
            items.push((key, value));
        }
        if nested {
            return Err("Steam 安装记录不完整。".into());
        }
        Ok(Value::Map(items))
    }
    parse(&tokens, &mut 0, 0, false)
}
fn read_vdf(path: &Path) -> Result<Value, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Steam 安装记录过大。".into());
    }
    vdf(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
}
fn steam_roots(home: &Path, xdg_data: Option<PathBuf>, macos: bool) -> Vec<PathBuf> {
    let mut roots = vec![
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];
    if macos {
        roots.insert(0, home.join("Library/Application Support/Steam"));
    }
    if let Some(data) = xdg_data {
        roots.push(data.join("Steam"));
    }
    roots
}
pub(crate) fn steam_installs(cancel: &AtomicBool) -> Result<Vec<PathBuf>, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("无法定位 Steam 的用户目录。")?;
    let roots = steam_roots(
        &home,
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        cfg!(target_os = "macos"),
    );
    let mut libraries = BTreeSet::new();
    for root in roots {
        if let Ok(path) = root.canonicalize() {
            libraries.insert(path);
        }
        for config in [
            root.join("steamapps/libraryfolders.vdf"),
            root.join("config/libraryfolders.vdf"),
        ] {
            if !config.exists() {
                continue;
            }
            let parsed = read_vdf(&config)?;
            if let Some(Value::Map(items)) = parsed.get("libraryfolders") {
                for (key, value) in items {
                    if !key.bytes().all(|b| b.is_ascii_digit()) {
                        continue;
                    }
                    if let Some(path) = value
                        .text()
                        .or_else(|| value.get("path").and_then(Value::text))
                    {
                        if let Ok(path) = Path::new(path).canonicalize() {
                            libraries.insert(path);
                        }
                    }
                }
            }
        }
    }
    let mut found = BTreeSet::new();
    for library in libraries {
        let apps = library.join("steamapps");
        let Ok(entries) = fs::read_dir(&apps) else {
            continue;
        };
        for (index, entry) in entries.enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("自动查找已取消。".into());
            }
            if index >= 4096 {
                return Err("Steam 游戏库记录过多，请手动选择目录。".into());
            }
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let parsed = read_vdf(&entry.path())?;
            let Some(app) = parsed.get("AppState") else {
                continue;
            };
            let Some(dir) = app.get("installdir").and_then(Value::text) else {
                continue;
            };
            let name = app.get("name").and_then(Value::text).unwrap_or("");
            if !name.eq_ignore_ascii_case("CLANNAD") && !dir.eq_ignore_ascii_case("CLANNAD") {
                continue;
            }
            if !Path::new(dir)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                continue;
            }
            if let Ok(path) = apps.join("common").join(dir).canonicalize() {
                if path.is_dir() {
                    found.insert(path);
                }
            }
        }
    }
    Ok(found.into_iter().collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn directory_results_distinguish_pending_cancelled_and_interrupted_workers() {
        let (sender, receiver) = mpsc::channel();
        let job = Job {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        assert!(job.directory_result().is_none());
        sender.send(Event::Picked(Ok(None))).ok().unwrap();
        assert_eq!(job.directory_result(), Some(Ok(None)));
        sender
            .send(Event::Picked(Ok(Some(PathBuf::from("中文 目录")))))
            .ok()
            .unwrap();
        assert_eq!(
            job.directory_result(),
            Some(Ok(Some(PathBuf::from("中文 目录"))))
        );
        drop(sender);
        assert!(matches!(job.directory_result(),Some(Err(message)) if message.contains("中断")));
    }
    use super::*;
    #[test]
    fn paths_preserve_unicode_spaces_and_are_not_shell_commands() {
        assert_eq!(
            normalize_path(" \"/games/中文 目录/CLANNAD\" ").unwrap(),
            PathBuf::from("/games/中文 目录/CLANNAD")
        );
        assert_eq!(
            normalize_path("/games/$(whoami)").unwrap(),
            PathBuf::from("/games/$(whoami)")
        );
        assert!(normalize_path("\"\"").is_err());
        assert!(normalize_path("a\nb").is_err());
    }
    #[test]
    fn steam_roots_include_native_macos_path_and_preserve_linux_candidates() {
        let home = Path::new("/home/player");
        let xdg = Some(PathBuf::from("/custom data"));
        let linux = steam_roots(home, xdg.clone(), false);
        assert_eq!(
            linux,
            [
                home.join(".steam/steam"),
                home.join(".local/share/Steam"),
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
                PathBuf::from("/custom data/Steam"),
            ]
        );
        let macos = steam_roots(home, xdg, true);
        assert_eq!(macos[0], home.join("Library/Application Support/Steam"));
        assert_eq!(&macos[1..], linux.as_slice());
    }
    #[test]
    fn vdf_accepts_steam_libraries_and_rejects_truncation() {
        let parsed = vdf(
            r#""libraryfolders" { "0" { "path" "/games/Steam Library" "apps" { "324160" "1" } } }"#,
        )
        .unwrap();
        assert_eq!(
            parsed
                .get("libraryfolders")
                .unwrap()
                .get("0")
                .unwrap()
                .get("path")
                .and_then(Value::text),
            Some("/games/Steam Library")
        );
        assert!(vdf(r#""AppState" { "installdir" "CLANNAD""#).is_err());
    }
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
    fn unreadable_opening_track_is_nonblocking_and_not_cached_on_import() {
        let base = std::env::temp_dir().join(format!("clannad-op-audio-{}", std::process::id()));
        let root = base.join("original");
        let store = base.join(import::FOLDER);
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(base.join("assets/audio")).unwrap();
        fs::write(base.join("assets/audio/OP00.ogg"), b"bad local track").unwrap();
        // This is the audio-only check. The startup video gate runs separately.
        fs::write(root.join("OP00_HIGH.wmv"), b"no audio stream").unwrap();
        let cancel = AtomicBool::new(false);
        let mut items = vec![Required {
            group: 3,
            id: "OP00".into(),
            paths: vec!["assets/audio/OP00.ogg".into()],
        }];
        let mut last = Progress::default();
        let verified = run_check(
            vec![base.clone()],
            Some(root.clone()),
            false,
            Some(&store),
            None,
            &cancel,
            |p| last = p.clone(),
            &items,
        )
        .unwrap();
        assert!(last.opening_failed && last.errors.is_empty());
        assert_eq!(
            verified.sources.opening_audio,
            sources::OpeningAudio::Silent
        );
        let plan = verified.plan.unwrap();
        let config = base.join("config.json");
        remember(&config, &plan.source, true).unwrap();
        let imported = plan.copy(&cancel, &config).unwrap();
        assert_eq!(imported.opening_audio, sources::OpeningAudio::Silent);
        let live = import::active(&store).unwrap();
        let saved = remembered(&config).unwrap().unwrap();
        assert_eq!(saved.original_directory.canonicalize().unwrap(), live.canonicalize().unwrap());
        assert!(!saved.import_requested);
        assert_eq!(Index::load(&live.join(INDEX_FILE)).source, Some(live.clone()));
        assert_eq!(
            fs::read(live.join("OP00_HIGH.wmv")).unwrap(),
            b"no audio stream"
        );
        assert!(Index::load(&live.join(INDEX_FILE)).original.is_empty());
        items.push(Required {
            group: 2,
            id: "TRET".into(),
            paths: vec![],
        });
        let Err(progress) = verify_required(vec![], Some(root), true, &cancel, |_| {}, &items)
        else {
            panic!("missing effect must still block startup")
        };
        assert!(progress.opening_failed);
        assert!(progress.errors.iter().any(|s| s.contains("TRET")));
        fs::remove_dir_all(base).unwrap();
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
        let live = store.join("current").canonicalize().unwrap();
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
