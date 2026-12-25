//! Standard operating-system text dialogs. Pages supply explicit purpose,
//! initial value and limits; cancellation never changes the page's model.
use super::{Action, FontTarget, Ui, View};
use std::collections::HashMap;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
mod desktop_process;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Timeline,
    Review,
    FontQuery,
    FontSize(FontTarget),
    LegacyPath,
}
struct Pending {
    job: Job,
    target: Target,
    view: View,
    focus: Option<String>,
}
#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
    synchronous_windows: usize,
    #[cfg(test)]
    pub(super) intercept_requests: bool,
}
impl State {
    pub fn active(&self) -> bool {
        self.pending.is_some() || self.synchronous_windows != 0
    }
}

impl Ui {
    pub(super) fn native_window_active(&self) -> bool {
        self.native_input.active()
            || self.artwork.native_window_open()
            || self.legacy_import.native_window_open()
            || self.hd_import.picker_open.load(Ordering::Acquire)
    }
    pub(super) fn begin_native_dialog(&mut self) {
        self.native_input.synchronous_windows += 1;
        self.accessibility_update_suspension();
        self.clear_held_inputs();
    }
    pub(super) fn end_native_dialog(&mut self) {
        self.native_input.synchronous_windows = self
            .native_input
            .synchronous_windows
            .checked_sub(1)
            .expect("native dialog ownership must be paired");
        self.clear_held_inputs();
        self.accessibility_update_suspension();
        self.reset_frame_clock();
    }
    fn native_input_context(&self, action: &Action) -> bool {
        if self.hd_import.help || self.hd_import.prompt.is_some() || self.hd_import.busy() {
            return false;
        }
        let fonts = (self.view == View::Fonts
            || (self.view == View::Settings && self.settings_tab == 5))
            && self.panel.reset.is_none()
            && self.font_color_picker.is_none();
        match action {
            Action::Timeline(super::timeline::Control::Search | super::timeline::Control::SearchIcon) =>
                self.view == View::Timeline,
            Action::ReviewSearch => self.view == View::Continue
                && self.review_group == super::continuation::AFTER_STORY,
            Action::FontSearch => fonts && self.font_dropdown.is_some(),
            Action::FontSizeInput => fonts,
            Action::LegacyImport(super::legacy_import::Control::Focus) =>
                self.native_legacy_path_editable(),
            _ => false,
        }
    }
    fn native_input_spec(&self, action: &Action) -> Option<(Target, Dialog)> {
        if !self.native_input_context(action) {
            return None;
        }

        use super::timeline::Control as Timeline;
        let (target, title, prompt, value, limit) = match action {
            Action::Timeline(Timeline::Search | Timeline::SearchIcon) => (
                Target::Timeline,
                "搜索时间线",
                "搜索场景、人物或台词",
                self.native_timeline_query(),
                80,
            ),
            Action::ReviewSearch => (
                Target::Review,
                "搜索章节",
                "搜索章节、片段或 CG",
                self.native_review_query(),
                80,
            ),
            Action::FontSearch => (
                Target::FontQuery,
                "搜索字体",
                "搜索中文名或英文名",
                self.native_font_query(),
                80,
            ),
            Action::FontSizeInput => (
                Target::FontSize(self.font_edit_target),
                "输入字号",
                "输入要使用的字号",
                (self.font_preferences.size(self.font_edit_target) as u32).to_string(),
                3,
            ),
            Action::LegacyImport(super::legacy_import::Control::Focus) => {
                let (title, prompt) = self.native_legacy_field();
                (
                    Target::LegacyPath,
                    title,
                    prompt,
                    self.native_legacy_path(),
                    4096,
                )
            }
            _ => return None,
        };
        let mut dialog = Dialog::text(title, prompt, value, limit);
        if matches!(
            target,
            Target::Timeline | Target::Review | Target::FontQuery
        ) {
            dialog.confirm = "搜索".into();
        }
        dialog.numeric = matches!(target, Target::FontSize(_));
        Some((target, dialog))
    }
    pub(super) fn native_input_action(&mut self, action: &Action) -> bool {
        // Legacy model/IME tests keep their inline editor. Transaction tests
        // exercise these same production entry points with a queued OS reply.
        #[cfg(test)]
        if !self.native_input.intercept_requests {
            return false;
        }
        let Some((target, dialog)) = self.native_input_spec(action) else {
            // A stale text-field action must not fall through into a hidden
            // inline editor after its page, tab or sheet has been closed.
            return matches!(action,
                Action::Timeline(super::timeline::Control::Search | super::timeline::Control::SearchIcon)
                    | Action::ReviewSearch | Action::FontSearch | Action::FontSizeInput
                    | Action::LegacyImport(super::legacy_import::Control::Focus));
        };
        self.clear_held_inputs();
        let focus = self.accessibility.navigation_focus().map(str::to_owned);
        #[cfg(test)]
        let request: Result<Job, String> = Ok(enqueue(dialog));
        #[cfg(not(test))]
        let request = open(dialog);
        match request {
            Ok(job) => {
                self.native_input.pending = Some(Pending {
                    job,
                    target,
                    view: self.view,
                    focus,
                });
                self.accessibility_update_suspension();
            }
            Err(error) => self.notify(error),
        }
        true
    }
    pub(crate) fn poll_native_input(&mut self) {
        let Some(result) = self
            .native_input
            .pending
            .as_mut()
            .and_then(|pending| pending.job.poll())
        else {
            return;
        };
        let pending = self.native_input.pending.take().unwrap();
        self.begin_native_dialog();
        // Apply while game narration is still suspended. Only the fresh model
        // and restored focus may be announced when ownership returns to us.
        if self.view == pending.view {
            match result {
                Ok(Some(value)) => self.apply_native_input(pending.target, value),
                Ok(None) => {}
                Err(error) => self.notify(error),
            }
            if let Some(focus) = pending.focus {
                self.accessibility_focus(&focus);
            }
        }
        self.end_native_dialog();
    }
    fn apply_native_input(&mut self, target: Target, value: String) {
        match target {
            Target::Timeline => self.apply_native_timeline_query(&value),
            Target::Review => self.apply_native_review_query(value),
            Target::FontQuery => self.apply_native_font_query(value),
            Target::LegacyPath => self.apply_native_legacy_path(value),
            Target::FontSize(target) => match value.parse::<u8>() {
                Ok(size)
                    if (crate::fonts::MIN_FONT_SIZE..=crate::fonts::MAX_FONT_SIZE)
                        .contains(&size) =>
                {
                    self.font_preferences.set_size(target, f32::from(size));
                    self.font_preview_target = Some(target);
                    self.save_font_preferences();
                }
                _ => self.notify(format!(
                    "字号须在 {} 到 {} 之间",
                    crate::fonts::MIN_FONT_SIZE,
                    crate::fonts::MAX_FONT_SIZE
                )),
            },
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Dialog {
    pub title: String,
    pub prompt: String,
    pub value: String,
    pub confirm: String,
    pub max_chars: usize,
    pub numeric: bool,
}
impl Dialog {
    pub fn text(title: &str, prompt: &str, value: String, max_chars: usize) -> Self {
        Self {
            title: title.into(),
            prompt: prompt.into(),
            value,
            confirm: "确定".into(),
            max_chars,
            numeric: false,
        }
    }
    fn validate(&self, value: String) -> Result<String, String> {
        if value.chars().count() > self.max_chars || value.chars().any(char::is_control) {
            return Err("输入内容超出长度限制或含有无效字符".into());
        }
        if self.numeric && (value.is_empty() || !value.chars().all(|ch| ch.is_ascii_digit())) {
            return Err("请输入有效的数字".into());
        }
        Ok(value)
    }
}
pub(crate) type ResultValue = Result<Option<String>, String>;
type Sender = mpsc::Sender<ResultValue>;
static NEXT: AtomicU64 = AtomicU64::new(1);
static WAITING: OnceLock<Mutex<HashMap<u64, Sender>>> = OnceLock::new();
fn waiting() -> &'static Mutex<HashMap<u64, Sender>> {
    WAITING.get_or_init(Default::default)
}
pub(crate) struct Job {
    id: u64,
    dialog: Dialog,
    receive: mpsc::Receiver<ResultValue>,
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    owner: std::sync::Arc<desktop_process::Owner>,
}
impl Job {
    #[cfg(test)]
    pub(super) fn test_dialog(&self) -> &Dialog {
        &self.dialog
    }
    #[cfg(test)]
    pub(super) fn test_answer(&self, result: ResultValue) {
        complete(self.id, result);
    }
    pub fn poll(&mut self) -> Option<ResultValue> {
        match self.receive.try_recv() {
            Ok(Ok(Some(value))) => Some(self.dialog.validate(value).map(Some)),
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("输入窗口已关闭，请重新打开".into())),
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        waiting()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        self.owner.cancel();
    }
}
fn complete(id: u64, result: ResultValue) {
    if let Some(sender) = waiting()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
    {
        let _ = sender.send(result);
    }
    #[cfg(target_os = "android")]
    crate::runtime::wake_android();
}
pub(super) fn enqueue(dialog: Dialog) -> Job {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = mpsc::channel();
    waiting()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, send);
    Job {
        id,
        dialog,
        receive,
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        owner: Default::default(),
    }
}
pub(crate) fn open(dialog: Dialog) -> Result<Job, String> {
    let job = enqueue(dialog);
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    platform_open(
        job.id,
        job.dialog.clone(),
        std::sync::Arc::clone(&job.owner),
    )?;
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    platform_open(job.id, job.dialog.clone())?;
    Ok(job)
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn platform_open(
    id: u64,
    dialog: Dialog,
    owner: std::sync::Arc<desktop_process::Owner>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("native-text-dialog".into())
        .spawn(move || {
            complete(id, desktop(&dialog, &owner));
        })
        .map_err(|_| "无法打开系统输入窗口".to_owned())?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn desktop(dialog: &Dialog, owner: &desktop_process::Owner) -> ResultValue {
    use std::process::Command;
    let mut command = Command::new("powershell.exe");
    command.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        include_str!("native_input/windows.ps1"),
    ]);
    let output = owner
        .output(&mut command, Some(&serde_json::to_vec(dialog).unwrap()))
        .map_err(|_| "系统输入窗口未返回结果".to_owned())?;
    if !output.status.success() {
        return Err("系统输入窗口无法使用".into());
    }
    #[derive(serde::Deserialize)]
    struct Answer {
        accepted: bool,
        value: String,
    }
    let answer: Answer =
        serde_json::from_slice(&output.stdout).map_err(|_| "无法读取输入结果".to_owned())?;
    Ok(answer.accepted.then_some(answer.value))
}
#[cfg(target_os = "macos")]
fn desktop(dialog: &Dialog, owner: &desktop_process::Owner) -> ResultValue {
    use std::process::Command;
    let script = r#"on run argv
try
set answer to display dialog (item 2 of argv) with title (item 1 of argv) default answer (item 3 of argv) buttons {"取消", item 4 of argv} default button 2 cancel button 1
return text returned of answer
on error number -128
error number 1000
end try
end run"#;
    let mut command = Command::new("osascript");
    command.args([
        "-e",
        script,
        "--",
        &dialog.title,
        &dialog.prompt,
        &dialog.value,
        &dialog.confirm,
    ]);
    let output = owner
        .output(&mut command, None)
        .map_err(|_| "无法打开系统输入窗口".to_owned())?;
    if !output.status.success() {
        if String::from_utf8_lossy(&output.stderr).contains("1000") {
            return Ok(None);
        }
        return Err("系统输入窗口无法使用".into());
    }
    Ok(Some(
        String::from_utf8(output.stdout)
            .map_err(|_| "无法读取输入结果".to_owned())?
            .trim_end_matches(['\r', '\n'])
            .into(),
    ))
}
#[cfg(target_os = "linux")]
fn desktop(dialog: &Dialog, owner: &desktop_process::Owner) -> ResultValue {
    use std::process::Command;
    let escaped = dialog
        .prompt
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut command = Command::new("zenity");
    command.args([
        "--entry",
        &format!("--title={}", dialog.title),
        &format!("--text={escaped}"),
        &format!("--entry-text={}", dialog.value),
        &format!("--ok-label={}", dialog.confirm),
        "--cancel-label=取消",
    ]);
    let zenity = owner.output(&mut command, None);
    let output = match zenity {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut command = Command::new("kdialog");
            command.args([
                "--title",
                &dialog.title,
                "--inputbox",
                &dialog.prompt,
                &dialog.value,
            ]);
            owner
                .output(&mut command, None)
                .map_err(|_| "系统输入对话框不可用，请安装 zenity 或 kdialog".to_owned())?
        }
        Err(_) => return Err("无法打开系统输入窗口".into()),
    };
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() {
        return Err("系统输入窗口无法使用".into());
    }
    Ok(Some(
        String::from_utf8(output.stdout)
            .map_err(|_| "无法读取输入结果".to_owned())?
            .trim_end_matches(['\r', '\n'])
            .into(),
    ))
}

