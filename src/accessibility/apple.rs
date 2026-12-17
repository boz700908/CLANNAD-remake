//! The same Apple channels as CPyMO, owned and called by the UI thread.
use super::Completion;
use std::{
    ffi::{CString, c_char, c_void},
    marker::PhantomData,
    rc::Rc,
};
type Id = *mut c_void;
type Sel = *mut c_void;
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> Id;
    fn objc_autoreleasePoolPop(pool: Id);
}
#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}
#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[cfg(target_os = "ios")]
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}
#[cfg(target_os = "ios")]
#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    fn UIAccessibilityIsVoiceOverRunning() -> bool;
    fn UIAccessibilityPostNotification(notification: u32, argument: Id);
    static UIAccessibilityAnnouncementNotification: u32;
}
fn class(name: &std::ffi::CStr) -> Id {
    unsafe { objc_getClass(name.as_ptr()) }
}
fn selector(name: &std::ffi::CStr) -> Sel {
    unsafe { sel_registerName(name.as_ptr()) }
}
fn id(receiver: Id, name: &std::ffi::CStr) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(receiver, selector(name)) }
}
fn arg(receiver: Id, name: &std::ffi::CStr, value: Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(receiver, selector(name), value) }
}
fn boolean(receiver: Id, name: &std::ffi::CStr) -> bool {
    let f: unsafe extern "C" fn(Id, Sel) -> i8 =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(receiver, selector(name)) != 0 }
}
fn void(receiver: Id, name: &std::ffi::CStr) {
    let f: unsafe extern "C" fn(Id, Sel) =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(receiver, selector(name)) }
}
fn on_main() -> bool {
    boolean(class(c"NSThread"), c"isMainThread")
}
struct Pool(Id);
impl Pool {
    fn new() -> Self {
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) }
    }
}
pub struct Backend {
    speaker: Id,
    announcement: bool,
    _main_thread: PhantomData<Rc<()>>,
}
impl Default for Backend {
    fn default() -> Self {
        Self {
            speaker: std::ptr::null_mut(),
            announcement: false,
            _main_thread: PhantomData,
        }
    }
}
impl Backend {
    pub fn speak(&mut self, text: &str) -> bool {
        if !on_main() {
            return false;
        }
        let _pool = Pool::new();
        let Ok(text) = CString::new(text.replace('\0', "")) else {
            return false;
        };
        let f: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        let string = unsafe {
            f(
                class(c"NSString"),
                selector(c"stringWithUTF8String:"),
                text.as_ptr(),
            )
        };
        if string.is_null() {
            return false;
        }
        #[cfg(target_os = "ios")]
        {
            self.announcement = unsafe { UIAccessibilityIsVoiceOverRunning() };
            if self.announcement {
                unsafe {
                    UIAccessibilityPostNotification(
                        UIAccessibilityAnnouncementNotification,
                        string,
                    );
                }
                return true;
            }
            if self.speaker.is_null() {
                self.speaker = id(id(class(c"AVSpeechSynthesizer"), c"alloc"), c"init");
            }
            if self.speaker.is_null() {
                return false;
            }
            let utterance = arg(
                class(c"AVSpeechUtterance"),
                c"speechUtteranceWithString:",
                string,
            );
            let f: unsafe extern "C" fn(Id, Sel, Id) =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            unsafe {
                f(self.speaker, selector(c"speakUtterance:"), utterance);
            }
            true
        }
        #[cfg(target_os = "macos")]
        {
            if self.speaker.is_null() {
                self.speaker = id(id(class(c"NSSpeechSynthesizer"), c"alloc"), c"init");
            }
            if self.speaker.is_null() {
                return false;
            }
            let f: unsafe extern "C" fn(Id, Sel, Id) -> i8 =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            unsafe { f(self.speaker, selector(c"startSpeakingString:"), string) != 0 }
        }
    }
    pub fn stop(&mut self) {
        if self.speaker.is_null() || !on_main() {
            return;
        }
        #[cfg(target_os = "macos")]
        void(self.speaker, c"stopSpeaking");
        #[cfg(target_os = "ios")]
        {
            let f: unsafe extern "C" fn(Id, Sel, isize) -> i8 =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            unsafe {
                f(self.speaker, selector(c"stopSpeakingAtBoundary:"), 0);
            }
        }
    }
    pub fn completion(&mut self) -> Completion {
        if self.announcement {
            return Completion::Unknown;
        }
        if self.speaker.is_null() {
            return Completion::Unavailable;
        }
        if !on_main() {
            return Completion::Unknown;
        }
        if boolean(self.speaker, c"isSpeaking") {
            Completion::Speaking
        } else {
            Completion::Finished
        }
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.stop();
        if !self.speaker.is_null() {
            void(self.speaker, c"release");
        }
    }
}

#[cfg(target_os = "ios")]
pub fn clipboard_read() -> Result<String, String> {
    if !on_main() {
        return Err("剪贴板需要主线程".into());
    }
    let _pool = Pool::new();
    let string = id(id(class(c"UIPasteboard"), c"generalPasteboard"), c"string");
    if string.is_null() {
        return Ok(String::new());
    }
    let ptr = id(string, c"UTF8String").cast::<c_char>();
    if ptr.is_null() {
        return Ok(String::new());
    }
    Ok(unsafe { std::ffi::CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned())
}
#[cfg(target_os = "ios")]
pub fn clipboard_write(text: &str) -> Result<(), String> {
    if !on_main() {
        return Err("剪贴板需要主线程".into());
    }
    let _pool = Pool::new();
    let bytes = CString::new(text.replace('\0', "")).map_err(|e| e.to_string())?;
    let f: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    let string = unsafe {
        f(
            class(c"NSString"),
            selector(c"stringWithUTF8String:"),
            bytes.as_ptr(),
        )
    };
    let set: unsafe extern "C" fn(Id, Sel, Id) =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe {
        set(
            id(class(c"UIPasteboard"), c"generalPasteboard"),
            selector(c"setString:"),
            string,
        );
    }
    Ok(())
}
