//! CPyMO's Tolk output channel, isolated to our versioned per-user runtime.
use super::Completion;
use std::os::windows::ffi::OsStrExt;
use std::{
    cell::RefCell,
    ffi::c_void,
    path::PathBuf,
    rc::{Rc, Weak},
};
type Load = unsafe extern "C" fn();
type Output = unsafe extern "C" fn(*const u16, bool) -> bool;
type Silence = unsafe extern "C" fn() -> bool;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
#[derive(Default)]
pub struct Backend {
    module: Option<Rc<Module>>,
    attempted: bool,
}
struct Module {
    handle: *mut c_void,
    output: Output,
    silence: Silence,
    unload: Load,
}
// Tolk_Load/Unload control process-wide driver state, even when LoadLibrary
// returns several handles. Setup and gameplay must retain the same lifetime.
thread_local! {
    static CHANNEL: RefCell<Weak<Module>> = const { RefCell::new(Weak::new()) };
}
impl Backend {
    fn initialize(&mut self) {
        if self.attempted {
            return;
        }
        self.attempted = true;
        if let Some(module) = CHANNEL.with(|channel| channel.borrow().upgrade()) {
            self.module = Some(module);
            return;
        }
        let external = std::env::var_os("CLANNAD_TOLK_DIR").map(PathBuf::from);
        let root = external.clone().unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("springhill")
                .join("clannad-remake")
                .join("runtime")
                .join(format!("tolk-{}-v1", std::env::consts::ARCH))
        });
        if external.is_none() && std::fs::create_dir_all(&root).is_err() {
            return;
        }
        for (name, bytes) in FILES.iter().filter(|_| external.is_none()) {
            let path = root.join(name);
            if std::fs::read(&path).ok().as_deref() == Some(*bytes) {
                continue;
            }
            let temporary = root.join(format!("{name}.{}.tmp", std::process::id()));
            if std::fs::write(&temporary, bytes).is_err() {
                return;
            }
            let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
            let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let renamed = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 1 | 8) } != 0;
            if !renamed {
                let _ = std::fs::remove_file(&temporary);
                if std::fs::read(&path).ok().as_deref() != Some(*bytes) {
                    return;
                }
            }
        }
        let dll = root.join("Tolk.dll");
        let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
        // DLL_LOAD_DIR plus default safe directories, without changing global DLL search.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0x100 | 0x1000) };
        if handle.is_null() {
            return;
        }
        unsafe {
            let load = GetProcAddress(handle, c"Tolk_Load".as_ptr().cast());
            let unload = GetProcAddress(handle, c"Tolk_Unload".as_ptr().cast());
            let output = GetProcAddress(handle, c"Tolk_Output".as_ptr().cast());
            let silence = GetProcAddress(handle, c"Tolk_Silence".as_ptr().cast());
            if [load, unload, output, silence].iter().any(|p| p.is_null()) {
                FreeLibrary(handle);
                return;
            }
            let load: Load = std::mem::transmute(load);
            load();
            let module = Rc::new(Module {
                handle,
                output: std::mem::transmute(output),
                silence: std::mem::transmute(silence),
                unload: std::mem::transmute(unload),
            });
            CHANNEL.with(|channel| *channel.borrow_mut() = Rc::downgrade(&module));
            self.module = Some(module);
        }
    }
    pub fn speak(&mut self, text: &str) -> bool {
        self.initialize();
        let Some(module) = &self.module else {
            return false;
        };
        let wide: Vec<u16> = text
            .replace('\0', "")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe { (module.output)(wide.as_ptr(), true) }
    }
    pub fn stop(&mut self) {
        if let Some(module) = &self.module {
            unsafe {
                (module.silence)();
            }
        }
    }
    pub fn completion(&mut self) -> Completion {
        // Tolk_IsSpeaking(false) also means "unsupported" for several drivers.
        // CPyMO timing is the approved fallback; do not infer completion from false.
        if self.module.is_some() {
            Completion::Unknown
        } else {
            Completion::Unavailable
        }
    }
}
impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            (self.silence)();
            (self.unload)();
            if !self.handle.is_null() {
                FreeLibrary(self.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static UNLOADS: AtomicUsize = AtomicUsize::new(0);
    static OUTPUTS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn silence() -> bool {
        true
    }
    unsafe extern "C" fn unload() {
        UNLOADS.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn output(_: *const u16, _: bool) -> bool {
        OUTPUTS.fetch_add(1, Ordering::SeqCst);
        true
    }
    #[test]
    fn accessibility_setup_drop_keeps_gameplay_tolk_channel_alive() {
        let module = Rc::new(Module {
            handle: std::ptr::null_mut(),
            output,
            silence,
            unload,
        });
        CHANNEL.with(|slot| *slot.borrow_mut() = Rc::downgrade(&module));
        let setup = Backend {
            module: Some(module),
            attempted: true,
        };
        let mut game = Backend::default();
        assert!(game.speak("标题"));
        drop(setup);
        assert_eq!(UNLOADS.load(Ordering::SeqCst), 0);
        assert!(game.speak("设置"));
        assert_eq!(OUTPUTS.load(Ordering::SeqCst), 2);
        drop(game);
        assert_eq!(UNLOADS.load(Ordering::SeqCst), 1);
    }
}

#[cfg(target_arch = "x86_64")]
static FILES: &[(&str, &[u8])] = &[
    (
        "byctrl-x64.dll",
        include_bytes!("../../vendor/tolk/x64/byctrl-x64.dll"),
    ),
    (
        "byctrl.conf",
        include_bytes!("../../vendor/tolk/x64/byctrl.conf"),
    ),
    (
        "dolapi32.dll",
        include_bytes!("../../vendor/tolk/x64/dolapi32.dll"),
    ),
    (
        "ibmeci.dll",
        include_bytes!("../../vendor/tolk/x64/ibmeci.dll"),
    ),
    (
        "msvcp140.dll",
        include_bytes!("../../vendor/tolk/x64/msvcp140.dll"),
    ),
    (
        "msvcp140_1.dll",
        include_bytes!("../../vendor/tolk/x64/msvcp140_1.dll"),
    ),
    (
        "msvcp140_2.dll",
        include_bytes!("../../vendor/tolk/x64/msvcp140_2.dll"),
    ),
    (
        "msvcp140_atomic_wait.dll",
        include_bytes!("../../vendor/tolk/x64/msvcp140_atomic_wait.dll"),
    ),
    (
        "nvdaControllerClient64.dll",
        include_bytes!("../../vendor/tolk/x64/nvdaControllerClient64.dll"),
    ),
    (
        "PCTKUSR.dll",
        include_bytes!("../../vendor/tolk/x64/PCTKUSR.dll"),
    ),
    (
        "SAAPI64.dll",
        include_bytes!("../../vendor/tolk/x64/SAAPI64.dll"),
    ),
    ("Tolk.dll", include_bytes!("../../vendor/tolk/x64/Tolk.dll")),
    (
        "TTSHelper.dll",
        include_bytes!("../../vendor/tolk/x64/TTSHelper.dll"),
    ),
    (
        "TTSHelperIFly.dll",
        include_bytes!("../../vendor/tolk/x64/TTSHelperIFly.dll"),
    ),
    (
        "vcruntime140.dll",
        include_bytes!("../../vendor/tolk/x64/vcruntime140.dll"),
    ),
    (
        "vcruntime140_1.dll",
        include_bytes!("../../vendor/tolk/x64/vcruntime140_1.dll"),
    ),
    (
        "ZDCloudAPI.dll",
        include_bytes!("../../vendor/tolk/x64/ZDCloudAPI.dll"),
    ),
    (
        "ZDSRAPI.ini",
        include_bytes!("../../vendor/tolk/x64/ZDSRAPI.ini"),
    ),
    (
        "ZDSRAPI_x64.dll",
        include_bytes!("../../vendor/tolk/x64/ZDSRAPI_x64.dll"),
    ),
];
#[cfg(target_arch = "x86")]
static FILES: &[(&str, &[u8])] = &[
    (
        "byctrl.conf",
        include_bytes!("../../vendor/tolk/x86/byctrl.conf"),
    ),
    (
        "byctrl.dll",
        include_bytes!("../../vendor/tolk/x86/byctrl.dll"),
    ),
    (
        "dolapi32.dll",
        include_bytes!("../../vendor/tolk/x86/dolapi32.dll"),
    ),
    (
        "ibmeci.dll",
        include_bytes!("../../vendor/tolk/x86/ibmeci.dll"),
    ),
    (
        "msvcp140.dll",
        include_bytes!("../../vendor/tolk/x86/msvcp140.dll"),
    ),
    (
        "msvcp140_1.dll",
        include_bytes!("../../vendor/tolk/x86/msvcp140_1.dll"),
    ),
    (
        "msvcp140_2.dll",
        include_bytes!("../../vendor/tolk/x86/msvcp140_2.dll"),
    ),
    (
        "msvcp140_atomic_wait.dll",
        include_bytes!("../../vendor/tolk/x86/msvcp140_atomic_wait.dll"),
    ),
    (
        "nvdaControllerClient32.dll",
        include_bytes!("../../vendor/tolk/x86/nvdaControllerClient32.dll"),
    ),
    (
        "PCTKUSR.dll",
        include_bytes!("../../vendor/tolk/x86/PCTKUSR.dll"),
    ),
    (
        "SAAPI32.dll",
        include_bytes!("../../vendor/tolk/x86/SAAPI32.dll"),
    ),
    ("Tolk.dll", include_bytes!("../../vendor/tolk/x86/Tolk.dll")),
    (
        "TTSHelper.dll",
        include_bytes!("../../vendor/tolk/x86/TTSHelper.dll"),
    ),
    (
        "TTSHelperIFly.dll",
        include_bytes!("../../vendor/tolk/x86/TTSHelperIFly.dll"),
    ),
    (
        "vcruntime140.dll",
        include_bytes!("../../vendor/tolk/x86/vcruntime140.dll"),
    ),
    (
        "ZDCloudAPI.dll",
        include_bytes!("../../vendor/tolk/x86/ZDCloudAPI.dll"),
    ),
    (
        "ZDSRAPI.dll",
        include_bytes!("../../vendor/tolk/x86/ZDSRAPI.dll"),
    ),
    (
        "ZDSRAPI.ini",
        include_bytes!("../../vendor/tolk/x86/ZDSRAPI.ini"),
    ),
];
#[cfg(target_arch = "aarch64")]
static FILES: &[(&str, &[u8])] = &[
    (
        "byctrl-x64.dll",
        include_bytes!("../../vendor/tolk/arm64/byctrl-x64.dll"),
    ),
    (
        "byctrl.conf",
        include_bytes!("../../vendor/tolk/arm64/byctrl.conf"),
    ),
    (
        "dolapi32.dll",
        include_bytes!("../../vendor/tolk/arm64/dolapi32.dll"),
    ),
    (
        "ibmeci.dll",
        include_bytes!("../../vendor/tolk/arm64/ibmeci.dll"),
    ),
    (
        "nvdaControllerClientARM64.dll",
        include_bytes!("../../vendor/tolk/arm64/nvdaControllerClientARM64.dll"),
    ),
    (
        "PCTKUSR.dll",
        include_bytes!("../../vendor/tolk/arm64/PCTKUSR.dll"),
    ),
    (
        "SAAPI64.dll",
        include_bytes!("../../vendor/tolk/arm64/SAAPI64.dll"),
    ),
    (
        "Tolk.dll",
        include_bytes!("../../vendor/tolk/arm64/Tolk.dll"),
    ),
    (
        "TTSHelper.dll",
        include_bytes!("../../vendor/tolk/arm64/TTSHelper.dll"),
    ),
    (
        "TTSHelperIFly.dll",
        include_bytes!("../../vendor/tolk/arm64/TTSHelperIFly.dll"),
    ),
    (
        "ZDCloudAPI.dll",
        include_bytes!("../../vendor/tolk/arm64/ZDCloudAPI.dll"),
    ),
    (
        "ZDSRAPI.ini",
        include_bytes!("../../vendor/tolk/arm64/ZDSRAPI.ini"),
    ),
    (
        "ZDSRAPI_x64.dll",
        include_bytes!("../../vendor/tolk/arm64/ZDSRAPI_x64.dll"),
    ),
];
#[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")))]
static FILES: &[(&str, &[u8])] = &[];
