use crate::android_bridge::with_env;
use crate::audio::documents;
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv,
    objects::{JClass, JString, JValue},
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

type PickerResult = Result<Option<PathBuf>, String>;
static PICKED: Mutex<Option<PickerResult>> = Mutex::new(None);

pub(super) fn choose(writable: bool) -> Result<()> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take();
    with_env(|env, activity| {
        env.call_method(
            activity,
            "chooseOriginalSaves",
            "(Z)V",
            &[JValue::Bool(writable.into())],
        )?;
        Ok(())
    })
}

pub(super) fn picked() -> Option<PickerResult> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_saveDirectoryPicked(
    mut env: JNIEnv,
    _: JClass,
    uri: JString,
    error: JString,
) {
    let result = (|| {
        let error = String::from(env.get_string(&error).map_err(|e| e.to_string())?);
        if !error.is_empty() {
            return Err(error);
        }
        let uri = String::from(env.get_string(&uri).map_err(|e| e.to_string())?);
        Ok((!uri.is_empty()).then(|| uri.into()))
    })();
    *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
    crate::runtime::wake_android();
}

#[derive(serde::Deserialize)]
struct Entry(String, PathBuf, bool);

fn entries(uri: &Path) -> Result<Vec<Entry>> {
    let data: String = with_env(|env, activity| {
        let uri = env.new_string(uri.to_string_lossy())?;
        let data = env
            .call_method(
                activity,
                "listOriginalSaves",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&uri)],
            )?
            .l()?;
        Ok(String::from(env.get_string(&JString::from(data))?))
    })
    .context("无法读取所选目录，请重新授权")?;
    Ok(serde_json::from_str(&data)?)
}

fn find(entries: &[Entry], name: &str, directory: bool) -> Option<PathBuf> {
    entries
        .iter()
        .find(|entry| entry.2 == directory && entry.0.eq_ignore_ascii_case(name))
        .map(|entry| entry.1.clone())
}

pub(super) struct SourceCopy(PathBuf);

impl SourceCopy {
    pub fn new() -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = documents::private()?.join(format!(
            ".legacy-preview-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SourceCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy(uri: &Path, destination: &Path, limit: u64) -> Result<()> {
    let mut input = documents::open(uri)?.take(limit + 1);
    let mut output = File::create(destination)?;
    ensure!(
        io::copy(&mut input, &mut output)? <= limit,
        "文件超过读取上限"
    );
    Ok(())
}

/// Only the small files needed by the decoder are staged. Portraits are read
/// on demand from the linked game, even for an imported savedata_zh folder.
pub(super) fn copy_source(
    uri: &Path,
    linked: Option<&Path>,
    export: bool,
) -> Result<(SourceCopy, PathBuf)> {
    let selected = entries(uri)?;
    let (installation, files) = if find(&selected, clannad_legacy::ENGINE_EXE, false).is_some() {
        (uri, None)
    } else {
        let root = linked
            .filter(|p| super::is_document_tree(p) && *p != uri)
            .context("请先关联 Steam 中文版原版游戏目录")?;
        (root, Some(entries(root)?))
    };
    let files = files.as_deref().unwrap_or(&selected);
    let exe = find(files, clannad_legacy::ENGINE_EXE, false)
        .context("请选择包含 SiglusEngine_Steam.exe 的原版游戏安装目录")?;
    let staged = SourceCopy::new()?;
    if export {
        let scene = find(files, "SceneZH.pck", false).context("原版目录缺少 SceneZH.pck")?;
        copy(&scene, &staged.path().join("SceneZH.pck"), 64 << 20)?;
    }
    if let Some(data) = find(files, "dat", true)
        && let Some(cg) = find(&entries(&data)?, "mode.cgm", false)
    {
        fs::create_dir(staged.path().join("dat"))?;
        copy(&cg, &staged.path().join("dat/mode.cgm"), 16 << 20)?;
    }
    let saves = if find(&selected, "global.sav", false).is_some() {
        ("savedata_zh", selected)
    } else {
        clannad_legacy::SAVE_DIRS
            .into_iter()
            .filter_map(|name| find(&selected, name, true).map(|uri| (name, uri)))
            .map(|(name, uri)| Ok((name, entries(&uri)?)))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .find(|(_, entries)| find(entries, "global.sav", false).is_some())
            .context("请选择含有 global.sav 的存档目录或其上级目录")?
    };
    let save_dir = staged.path().join(saves.0);
    fs::create_dir(&save_dir)?;
    copy(
        &exe,
        &staged.path().join(clannad_legacy::ENGINE_EXE),
        64 << 20,
    )?;
    for Entry(name, uri, directory) in saves.1 {
        let name = name.to_ascii_lowercase();
        if directory {
            continue;
        }
        if matches!(name.as_str(), "global.sav" | "read.sav") {
            copy(&uri, &save_dir.join(name), 16 << 20)?;
        } else if name
            .strip_suffix(".sav")
            .is_some_and(|stem| stem.len() == 4 && stem.bytes().all(|byte| byte.is_ascii_digit()))
        {
            let target = save_dir.join(name);
            if copy(&uri, &target, 16 << 20).is_err() {
                // Preserve its row as unreadable while allowing other slots through.
                File::create(target)?;
            }
        }
    }
    Ok((staged, installation.to_owned()))
}

pub(super) fn deliver(
    parent: &Path,
    local: &Path,
    game: &Path,
    selected: &Path,
) -> Result<PathBuf> {
    ensure!(
        super::is_document_tree(parent),
        "请通过系统选择器选择导出位置"
    );
    ensure!(
        parent != game && parent != selected,
        "请在原版目录及来源目录外导出"
    );
    with_env(|env, activity| {
        let folder = env.new_string(parent.to_string_lossy())?;
        let saves = env.new_string(local.to_string_lossy())?;
        let value = env
            .call_method(
                activity,
                "exportSaves",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&folder), JValue::Object(&saves)],
            )?
            .l()?;
        Ok(PathBuf::from(String::from(
            env.get_string(&JString::from(value))?,
        )))
    })
    .context("导出或回读失败，请检查文件夹写入权限和可用空间")
}
