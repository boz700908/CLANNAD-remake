//! Editable Tolk configuration is shipped as ordinary files, never overwritten
//! by embedded defaults. This helper does not load a reader or produce audio.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const FILES: &[&str] = &["byctrl.conf", "ZDSRAPI.ini"];

pub fn source_directory(explicit: Option<PathBuf>, executable: Option<PathBuf>) -> Option<PathBuf> {
    explicit.or_else(|| executable.and_then(|exe| exe.parent().map(|dir| dir.join("tolk"))))
}

pub fn copy_to_runtime(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for name in FILES {
        let input = source.join(name);
        let data = match fs::read(&input) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let output = destination.join(name);
        if fs::read(&output).ok().as_deref() == Some(data.as_slice()) {
            continue;
        }
        // CopyFile/CreateFile overwrite semantics support repeated edits on
        // Windows too; no rename-that-fails-on-an-existing-config fallback.
        fs::write(output, data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accessibility_external_tolk_configs_keep_edits_encoding_and_read_only_sources() {
        let root = std::env::temp_dir().join(format!("clannad-config-copy-{}", std::process::id()));
        let source = root.join("可修改配置");
        let destination = root.join("运行目录");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("byctrl.conf"), b"speak.append=1\n").unwrap();
        let utf16 = [255, 254, 91, 0, 115, 0, 93, 0];
        fs::write(source.join("ZDSRAPI.ini"), utf16).unwrap();
        copy_to_runtime(&source, &destination).unwrap();
        fs::write(source.join("byctrl.conf"), b"speak.append=0\n").unwrap();
        copy_to_runtime(&source, &destination).unwrap();
        assert_eq!(
            fs::read(destination.join("byctrl.conf")).unwrap(),
            b"speak.append=0\n"
        );
        assert_eq!(fs::read(destination.join("ZDSRAPI.ini")).unwrap(), utf16);
        assert_eq!(
            fs::read(source.join("byctrl.conf")).unwrap(),
            b"speak.append=0\n"
        );
        copy_to_runtime(&source, &source).unwrap();
        assert_eq!(
            source_directory(None, Some(root.join("game.exe"))),
            Some(root.join("tolk"))
        );
        assert_eq!(
            source_directory(Some(source.clone()), Some(root.join("game.exe"))),
            Some(source)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
