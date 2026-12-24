//! The system picker copies only the selected documents into our private staging
//! directory. Keep it alive until the installer has validated the entire batch.
use super::*;

pub(super) struct Selection {
    dir: PathBuf,
    pub paths: Vec<PathBuf>,
}

impl Drop for Selection {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// The updater accepts a batch of ZIPs. Keep the editor's file modes unchanged.
const PATCH_BATCH: i32 = 4;

pub(super) fn pick(progress: &Progress) -> Result<Selection> {
    let selection = select_files(PATCH_BATCH)?;
    progress.advance(0, 1)?;
    Ok(selection)
}

// None allows ZIP or images in settings. Scene editing takes images only.
pub(super) fn select(many: Option<bool>) -> Result<Selection> {
    select_files(match many {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    })
}

fn select_files(mode: i32) -> Result<Selection> {
    let dir = location()?.join(".selection");
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let mut selected = Selection { dir, paths: vec![] };
    let status = choose(&selected.dir, mode)?;
    ensure!(status != 0, "已取消选择");
    if status == -2 && matches!(mode, 1 | 2) {
        anyhow::bail!("请选择保留原编号的 PNG 或 WebP 图片，不要选择重复文件");
    }
    if status == -2 && mode == PATCH_BATCH {
        anyhow::bail!("请选择一组 ZIP 或一组 PNG、WebP，不能混选或重复选择");
    }
    ensure!(
        status != -2,
        "请选择一个 ZIP 或一组原文件名的 PNG、WebP 图片"
    );
    ensure!(status != -3, "所选文件超过美术更新大小限制");
    ensure!(status > 0, "无法读取所选文件，请检查文件权限和可用空间");
    for item in fs::read_dir(&selected.dir)? {
        let item = item?;
        ensure!(item.file_type()?.is_file(), "请选择美术文件");
        selected.paths.push(item.path());
    }
    ensure!(selected.paths.len() == status as usize, "美术文件不完整");
    selected.paths.sort();
    Ok(selected)
}
fn choose(dir: &Path, mode: i32) -> Result<i32> {
    crate::android_bridge::with_env(|env, activity| {
        let path = env.new_string(dir.to_str().context("无法定位应用目录")?)?;
        Ok(env
            .call_method(
                activity,
                "pickArtPatch",
                "(Ljava/lang/String;I)I",
                &[
                    jni::objects::JValue::Object(&path),
                    jni::objects::JValue::Int(mode),
                ],
            )?
            .i()?)
    })
}

pub(super) fn publish(file: &Path) -> Result<()> {
    let status = crate::android_bridge::with_env(|env, activity| {
        let path = env.new_string(file.to_str().context("无法定位导出文件")?)?;
        Ok(env
            .call_method(
                activity,
                "exportArtFile",
                "(Ljava/lang/String;)I",
                &[jni::objects::JValue::Object(&path)],
            )?
            .i()?)
    })?;
    ensure!(status != 0, "已取消导出");
    ensure!(status > 0, "无法保存文件，请检查可用空间");
    Ok(())
}
