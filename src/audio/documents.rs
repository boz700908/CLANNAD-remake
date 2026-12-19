//! Android's document picker grants access to URIs, not filesystem paths.
use super::setup;
use crate::android_bridge::with_env;
use jni::{
    JNIEnv,
    objects::{JClass, JString, JValue},
};
use std::{
    collections::HashSet,
    fs::File,
    io,
    os::fd::FromRawFd,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

static PRIVATE: OnceLock<PathBuf> = OnceLock::new();
static HELPER: OnceLock<PathBuf> = OnceLock::new();
static SELECTION: Mutex<Option<(PathBuf, bool)>> = Mutex::new(None);

pub fn init(app: &android_activity::AndroidApp) -> anyhow::Result<()> {
    PRIVATE
        .set(
            app.internal_data_path()
                .ok_or_else(|| io::Error::other("无法打开应用目录"))?,
        )
        .ok();
    let path = with_env(|env, activity| {
        let obj = env
            .call_method(activity, "openingAudioTool", "()Ljava/lang/String;", &[])?
            .l()?;
        Ok(String::from(env.get_string(&JString::from(obj))?))
    })?;
    HELPER.set(path.into()).ok();
    Ok(())
}
pub(crate) fn private() -> io::Result<&'static Path> {
    PRIVATE
        .get()
        .map(PathBuf::as_path)
        .ok_or_else(|| io::Error::other("应用目录尚未就绪"))
}
pub(crate) fn helper() -> io::Result<&'static Path> {
    HELPER
        .get()
        .map(PathBuf::as_path)
        .ok_or_else(|| io::Error::other("片头音轨读取工具不可用"))
}
pub(crate) fn is_uri(p: &Path) -> bool {
    p.to_str().is_some_and(|s| s.starts_with("content://"))
}

pub(crate) fn open(path: &Path) -> io::Result<File> {
    with_env(|env, activity| {
        let uri = env.new_string(
            path.to_str()
                .ok_or_else(|| io::Error::other("无效文件位置"))?,
        )?;
        let fd = env
            .call_method(
                activity,
                "openOriginalResource",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&uri)],
            )?
            .i()?;
        anyhow::ensure!(fd >= 0, "原版文件无法读取，请检查目录授权");
        // ParcelFileDescriptor.detachFd transfers ownership to Rust.
        Ok(unsafe { File::from_raw_fd(fd) })
    })
    .map_err(io::Error::other)
}
pub(crate) fn walk(
    root: &Path,
    cancel: &AtomicBool,
    artwork: bool,
    mut visit: impl FnMut(&Path, PathBuf) -> io::Result<()>,
) -> io::Result<()> {
    walk_with_metadata(root, cancel, artwork, |name, uri, _| visit(name, uri))
}

pub(crate) fn walk_with_metadata(
    root: &Path,
    cancel: &AtomicBool,
    artwork: bool,
    mut visit: impl FnMut(&Path, PathBuf, Option<(u64, i64)>) -> io::Result<()>,
) -> io::Result<()> {
    let mut pending = vec![(root.to_owned(), 0)];
    let mut visited = HashSet::new();
    while let Some((dir, depth)) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "检查已取消"));
        }
        if !visited.insert(dir.clone()) {
            continue;
        }
        if depth > 16 || visited.len() > 10000 {
            return Err(io::Error::other("请选择具体的原版游戏文件夹"));
        }
        let data: String = with_env(|env, activity| {
            let uri = env.new_string(dir.to_string_lossy())?;
            let obj = env
                .call_method(
                    activity,
                    "listOriginalResources",
                    "(Ljava/lang/String;Z)Ljava/lang/String;",
                    &[JValue::Object(&uri), JValue::Bool(artwork.into())],
                )?
                .l()?;
            Ok(String::from(env.get_string(&JString::from(obj))?))
        })
        .map_err(|_| io::Error::other("无法读取所选目录，请重新授权或将文件保存到手机内部存储"))?;
        type Entry = (String, String, bool, Option<u64>, Option<i64>);
        let entries: Vec<Entry> = serde_json::from_str(&data)?;
        for (name, uri, folder, bytes, modified) in entries {
            if folder {
                pending.push((uri.into(), depth + 1));
            } else {
                let stamp = bytes.zip(modified).filter(|(_, date)| *date > 0);
                visit(Path::new(&name), uri.into(), stamp)?;
            }
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_selectOriginalDirectory(
    mut env: JNIEnv,
    _: JClass,
    root: JString,
    copy: jni::sys::jboolean,
) {
    if let Ok(uri) = env.get_string(&root) {
        let uri = PathBuf::from(String::from(uri));
        if is_uri(&uri) {
            *SELECTION.lock().unwrap_or_else(|e| e.into_inner()) = Some((uri, copy != 0));
            crate::runtime::wake_android();
        }
    }
}

fn display(state: &str, message: &str) -> anyhow::Result<()> {
    with_env(|env, activity| {
        let state = env.new_string(state)?;
        let message = env.new_string(message)?;
        env.call_method(
            activity,
            "originalAudioStatus",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&state), JValue::Object(&message)],
        )?;
        Ok(())
    })
}

