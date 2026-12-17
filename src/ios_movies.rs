//! The native reader owns one decoder and decodes directly into the visible texture.
use anyhow::{Context, Result, ensure};
use clannad_remake::movies::{frame_file, texture};
use std::{
    ffi::{CString, c_char, c_void},
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
unsafe extern "C" {
    fn clannad_movie_open(path: *const c_char, offset: i32, width: i32, height: i32)
    -> *mut c_void;
    fn clannad_movie_read(reader: *mut c_void, index: i32, output: *mut u8) -> i32;
    fn clannad_movie_close(reader: *mut c_void);
}
struct Reader {
    handle: std::ptr::NonNull<c_void>,
    path: PathBuf,
}
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { clannad_movie_close(self.handle.as_ptr()) }
    }
}
#[path = "movie_stream/playback.rs"]
mod playback;
pub(crate) use playback::Playback;

#[derive(Default)]
pub struct Player(Option<Reader>);
impl Player {
    pub fn stop(&mut self) {
        self.0 = None;
    }
    pub fn image(&mut self, root: &Path, id: &str, index: usize) -> Result<image::RgbaImage> {
        ensure!(texture(id, index).is_some(), "影片帧越界");
        let path = root.join(frame_file(id, index));
        let (w, h) = if id == "OP00" { (960, 720) } else { (640, 480) };
        if self.0.as_ref().is_none_or(|r| r.path != path) {
            let offset = if id == "SZZC" {
                let mut prefix = Vec::new();
                std::fs::File::open(&path)?
                    .take(1 << 20)
                    .read_to_end(&mut prefix)?;
                prefix
                    .windows(6)
                    .position(|v| v == b"OggS\0\x02")
                    .context("回忆影片格式不支持")? as i32
            } else {
                0
            };
            let cpath = CString::new(path.as_os_str().as_bytes())?;
            let handle =
                std::ptr::NonNull::new(unsafe { clannad_movie_open(cpath.as_ptr(), offset, w, h) })
                    .context("无法读取原版影片")?;
            self.0 = Some(Reader { handle, path });
        }
        let mut pixels = image::RgbaImage::new(w as u32, h as u32);
        let ptr = self.0.as_ref().unwrap().handle.as_ptr();
        // The reader validates the dimensions at open and at every frame.
        ensure!(
            unsafe { clannad_movie_read(ptr, index as i32, pixels.as_mut_ptr()) } == 0,
            "原版影片读取失败 {id}/{index}"
        );
        Ok(pixels)
    }
}
pub fn verify(root: &Path, cancel: &AtomicBool) -> Result<()> {
    for id in ["OP00", "SZZC"] {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消检查");
        Player::default().image(root, id, 0)?;
    }
    Ok(())
}
