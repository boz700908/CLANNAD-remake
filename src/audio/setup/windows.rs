//! Windows cannot replace a non-empty directory atomically. Publish verified slots by swapping a small pointer file.
use super::{import::FOLDER, index::write_atomic};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
    Storage::FileSystem::{
        GetDiskFreeSpaceExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    },
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
        RegGetValueW,
    },
};
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}
fn registry_path(hive: HKEY, key: &str, name: &str, view: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let key = wide(OsStr::new(key));
    let name = wide(OsStr::new(name));
    let flags = RRF_RT_REG_SZ | view;
    let mut size = 0;
    unsafe {
        let status = RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        );
        if !matches!(status, ERROR_SUCCESS | ERROR_MORE_DATA) || size < 2 || size > 65536 {
            return None;
        }
        let mut value = vec![0u16; size.div_ceil(2) as usize];
        if RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let end = value.iter().position(|u| *u == 0).unwrap_or(value.len());
        (end > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&value[..end])))
    }
}
pub(super) fn steam_roots() -> Vec<PathBuf> {
    let mut roots: Vec<_> = [
        registry_path(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath", 0),
        registry_path(
            HKEY_LOCAL_MACHINE,
            r"Software\Valve\Steam",
            "InstallPath",
            RRF_SUBKEY_WOW6432KEY,
        ),
        registry_path(
            HKEY_LOCAL_MACHINE,
            r"Software\Valve\Steam",
            "InstallPath",
            0,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(var) {
            roots.push(PathBuf::from(dir).join("Steam"));
        }
    }
    roots
}
pub(super) fn available_space(path: &Path) -> io::Result<u64> {
    let dir = wide(path.as_os_str());
    let mut bytes = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            dir.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes)
}
pub(super) fn rename(src: &Path, dst: &Path) -> io::Result<()> {
    let from = wide(src.as_os_str());
    let to = wide(dst.as_os_str());
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(in crate::audio) fn is_managed(path: &Path) -> bool {
    path.parent().is_some_and(|p| p.ends_with(FOLDER))
        && matches!(
            path.file_name().and_then(OsStr::to_str),
            Some("current" | "alternate")
        )
}
fn active_name(store: &Path) -> io::Result<&'static str> {
    let pointer = match File::open(store.join("active.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok("current"),
        Err(e) => return Err(e),
    };
    match serde_json::from_reader::<_, String>(pointer)?.as_str() {
        "current" => Ok("current"),
        "alternate" => Ok("alternate"),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "导入位置记录无效",
        )),
    }
}
pub(super) fn active(store: &Path) -> io::Result<PathBuf> {
    Ok(store.join(active_name(store)?))
}
pub(super) fn inactive(store: &Path) -> io::Result<PathBuf> {
    let slot = active_name(store)?;
    Ok(
        store.join(if slot == "current" && store.join(slot).is_dir() {
            "alternate"
        } else {
            "current"
        }),
    )
}
fn lease_path(dir: &Path) -> PathBuf {
    dir.with_extension("use")
}
pub(in crate::audio) fn read_lease(dir: &Path) -> io::Result<Option<File>> {
    if !is_managed(dir) {
        return Ok(None);
    }
    let file = match File::open(lease_path(dir)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    file.try_lock_shared().map_err(io::Error::from)?;
    Ok(Some(file))
}
pub(super) fn remove_unused(dir: &Path) -> io::Result<()> {
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lease_path(dir))?;
    lease.try_lock().map_err(io::Error::from)?;
    if dir.try_exists()? {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}
pub(super) fn stale_slot(store: &Path) -> Option<PathBuf> {
    let active = active(store).ok()?;
    if !active.is_dir() {
        return None;
    }
    inactive(store).ok().filter(|path| path.is_dir())
}
pub(super) fn publish(store: &Path, stage: &Path, dst: &Path) -> io::Result<()> {
    let old = active(store)?;
    rename(stage, dst)?;
    let name = dst
        .file_name()
        .and_then(OsStr::to_str)
        .expect("managed slot name");
    write_atomic(&store.join("active.json"), &name)?;
    if old != dst {
        let _ = remove_unused(&old);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::setup::import::{Staging, cleanup};

    #[test]
    fn interrupted_replacement_preserves_the_active_copy_and_live_readers() {
        let root =
            std::env::temp_dir().join(format!("clannad-windows-slots-{}", std::process::id()));
        let store = root.join(FOLDER);
        let first = Staging::new(&store).unwrap();
        fs::write(first.path().join("track"), b"old").unwrap();
        first.publish().unwrap();
        let old = active(&store).unwrap();
        let reader = read_lease(&old).unwrap().unwrap();
        // The process died after moving the completed staging folder but before publishing its pointer.
        let orphan = inactive(&store).unwrap();
        fs::create_dir(&orphan).unwrap();
        fs::write(orphan.join("track"), b"orphan").unwrap();
        cleanup(&store);
        assert!(!orphan.exists());
        assert_eq!(
            fs::read(active(&store).unwrap().join("track")).unwrap(),
            b"old"
        );
        let second = Staging::new(&store).unwrap();
        fs::write(second.path().join("track"), b"new").unwrap();
        second.publish().unwrap();
        assert_eq!(
            fs::read(active(&store).unwrap().join("track")).unwrap(),
            b"new"
        );
        assert_eq!(fs::read(old.join("track")).unwrap(), b"old");
        drop(reader);
        cleanup(&store);
        assert!(!old.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