#[cfg(target_os = "android")]
fn platform_open(id: u64, dialog: Dialog) -> Result<(), String> {
    use jni::objects::JValue;
    crate::android_bridge::with_env(|env, activity| {
        let title = env.new_string(&dialog.title)?;
        let prompt = env.new_string(&dialog.prompt)?;
        let value = env.new_string(&dialog.value)?;
        let confirm = env.new_string(&dialog.confirm)?;
        env.call_method(
            activity,
            "editGameText",
            "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IZ)V",
            &[
                JValue::Long(id as i64),
                JValue::Object(&title),
                JValue::Object(&prompt),
                JValue::Object(&value),
                JValue::Object(&confirm),
                JValue::Int(dialog.max_chars as i32),
                JValue::Bool(dialog.numeric.into()),
            ],
        )?;
        Ok(())
    })
    .map_err(|_| "无法打开系统输入窗口".to_owned())
}
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_submitGameText(
    mut env: jni::JNIEnv,
    _: jni::objects::JClass,
    id: jni::sys::jlong,
    accepted: jni::sys::jboolean,
    value: jni::objects::JString,
) {
    let result = if accepted == 0 {
        Ok(None)
    } else {
        env.get_string(&value)
            .map(|s| Some(String::from(s)))
            .map_err(|_| "无法读取输入结果".into())
    };
    complete(id as u64, result);
}