#[derive(Default)]
pub(crate) struct Gate {
    presented: bool,
    pub ready: bool,
    job: Option<setup::Job>,
    directory: Option<PathBuf>,
    offer_save_import: bool,
    background: setup::BackgroundImport,
    last_message: String,
}
impl Gate {
    fn config() -> PathBuf {
        private()
            .expect("initialized before game")
            .join("original-audio.json")
    }
    fn start(&mut self, dir: Option<PathBuf>, copy: bool, startup: bool) {
        self.ready = false;
        self.directory = dir.clone();
        self.last_message.clear();
        self.job = Some(if startup {
            setup::startup_check(dir, false, copy, &Self::config())
        } else {
            setup::check(dir, false, copy, Some(&Self::config()))
        });
    }
    pub fn after_present(&mut self, ui: &mut crate::ui::Ui) {
        if !self.presented && ui.title_menu_ready() {
            self.presented = true;
            let saved = setup::remembered(&Self::config()).ok().flatten();
            self.offer_save_import = saved.is_none();
            let copy = saved.as_ref().is_some_and(|s| s.import_requested);
            self.start(
                setup::startup_directory(saved.map(|s| s.original_directory)),
                copy,
                true,
            );
        } else if self.ready
            && let Some(message) = self.background.after_present(&Self::config())
        {
            ui.notify(message);
        }
    }
    pub fn poll(&mut self, ui: &mut crate::ui::Ui, active: bool) -> anyhow::Result<()> {
        // Android can deliver a restored picker result before the first game surface.
        if !self.presented {
            return Ok(());
        }
        if let Some((dir, copy)) = SELECTION.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.start(Some(dir), copy, false);
        }
        if self.ready
            && let Some(error) = super::take_source_failure()
        {
            self.ready = false;
            ui.accessibility_context(active, false);
            self.background = Default::default();
            if let Some(root) = &super::sources::current().original_path {
                setup::invalidate(&Self::config(), root);
            }
            ui.audio = super::Audio::inactive();
            display("error", &error)?;
        }
        let Some(job) = &self.job else { return Ok(()) };
        let mut progress = None;
        let mut result = None;
        loop {
            match job.receiver.try_recv() {
                Ok(setup::Event::Progress(p)) => progress = Some(p),
                Ok(setup::Event::Finished(r)) => {
                    result = Some(r);
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.job = None;
                    display("error", "资源检查已中断，请重新选择目录。")?;
                    return Ok(());
                }
            }
        }
        if let Some(result) = result {
            self.job = None;
            match result {
                Ok(mut v) => {
                    if let Some(db) = v.text.take()
                        && let Err(e) = ui.bind_original(db)
                    {
                        display("error", &format!("原版剧情载入失败：{e:#}"))?;
                        return Ok(());
                    }
                    if let Some(root) = &v.root
                        && let Err(error) = setup::remember(&Self::config(), root, v.will_import())
                    {
                        ui.notify(error);
                    }
                    if let Some(root) = v.root.as_deref().or(self.directory.as_deref()) {
                        ui.legacy_import_source(root);
                        if std::mem::take(&mut self.offer_save_import)
                            && ui.view == crate::ui::View::Title
                        {
                            ui.offer_legacy_import();
                        }
                    }
                    ui.resume_artwork(self.directory.as_deref().filter(|p| is_uri(p)));
                    self.background = setup::install(v);
                    self.ready = true;
                    if active {
                        ui.start_audio();
                    }
                    display("done", "")?;
                }
                Err(p) if self.directory.is_none() && p.errors.is_empty() => {
                    display("welcome", "")?
                }
                Err(p) => {
                    let mut lines = vec![p.message];
                    if self.directory.is_some() {
                        for (i, label) in setup::LABELS.iter().enumerate() {
                            if p.done[i] < p.total[i] {
                                lines.push(format!(
                                    "{label}　已核验 {} / {}",
                                    p.done[i], p.total[i]
                                ));
                            }
                        }
                    }
                    lines.extend(p.errors.into_iter().take(2));
                    display("error", &lines.join("\n"))?;
                }
            }
        } else if let Some(p) = progress
            && self.directory.is_some()
        {
            let lines = setup::LABELS
                .iter()
                .enumerate()
                .map(|(i, l)| format!("{l}　{} / {}", p.done[i], p.total[i]))
                .collect::<Vec<_>>();
            let text = format!("{}\n{}", p.message, lines.join("\n"));
            if self.last_message != text {
                display("checking", &text)?;
                self.last_message = text;
            }
        }
        Ok(())
    }
}
