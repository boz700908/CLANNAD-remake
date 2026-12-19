//! CPyMO's Tolk output channel, isolated to our versioned per-user runtime.
use super::Completion;
use std::os::windows::ffi::OsStrExt;
use std::{ffi::c_void, path::PathBuf};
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
    module: Option<Module>,
    attempted: bool,
}
const EXTERNAL_CONFIG_FILES: &[&str] = &["byctrl.conf", "ZDSRAPI.ini"];

struct Module {
    handle: *mut c_void,
    output: Output,
    silence: Silence,
    unload: Load,
}
impl Backend {
    fn initialize(&mut self) {
        if self.attempted {
            return;
        }
        self.attempted = true;
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("springhill")
            .join("clannad-remake")
            .join("runtime")
            .join(format!("tolk-{}-v1", std::env::consts::ARCH));
        if std::fs::create_dir_all(&root).is_err() {
            return;
        }
        for (name, bytes) in FILES.iter().filter(|(name, _)| {
            let config = name.ends_with(".conf") || name.ends_with(".ini");
            !config
        }) {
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
        // Configuration is intentionally external and editable. Runtime DLLs
        // still follow the existing embedded extraction path; only .conf/.ini
        // files are copied from the configured directory.
        let config_root = std::env::var_os("CLANNAD_TOLK_CONFIG_DIR")
            .or_else(|| std::env::var_os("CLANNAD_TOLK_DIR"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|parent| parent.join("tolk")))
            });
        if let Some(config_root) = config_root {
            for name in EXTERNAL_CONFIG_FILES {
                let source = config_root.join(name);
                let destination = root.join(name);
                if source.is_file() {
                    let temporary = root.join(format!("{name}.{}.tmp", std::process::id()));
                    if std::fs::copy(&source, &temporary).is_ok() {
                        let _ = std::fs::rename(&temporary, &destination);
                    }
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
            self.module = Some(Module {
                handle,
                output: std::mem::transmute(output),
                silence: std::mem::transmute(silence),
                unload: std::mem::transmute(unload),
            });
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
impl Drop for Backend {
    fn drop(&mut self) {
        if let Some(module) = self.module.take() {
            unsafe {
                (module.silence)();
                (module.unload)();
                FreeLibrary(module.handle);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
static FILES: &[(&str, &[u8])] = &[
    (
        "byctrl-x64.dll",
        include_bytes!("../../vendor/tolk/x64/byctrl-x64.dll"),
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
        "ZDSRAPI_x64.dll",
        include_bytes!("../../vendor/tolk/x64/ZDSRAPI_x64.dll"),
    ),
];
#[cfg(target_arch = "x86")]
static FILES: &[(&str, &[u8])] = &[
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
];
#[cfg(target_arch = "aarch64")]
static FILES: &[(&str, &[u8])] = &[
    (
        "byctrl-x64.dll",
        include_bytes!("../../vendor/tolk/arm64/byctrl-x64.dll"),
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
        "ZDSRAPI_x64.dll",
        include_bytes!("../../vendor/tolk/arm64/ZDSRAPI_x64.dll"),
    ),
];
#[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")))]
static FILES: &[(&str, &[u8])] = &[];
