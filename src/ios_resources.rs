// UIKit owns the scoped URL. The runtime owns the checked audio provider.
use crate::audio::setup::{self, Event};
use std::{
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

static TEXT: Mutex<Option<crate::legacy::local_text::Catalogue>> = Mutex::new(None);
pub fn take_text() -> Option<crate::legacy::local_text::Catalogue> {
    TEXT.lock().unwrap_or_else(|e|e.into_inner()).take()
}
static READY: AtomicBool = AtomicBool::new(false);
static CHECKED: AtomicBool = AtomicBool::new(false);
static LEGACY_SOURCE: Mutex<Option<PathBuf>> = Mutex::new(None);
type PickerResult = Result<Option<PathBuf>, String>;
static LEGACY_PICK: Mutex<Option<PickerResult>> = Mutex::new(None);

unsafe extern "C" {
    fn clannad_ios_resource_check() -> bool;
    fn clannad_ios_pick_save_folder(destination: bool);
    fn clannad_ios_release_save_folders();
    fn clannad_ios_resource_status(state: i32, message: *const c_char);
    fn clannad_ios_pack_error(message: *const c_char, damaged: bool);
}

pub fn report_pack_error(error: &anyhow::Error) {
    // A corrupt video bank can affect thousands of adjacent frames.
    static REPORTED: AtomicBool = AtomicBool::new(false);
    if !REPORTED.swap(true, Ordering::Relaxed) {
        let message = CString::new(format!("{error:#}").replace('\0', "")).expect("no NUL");
        let damaged = error.downcast_ref::<std::io::Error>().is_none();
        unsafe { clannad_ios_pack_error(message.as_ptr(), damaged) };
    }
}

pub fn take_legacy_source() -> Option<PathBuf> {
    LEGACY_SOURCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

pub fn choose_legacy_directory(destination: bool) {
    LEGACY_PICK.lock().unwrap_or_else(|e| e.into_inner()).take();
    unsafe { clannad_ios_pick_save_folder(destination) };
}

pub fn release_legacy_directories() {
    unsafe { clannad_ios_release_save_folders() };
}

pub fn take_legacy_pick() -> Option<PickerResult> {
    LEGACY_PICK.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn clannad_ios_save_folder_picked(path: *const c_char, error: *const c_char) {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let result = if !error.is_null() {
        Err(unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned())
    } else if !path.is_null() {
        Ok(Some(PathBuf::from(OsStr::from_bytes(
            unsafe { CStr::from_ptr(path) }.to_bytes(),
        ))))
    } else {
        Ok(None)
    };
    *LEGACY_PICK.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
}

pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// Runs once, after the first frame. The check happens without any UI: the
/// sheet is a report of a failure, not a step to walk through on every launch.
pub fn after_present() {
    if CHECKED.swap(true, Ordering::AcqRel) {
        return;
    }
    unsafe {
        clannad_ios_resource_check();
    }
}

pub fn reopen() {
    READY.store(false, Ordering::Release);
    CHECKED.store(false, Ordering::Release);
}

fn status(state: i32, text: &str) {
    let message = CString::new(text.replace('\0', "")).unwrap();
    unsafe { clannad_ios_resource_status(state, message.as_ptr()) };
}

const GROUPS: [&str; 4] = ["音乐", "语音", "音效", "片头"];
/// Directories whose absence explains an empty group, in the order the runtime
/// looks for them: BGM*.nwa, ZNNNN.ovk, effect *.nwa, and the opening movie.
const GROUP_HINTS: [&str; 4] = [
    "bgm（应有 51 个 BGM*.nwa）",
    "koe（应有 ZNNNN.ovk）",
    "wav（应有音效 .nwa）",
    "mov（应有 OP00_HIGH.wmv 和 SZZC.omv）",
];

/// The wizard only has room for the first few lines, and "Missing original
/// audio: BGM01" alone cannot tell an empty `bgm` folder from a single absent
/// file. Report how many of each group resolved, then the first failures, and
/// write all captured errors to Documents/setup.log.
fn failure_text(progress: &setup::Progress, limit: usize) -> String {
    let counts: Vec<String> = (0..4)
        .map(|g| format!("{} {}/{}", GROUPS[g], progress.done[g], progress.total[g]))
        .collect();
    let mut text = format!("{}\n{}", progress.message, counts.join(" · "));
    for group in 0..4 {
        if progress.total[group] > 0 && progress.done[group] == 0 {
            text.push_str(&format!(
                "\n没有读到{}：确认所选目录里有 {}",
                GROUPS[group], GROUP_HINTS[group]
            ));
        }
    }
    for error in progress.errors.iter().take(limit) {
        text.push('\n');
        text.push_str(error);
    }
    if progress.omitted_errors > 0 {
        text.push_str(&format!(
            "\n另有 {} 条诊断超出记录上限。",
            progress.omitted_errors
        ));
    }
    text
}

fn log_failure(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let documents = crate::asset_data::documents().map_err(std::io::Error::other)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(documents.join("setup.log"))?;
    file.write_all(format!("--- 原版资源核验未通过 ---\n{text}\n").as_bytes())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn clannad_ios_check_directory(path: *const c_char) {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let root = PathBuf::from(OsStr::from_bytes(
        unsafe { CStr::from_ptr(path) }.to_bytes(),
    ));
    std::thread::spawn(move || {
        let config = crate::asset_data::documents()
            .ok()
            .map(|p| p.join("saves/settings.json"));
        let job = setup::check(Some(root.clone()), true, false, config.as_deref());
        let mut last = String::new();
        for event in &job.receiver {
            match event {
                Event::Progress(p) if p.message != last => {
                    status(0, &p.message);
                    last = p.message;
                }
                Event::Finished(Ok(mut verified)) => {
                    *TEXT.lock().unwrap_or_else(|e| e.into_inner()) = verified.text.take();
                    let original = verified.root.clone().unwrap_or_else(|| root.clone());
                    *LEGACY_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(original);
                    setup::install(verified);
                    READY.store(true, Ordering::Release);
                    status(1, "");
                    return;
                }
                Event::Finished(Err(p)) => {
                    let mut text = failure_text(&p, 3);
                    match log_failure(&failure_text(&p, usize::MAX)) {
                        Ok(()) if p.errors.len() > 3 => text.push_str("\n更多诊断见 setup.log。"),
                        Err(error) => eprintln!("无法写入 setup.log：{error}"),
                        _ => {}
                    }
                    status(-1, &text);
                    return;
                }
                _ => {}
            }
        }
        status(-1, "资源核验中断，请重新选择。");
    });
}
