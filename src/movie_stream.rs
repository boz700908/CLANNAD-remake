//! Sequential, bounded FFmpeg reader. No frame files or soundtracks are written.
mod playback;
pub(crate) use playback::Playback;
use std::sync::{Arc, Mutex};
use anyhow::{Context, Result, ensure};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub fn path(root: &Path, id: &str) -> PathBuf {
    let normal = root.join(clannad_remake::movies::frame_file(id, 0));
    if id == "OP00" && !normal.exists() {
        return root.join("OP00_HIGH.wmv");
    }
    normal
}

struct Stream {
    child: Arc<Mutex<Child>>,
    pipe: Option<std::process::ChildStdout>,
    path: PathBuf,
    next: usize,
    width: u32,
    height: u32,
}
impl Drop for Stream {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn open(root: &Path, id: &str, index: usize, probe: bool) -> Result<Stream> {
    let path = path(root, id);
    let mut cmd = crate::audio::original::ffmpeg(
        &self::path(root, "OP00"),
        &AtomicBool::new(false),
        crate::audio::original::FfmpegPurpose::Decode,
    )?;
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "2",
        "-protocol_whitelist",
        "file,pipe",
    ]);
    let (width, height, rate, filters) = match id {
        "OP00" => {
            cmd.args(["-f", "asf"]);
            (
                960,
                720,
                30000. / 1001.,
                "scale=960:720,fps=30000/1001,tpad=stop_mode=clone:stop_duration=1",
            )
        }
        "SZZC" => {
            // The local OMV container wraps a standard Theora stream.
            let mut prefix = Vec::new();
            std::fs::File::open(&path)
                .with_context(|| format!("无法打开回忆影片 {}", path.display()))?
                .take(1 << 20)
                .read_to_end(&mut prefix)?;
            let offset = prefix
                .windows(6)
                .position(|v| v == b"OggS\0\x02")
                .context("未找到回忆影片视频流")?;
            cmd.arg("-skip_initial_bytes")
                .arg(offset.to_string())
                .args(["-f", "ogg"]);
            (
                640,
                480,
                30.,
                "scale=640:480,fps=30,tpad=stop_mode=clone:stop_duration=1",
            )
        }
        _ => anyhow::bail!("未知影片"),
    };
    // Accurate input seeking can report EOF in the last GOP, even when
    // decoding sequentially would reach it. Seek earlier and drain the tail.
    let count = match id {
        "OP00" => clannad_remake::movies::OPENING_COUNT,
        _ => clannad_remake::movies::MEMORY_COUNT,
    };
    ensure!(index < count, "影片帧编号超出范围");
    let index = index.min(count.saturating_sub(31));
    if index != 0 {
        cmd.arg("-ss").arg(format!("{:.6}", index as f64 / rate));
    }
    cmd.arg("-i").arg(&path).args([
        "-map", "0:v:0", "-an", "-vf", filters, "-pix_fmt", "rgba", "-threads", "1", "-vcodec",
        "rawvideo",
    ]);
    if probe {
        cmd.args(["-frames:v", "1", "-abort_on", "empty_output"]);
    }
    let mut child = cmd
        .args(["-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(if probe { Stdio::null() } else { Stdio::piped() })
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("无法启动影片读取程序 {}", path.display()))?;
    Ok(Stream {
        pipe: child.stdout.take(),
        child: Arc::new(Mutex::new(child)),
        path,
        next: index,
        width,
        height,
    })
}

pub fn verify(root: &Path, cancel: &AtomicBool) -> Result<()> {
    for id in ["OP00", "SZZC"] {
        let stream = open(root, id, 0, true)?;
        let start = Instant::now();
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "检查已取消");
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "检查影片超时 {id}"
            );
            if let Some(status) = stream.child.lock().unwrap_or_else(|e| e.into_inner()).try_wait()? {
                ensure!(
                    status.success(),
                    "影片不可读 {}，请重新选择原版安装目录",
                    stream.path.display()
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

#[derive(Default)]
struct Player(Option<Stream>, Arc<Mutex<playback::Cancel>>);
impl Player {
    #[cfg(test)]
    pub fn stop(&mut self) {
        self.0 = None;
    }
    pub fn image(&mut self, root: &Path, id: &str, index: usize) -> Result<image::RgbaImage> {
        if self
            .0
            .as_ref()
            .is_none_or(|s| s.path != path(root, id) || index < s.next || index - s.next > 30)
        {
            self.0 = Some(open(root, id, index, false)?);
        }
        let stream = self.0.as_mut().context("影片未打开")?;
        self.1.lock().unwrap_or_else(|e| e.into_inner()).attach(&stream.child)?;
        let mut pixels = image::RgbaImage::new(stream.width, stream.height);
        let pipe = stream.pipe.as_mut().context("影片读取管道已关闭")?;
        while stream.next <= index {
            pipe.read_exact(&mut pixels)
                .with_context(|| format!("无法读取影片 {id} 第 {} 帧", stream.next))?;
            stream.next += 1;
        }
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clannad_remake::movies::{MEMORY_COUNT, OPENING_COUNT};

    #[test]
    #[ignore = "requires CLANNAD_TEST_ORIGINAL and the local FFmpeg reader"]
    fn original_movies_can_seek_to_last_frame_and_restart() {
        let root = PathBuf::from(std::env::var_os("CLANNAD_TEST_ORIGINAL").unwrap());
        verify(&root, &AtomicBool::new(false)).unwrap();
        let mut player = Player::default();
        for (id, count, size) in [
            ("OP00", OPENING_COUNT, (960, 720)),
            ("SZZC", MEMORY_COUNT, (640, 480)),
        ] {
            for frame in [0, 1, count / 2, count - 1, 0] {
                let image = player.image(&root, id, frame).unwrap();
                assert_eq!(image.dimensions(), size);
            }
            player.stop();
        }
    }
}