#[cfg(target_os = "ios")]
fn platform_open(id: u64, dialog: Dialog) -> Result<(), String> {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn clannad_native_text(
            title: *const c_char,
            prompt: *const c_char,
            value: *const c_char,
            confirm: *const c_char,
            limit: usize,
            numeric: bool,
            ticket: u64,
        );
    }
    let strings = [dialog.title, dialog.prompt, dialog.value, dialog.confirm]
        .into_iter()
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "输入内容无效".to_owned())?;
    unsafe {
        clannad_native_text(
            strings[0].as_ptr(),
            strings[1].as_ptr(),
            strings[2].as_ptr(),
            strings[3].as_ptr(),
            dialog.max_chars,
            dialog.numeric,
            id,
        );
    }
    Ok(())
}
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn clannad_native_text_result(id: u64, status: i32, value: *const std::ffi::c_char) {
    let result = match status {
        0 => Ok(None),
        1 if !value.is_null() => unsafe { std::ffi::CStr::from_ptr(value) }
            .to_str()
            .map(|s| Some(s.into()))
            .map_err(|_| "无法读取输入结果".into()),
        _ => Err("无法打开系统输入窗口".into()),
    };
    complete(id, result);
}
#[cfg(target_os = "horizon")]
fn platform_open(id: u64, dialog: Dialog) -> Result<(), String> {
    use std::ffi::{CStr, CString, c_char};
    unsafe extern "C" {
        fn nxshim_text_input(
            title: *const c_char,
            prompt: *const c_char,
            initial: *const c_char,
            confirm: *const c_char,
            limit: u32,
            numeric: bool,
            output: *mut u8,
            capacity: usize,
        ) -> i32;
    }
    let strings = [dialog.title, dialog.prompt, dialog.value, dialog.confirm]
        .into_iter()
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "输入内容无效".to_owned())?;
    let mut buffer = vec![0u8; dialog.max_chars.saturating_mul(4) + 1];
    let status = unsafe {
        nxshim_text_input(
            strings[0].as_ptr(),
            strings[1].as_ptr(),
            strings[2].as_ptr(),
            strings[3].as_ptr(),
            dialog.max_chars as u32,
            dialog.numeric,
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    complete(
        id,
        match status {
            0 => Ok(None),
            1 => CStr::from_bytes_until_nul(&buffer)
                .ok()
                .and_then(|s| s.to_str().ok())
                .map(|s| Some(s.into()))
                .ok_or("无法读取输入结果".into()),
            _ => Err("无法打开系统键盘".into()),
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn hd_overlay_rejects_previously_valid_font_field_requests() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-hd-owner");
        ui.settings.no_window_animation = true;
        ui.native_input.intercept_requests = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.open_font_browser(FontTarget::Game);
        ui.frame();
        assert!(ui.native_input_spec(&Action::FontSizeInput).is_some());
        assert!(ui.native_input_spec(&Action::FontSearch).is_some());
        ui.hd_import.prompt = Some(super::super::hd_import::Prompt {
            status: super::super::hd_import::Status::Complete(super::super::hd_import::Tier::Double),
            detail: String::new(), sections: vec![], page: 0,
        });
        for action in [Action::FontSizeInput, Action::FontSearch] {
            assert!(ui.native_input_spec(&action).is_none());
            ui.perform(action);
            assert!(!ui.native_window_active());
        }
        assert!(ui.hd_import.prompt.is_some());
        std::fs::remove_dir_all(path).unwrap();
    }

    use super::*;
    #[test]
    fn native_input_errors_stay_visible_and_are_read_after_the_restored_focus() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-errors");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.frame();
        for answer in [
            Err("输入窗口已中断，请重试".into()),
            Ok(Some(
                (u16::from(crate::fonts::MAX_FONT_SIZE) + 1).to_string(),
            )),
        ] {
            let original = ui.font_preferences.size(ui.font_edit_target);
            ui.accessibility_focus("fonts/size/input");
            let (target, dialog) = ui.native_input_spec(&Action::FontSizeInput).unwrap();
            let job = enqueue(dialog);
            let id = job.id;
            let focus = ui.accessibility.navigation_focus().map(str::to_owned);
            ui.native_input.pending = Some(Pending {
                job,
                target,
                view: ui.view,
                focus,
            });
            ui.accessibility_update_suspension();
            ui.accessibility.output.take_recorded();
            complete(id, answer);
            ui.poll_native_input();
            assert_eq!(ui.font_preferences.size(ui.font_edit_target), original);
            let visible = ui
                .toast
                .as_ref()
                .expect("native error must be visible")
                .0
                .clone();
            if cfg!(feature = "accessibility") {
                ui.accessibility_test_complete_speech();
                let spoken: Vec<_> = ui
                    .accessibility
                    .output
                    .take_recorded()
                    .into_iter()
                    .filter_map(|effect| {
                        if let clannad_remake::accessibility::Effect::Speak(text) = effect {
                            Some(text)
                        } else {
                            None
                        }
                    })
                    .collect();
                assert_eq!(
                    spoken.iter().filter(|text| **text == visible).count(),
                    1,
                    "native error was lost or repeated: {spoken:?}"
                );
                assert_eq!(
                    spoken.last(),
                    Some(&visible),
                    "error interrupted the restored focus"
                );
            }
        }
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_dialog_ownership_is_nested_and_preserves_external_suspension() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-window-nesting");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        let story = ui.director.snapshot();
        ui.begin_native_dialog();
        ui.begin_native_dialog();
        assert!(ui.native_window_active());
        assert_eq!(
            ui.accessibility.is_suspended(),
            cfg!(feature = "accessibility")
        );
        ui.perform(Action::Open(View::Extras));
        ui.key_pressed(&winit::keyboard::Key::Named(
            winit::keyboard::NamedKey::Escape,
        ));
        assert_eq!(ui.view, View::Settings);
        ui.end_native_dialog();
        assert!(ui.native_window_active());
        ui.accessibility_suspend(true);
        ui.end_native_dialog();
        assert!(!ui.native_window_active());
        assert_eq!(
            ui.accessibility.is_suspended(),
            cfg!(feature = "accessibility")
        );
        ui.accessibility_suspend(false);
        assert!(!ui.accessibility.is_suspended());
        ui.perform(Action::Open(View::Extras));
        assert_eq!(ui.view, View::Extras);
        assert_eq!(ui.director.snapshot(), story);
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_folder_button_keeps_its_picker_owner_until_the_result_is_consumed() {
        use super::super::legacy_import::Control;
        let (mut ui, path) = super::super::tests::temporary_ui("native-folder-owner");
        ui.settings.no_window_animation = true;
        ui.native_input.intercept_requests = true;
        ui.perform(Action::Open(View::LegacyImport));
        ui.perform(Action::LegacyImport(Control::Import));
        ui.frame();
        ui.perform(Action::LegacyImport(Control::Browse));
        assert!(ui.native_window_active());
        assert!(
            ui.native_input.pending.is_none(),
            "choose folder was replaced by a path editor"
        );
        assert_eq!(
            ui.accessibility.is_suspended(),
            cfg!(feature = "accessibility")
        );
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::LegacyImport);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ui.native_window_active() {
            ui.update();
            assert!(
                std::time::Instant::now() < deadline,
                "cancelled picker never returned ownership"
            );
            std::thread::yield_now();
        }
        ui.frame();
        assert!(!ui.accessibility.is_suspended());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_artwork_picker_returns_through_the_game_update_without_consuming_background_input() {
        use winit::{
            event::MouseButton,
            keyboard::{Key, NamedKey},
        };
        let (mut ui, path) = super::super::tests::temporary_ui("native-artwork-owner");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        ui.select_original_art(true);
        assert!(ui.native_window_active());
        let focus = ui.accessibility.navigation_focus().map(str::to_owned);
        let cursor = ui.cursor;
        ui.pointer_moved((1200., 700.));
        ui.mouse_pressed(MouseButton::Left);
        ui.mouse_released(MouseButton::Left, &[]);
        ui.wheel(-1.);
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert_eq!(ui.cursor, cursor);
        assert_eq!(ui.accessibility.navigation_focus(), focus.as_deref());
        assert!(ui.artwork.native_window_open());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ui.native_window_active() {
            ui.update();
            assert!(
                std::time::Instant::now() < deadline,
                "artwork picker never returned through update"
            );
            std::thread::yield_now();
        }
        assert!(!ui.settings.original_art);
        ui.frame();
        assert!(!ui.accessibility.is_suspended());
        assert_eq!(ui.accessibility.navigation_focus(), focus.as_deref());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_input_template_path_uses_the_same_field_and_commits_to_its_stage() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-template-path");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::LegacyImport));
        ui.perform(Action::LegacyImport(
            super::super::legacy_import::Control::Template,
        ));
        ui.native_input.intercept_requests = true;
        ui.perform(Action::LegacyImport(
            super::super::legacy_import::Control::Focus,
        ));
        let pending = ui
            .native_input
            .pending
            .as_ref()
            .expect("template path did not open a standard dialog");
        let (title, label) = ui.native_legacy_field();
        assert_eq!(pending.job.dialog.title, title);
        assert_eq!(pending.job.dialog.prompt, label);
        complete(pending.job.id, Ok(Some("D:/原版存档/savedata_zh".into())));
        ui.poll_native_input();
        assert_eq!(ui.native_legacy_path(), "D:/原版存档/savedata_zh");
        assert!(!ui.native_input.active());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_input_clear_search_reopens_the_standard_transaction() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-clear-search");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.native_input.intercept_requests = true;
        ui.perform(Action::Timeline(super::super::timeline::Control::Search));
        let id = ui.native_input.pending.as_ref().unwrap().job.id;
        complete(id, Ok(Some("古河".into())));
        ui.poll_native_input();
        assert_eq!(ui.native_timeline_query(), "古河");
        assert!(!ui.text_search_active());
        ui.perform(Action::Timeline(
            super::super::timeline::Control::EraseQuery,
        ));
        let pending = ui
            .native_input
            .pending
            .as_ref()
            .expect("clear search fell back to the inline editor");
        assert!(pending.job.dialog.value.is_empty());
        assert!(!ui.text_search_active());
        complete(pending.job.id, Ok(None));
        ui.poll_native_input();
        assert!(ui.native_timeline_query().is_empty());
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.open_font_browser(FontTarget::Game);
        ui.perform(Action::FontSearch);
        let id = ui.native_input.pending.as_ref().unwrap().job.id;
        complete(id, Ok(Some("Noto".into())));
        ui.poll_native_input();
        assert_eq!(ui.native_font_query(), "Noto");
        assert!(!ui.native_input.active());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_input_freezes_story_and_never_overrides_external_suspension() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-focus-ownership");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.automatic = true;
        // Exercise the shared ownership lifecycle while gameplay is active;
        // real text fields are tested through their own visible page below.
        ui.begin_native_dialog();
        let before = ui.director.snapshot();
        let skip = ui.settings.bindings.get(crate::bindings::Shortcut::Skip)[0].clone();
        let held = super::super::HeldInput::Key(winit::keyboard::PhysicalKey::Code(
            winit::keyboard::KeyCode::ControlLeft,
        ));
        assert!(!ui.hold_skip_input(&skip, held));
        assert!(ui.automatic);
        ui.last_tick = std::time::Instant::now() - std::time::Duration::from_secs(10);
        ui.update();
        assert_eq!(ui.director.snapshot(), before);
        ui.accessibility_suspend(true);
        ui.end_native_dialog();
        assert_eq!(
            ui.accessibility.is_suspended(),
            cfg!(feature = "accessibility")
        );
        ui.accessibility_suspend(false);
        assert!(!ui.accessibility.is_suspended());
        assert!(
            ui.hold_skip_input(&skip, held),
            "normal skip binding stopped working after the dialog"
        );
        ui.clear_held_inputs();
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_dialog_results_preserve_unicode_cancellation_and_request_identity() {
        let dialog = Dialog::text("标题", "提示", "原值".into(), 8);
        let mut job = enqueue(dialog.clone());
        let id = job.id;
        complete(id + 1000, Ok(Some("不属于本请求".into())));
        assert!(job.poll().is_none());
        complete(id, Ok(Some("中文 日本語".into())));
        assert_eq!(job.poll(), Some(Ok(Some("中文 日本語".into()))));
        assert_eq!(dialog.value, "原值");
        let mut number = dialog;
        number.numeric = true;
        assert!(number.validate("12a".into()).is_err());
        assert!(number.validate("20".into()).is_ok());
    }
    #[test]
    fn native_input_commits_only_its_target_and_cancel_restores_focus_and_navigation() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-transaction");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.frame();
        for accepted in [true, false] {
            let input = ui
                .accessibility
                .targets()
                .iter()
                .find(|target| matches!(target.action, Action::FontSizeInput))
                .map(|target| target.id.clone());
            if cfg!(feature = "accessibility") {
                assert!(input.is_some(), "the visible size field must be navigable");
            }
            if let Some(input) = &input {
                ui.accessibility_focus(input);
            }
            let (target, dialog) = ui.native_input_spec(&Action::FontSizeInput).unwrap();
            let old = ui.font_preferences.size(ui.font_edit_target);
            let focus = ui.accessibility.navigation_focus().map(str::to_owned);
            let job = enqueue(dialog);
            let id = job.id;
            ui.native_input.pending = Some(Pending {
                job,
                target,
                view: ui.view,
                focus: focus.clone(),
            });
            ui.accessibility_update_suspension();
            assert!(ui.native_input.active());
            // A refresh of the underlying page must not announce its interim
            // focus before the dialog's saved focus is restored.
            if cfg!(feature = "accessibility") {
                let interim = ui
                    .accessibility
                    .targets()
                    .iter()
                    .find(|target| Some(&target.id) != focus.as_ref())
                    .unwrap()
                    .id
                    .clone();
                ui.accessibility_select(interim, false);
            }
            ui.accessibility.output.take_recorded();
            let story = ui.director.snapshot();
            ui.key_pressed(&winit::keyboard::Key::Named(
                winit::keyboard::NamedKey::Escape,
            ));
            assert_eq!(ui.view, View::Settings);
            complete(id, Ok(accepted.then(|| "32".into())));
            ui.poll_native_input();
            assert!(!ui.native_input.active());
            assert!(!ui.accessibility.is_suspended());
            assert_eq!(
                ui.font_preferences.size(ui.font_edit_target),
                if accepted { 32. } else { old }
            );
            assert_eq!(ui.director.snapshot(), story);
            assert_eq!(ui.accessibility.navigation_focus(), focus.as_deref());
            let spoken: Vec<_> = ui
                .accessibility
                .output
                .take_recorded()
                .into_iter()
                .filter_map(|effect| {
                    if let clannad_remake::accessibility::Effect::Speak(text) = effect {
                        Some(text)
                    } else {
                        None
                    }
                })
                .collect();
            if let Some(input) = input {
                let expected = ui
                    .accessibility
                    .targets()
                    .iter()
                    .find(|target| target.id == input)
                    .unwrap()
                    .name
                    .clone();
                assert_eq!(
                    spoken.len(),
                    1,
                    "dialog return announced an interim or repeated focus: {spoken:?}"
                );
                assert!(
                    spoken[0].ends_with(&expected),
                    "dialog return announced stale contents: {spoken:?}, expected {expected:?}"
                );
            } else {
                assert!(
                    spoken.is_empty(),
                    "ordinary edition spoke accessibility output"
                );
            }
        }
        ui.open_font_browser(FontTarget::Game);
        let (_, spec) = ui.native_input_spec(&Action::FontSearch).unwrap();
        assert!(!spec.title.is_empty() && !spec.prompt.is_empty() && !spec.confirm.is_empty());
        ui.perform(Action::Open(View::Continue));
        ui.perform(Action::ReviewGroup(super::super::continuation::AFTER_STORY));
        let (_, spec) = ui.native_input_spec(&Action::ReviewSearch).unwrap();
        assert!(!spec.title.is_empty() && !spec.prompt.is_empty() && !spec.confirm.is_empty());
        ui.perform(Action::Open(View::Timeline));
        let (_, spec) = ui.native_input_spec(&Action::Timeline(super::super::timeline::Control::Search)).unwrap();
        assert!(!spec.title.is_empty() && !spec.prompt.is_empty() && !spec.confirm.is_empty());
        ui.perform(Action::Open(View::LegacyImport));
        ui.perform(Action::LegacyImport(super::super::legacy_import::Control::Template));
        let (_, spec) = ui.native_input_spec(&Action::LegacyImport(super::super::legacy_import::Control::Focus)).unwrap();
        assert!(!spec.title.is_empty() && !spec.prompt.is_empty() && !spec.confirm.is_empty());
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn native_input_keeps_story_and_other_page_models_untouched_until_confirmed() {
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-no-leak");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.open_font_browser(FontTarget::Game);
        ui.frame();
        let story = ui.director.snapshot();
        let query = ui.native_font_query();
        let (target, dialog) = ui.native_input_spec(&Action::FontSearch).unwrap();
        let job = enqueue(dialog);
        let id = job.id;
        ui.native_input.pending = Some(Pending {
            job,
            target,
            view: ui.view,
            focus: None,
        });
        ui.type_font_query("must-not-leak");
        ui.search_preedit("no".into());
        ui.type_font_size("99");
        assert_eq!(ui.native_font_query(), query);
        complete(id, Ok(Some("family query".into())));
        ui.poll_native_input();
        assert_eq!(ui.native_font_query(), "family query");
        assert_eq!(ui.director.snapshot(), story);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn native_input_rejects_old_actions_after_page_tab_and_field_changes() {
        use super::super::timeline::Control as Timeline;
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-stale-context");
        ui.settings.no_window_animation = true;
        ui.native_input.intercept_requests = true;
        for action in [Action::FontSearch, Action::FontSizeInput, Action::ReviewSearch,
                       Action::Timeline(Timeline::Search), Action::Timeline(Timeline::SearchIcon)] {
            match &action {
                Action::FontSearch | Action::FontSizeInput => {
                    ui.perform(Action::Open(View::Settings));
                    ui.perform(Action::SettingsTab(5));
                    ui.open_font_browser(FontTarget::Game);
                }
                Action::ReviewSearch => {
                    ui.perform(Action::Open(View::Continue));
                    ui.perform(Action::ReviewGroup(super::super::continuation::AFTER_STORY));
                }
                _ => { ui.perform(Action::Open(View::Timeline)); }
            }
            assert!(ui.native_input_spec(&action).is_some(), "entry was not reachable: {action:?}");
            ui.perform(Action::Open(View::Extras));
            let queries = (ui.native_font_query(), ui.native_review_query(), ui.native_timeline_query());
            ui.perform(action);
            assert!(!ui.native_input.active());
            assert!(!ui.text_search_active());
            assert!(ui.font_size_editor.is_none());
            assert_eq!(queries, (ui.native_font_query(), ui.native_review_query(), ui.native_timeline_query()));
        }
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.open_font_browser(FontTarget::Game);
        assert!(ui.native_input_spec(&Action::FontSearch).is_some());
        ui.toggle_font_dropdown(FontTarget::Game);
        ui.perform(Action::FontSearch);
        assert!(!ui.native_input.active());
        assert!(!ui.font_search_active());
        ui.open_font_browser(FontTarget::Game);
        ui.perform(Action::SettingsTab(0));
        for action in [Action::FontSearch, Action::FontSizeInput] {
            ui.perform(action);
            assert!(!ui.native_input.active());
            assert!(!ui.text_search_active());
            assert!(ui.font_size_editor.is_none());
        }
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn native_input_does_not_reopen_a_closing_legacy_sheet() {
        use super::super::legacy_import::Control;
        let (mut ui, path) = super::super::tests::temporary_ui("native-input-closing-sheet");
        ui.settings.no_window_animation = true;
        ui.native_input.intercept_requests = true;
        ui.perform(Action::Open(View::LegacyImport));
        ui.perform(Action::LegacyImport(Control::Template));
        let stale_focus = Action::LegacyImport(Control::Focus);
        assert!(ui.native_input_spec(&stale_focus).is_some());
        let root = ui.native_legacy_path();
        ui.settings.no_window_animation = false;
        ui.perform(Action::LegacyImport(Control::Close));
        assert!(!ui.native_legacy_path_editable());
        ui.perform(stale_focus);
        assert!(!ui.native_input.active());
        assert_eq!(ui.native_legacy_path(), root);
        assert!(!ui.accessibility_legacy_editing());
        assert!(!ui.text_search_active());
        std::fs::remove_dir_all(path).unwrap();
    }

}
