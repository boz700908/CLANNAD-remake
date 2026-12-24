//! Random-access ZIP reads through an already granted descriptor, never a path.
use anyhow::{Result, ensure};
use std::io::{Read, Seek};
use zip::{ZipArchive, result::ZipError};

pub(super) struct Archive<R: Read + Seek> {
    zip: ZipArchive<R>,
}

impl<R: Read + Seek> Archive<R> {
    pub(super) fn new(reader: R) -> Result<Self> {
        Ok(Self {
            zip: ZipArchive::new(reader)?,
        })
    }

    pub(super) fn size(&mut self, name: &str) -> Result<Option<u64>> {
        match self.zip.by_name(name) {
            Ok(file) => Ok((!file.is_dir()).then(|| file.size())),
            Err(ZipError::FileNotFound) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn read(&mut self, name: &str, limit: usize) -> Result<Vec<u8>> {
        self.read_cancellable(name, limit, &|| false)?
            .ok_or_else(|| anyhow::anyhow!("ZIP read cancelled"))
    }

    pub(super) fn read_cancellable(
        &mut self,
        name: &str,
        limit: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Vec<u8>>> {
        if cancelled() {
            return Ok(None);
        }
        ensure!(limit <= 64 * 1024 * 1024, "ZIP read limit exceeded");
        let mut file = self.zip.by_name(name)?;
        ensure!(
            !file.is_dir() && file.size() <= limit as u64,
            "ZIP entry is missing or too large"
        );
        let length = file.size() as usize;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length)?;
        bytes.resize(length, 0);
        for chunk in bytes.chunks_mut(64 * 1024) {
            if cancelled() {
                return Ok(None);
            }
            file.read_exact(chunk)?;
        }
        // Read through EOF for the ZIP CRC check, even at exactly the declared size.
        ensure!(
            file.read(&mut [0])? == 0,
            "ZIP entry exceeded its declared length"
        );
        Ok(Some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn fixture(method: CompressionMethod) -> Vec<u8> {
        with_contents(method, b"four")
    }

    fn with_contents(method: CompressionMethod, contents: &[u8]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "art-upscaled/4x/a.webp",
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(contents).unwrap();
        zip.add_directory("directory/", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn stored_and_deflated_entries_are_read_exactly() {
        for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
            let mut archive = Archive::new(Cursor::new(fixture(method))).unwrap();
            assert_eq!(archive.size("art-upscaled/4x/a.webp").unwrap(), Some(4));
            assert_eq!(archive.read("art-upscaled/4x/a.webp", 4).unwrap(), b"four");
            assert_eq!(archive.size("missing").unwrap(), None);
            assert_eq!(archive.size("directory/").unwrap(), None);
            assert!(archive.read("missing", 4).is_err());
            assert!(archive.read("directory/", 4).is_err());
            assert!(archive.read("art-upscaled/4x/a.webp", 3).is_err());
        }
    }

    #[test]
    fn cancelled_read_releases_the_entry_for_retry() {
        let data = vec![42; 192 * 1024];
        for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
            let mut archive = Archive::new(Cursor::new(with_contents(method, &data))).unwrap();
            let polls = std::cell::Cell::new(0);
            let name = "art-upscaled/4x/a.webp";
            let result = archive
                .read_cancellable(name, data.len(), &|| {
                    polls.set(polls.get() + 1);
                    polls.get() == 3
                })
                .unwrap();
            assert!(result.is_none());
            assert_eq!(archive.read(name, data.len()).unwrap(), data);
        }
    }

    #[test]
    fn malformed_archives_and_corrupt_payloads_are_rejected() {
        assert!(Archive::new(Cursor::new(b"not a ZIP")).is_err());
        let mut bytes = fixture(CompressionMethod::Stored);
        let offset = ZipArchive::new(Cursor::new(&bytes))
            .unwrap()
            .by_name("art-upscaled/4x/a.webp")
            .unwrap()
            .data_start()
            .unwrap() as usize;
        bytes[offset] ^= 1;
        let mut archive = Archive::new(Cursor::new(bytes)).unwrap();
        assert!(archive.read("art-upscaled/4x/a.webp", 4).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn granted_descriptor_works_without_any_reopenable_path() {
        use std::{
            fs::{self, File},
            os::fd::{AsFd, OwnedFd},
        };
        let path = std::env::temp_dir().join(format!("clannad-fd-zip-{}", std::process::id()));
        fs::write(&path, fixture(CompressionMethod::Stored)).unwrap();
        let granted = File::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let duplicate: OwnedFd = granted.as_fd().try_clone_to_owned().unwrap();
        let mut archive = Archive::new(File::from(duplicate)).unwrap();
        assert_eq!(archive.read("art-upscaled/4x/a.webp", 4).unwrap(), b"four");
    }
}
