//! The renderer only polls for decoded frames. Never wait for a pipe, SAF or waitpid there.
use super::{Player, Result};
use anyhow::Context;
use image::RgbaImage;
use std::{
    process::Child,
    sync::{Arc, Mutex, Weak, mpsc},
    time::{Duration, Instant},
};

const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Cancel {
    stopped: bool,
    child: Weak<Mutex<Child>>,
}

impl Cancel {
    pub(super) fn attach(&mut self, child: &Arc<Mutex<Child>>) -> Result<()> {
        anyhow::ensure!(!self.stopped, "影片已停止");
        self.child = Arc::downgrade(child);
        Ok(())
    }
}

pub(crate) struct Playback {
    pub id: &'static str,
    request: mpsc::SyncSender<usize>,
    frames: mpsc::Receiver<Result<RgbaImage>>,
    cancel: Arc<Mutex<Cancel>>,
    pending: Option<(usize, Instant)>,
    last: Option<usize>,
    failed: bool,
}

impl Drop for Playback {
    fn drop(&mut self) {
        let mut cancel = self.cancel.lock().unwrap_or_else(|e| e.into_inner());
        cancel.stop();
    }
}

impl Cancel {
    fn stop(&mut self) {
        self.stopped = true;
        // Stream::drop on the worker owns wait(). Wake a blocked pipe on skip or suspend.
        if let Some(child) = self.child.upgrade()
            && let Ok(mut process) = child.try_lock()
        {
            let _ = process.kill();
        }
    }
}

impl Playback {
    pub fn start(id: &'static str, sources: Arc<crate::audio::sources::Sources>) -> Result<Self> {
        let cancel = Arc::new(Mutex::new(Cancel::default()));
        #[cfg(not(target_os = "ios"))]
        let mut player = Player(None, cancel.clone());
        let (request, work) = mpsc::sync_channel(1);
        let (completed, frames) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("movie-decode".into())
            .spawn(move || {
                // Native decoder handles never cross threads. Closing the channel
                // also drops the reader on its owning thread.
                #[cfg(target_os = "ios")]
                let mut player = Player::default();
                while let Ok(index) = work.recv() {
                    let result = sources
                        .original_path
                        .as_deref()
                        .context("需要原版影片目录")
                        .and_then(|root| player.image(root, id, index));
                    let failed = result.is_err();
                    if completed.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(Self {
            id,
            request,
            frames,
            cancel,
            pending: None,
            last: None,
            failed: false,
        })
    }

    pub fn rewound(&self, index: usize) -> bool {
        self.last.is_some_and(|last| last > index)
    }

    pub fn poll(&mut self, index: usize) -> Result<Option<RgbaImage>> {
        if self.failed {
            return Ok(None);
        }
        let result = self.next(index);
        if result.is_err() {
            self.failed = true;
            self.cancel.lock().unwrap_or_else(|e| e.into_inner()).stop();
        }
        result
    }

    fn next(&mut self, index: usize) -> Result<Option<RgbaImage>> {
        let mut ready = None;
        if let Some((requested, since)) = self.pending {
            match self.frames.try_recv() {
                Ok(image) => {
                    let image = image?;
                    self.pending = None;
                    // A backwards seek must not display a frame from the future.
                    if requested <= index {
                        self.last = Some(requested);
                        ready = Some(image);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    anyhow::ensure!(since.elapsed() < FRAME_TIMEOUT, "影片 {} 读取超时", self.id);
                    return Ok(None);
                }
                Err(_) => anyhow::bail!("影片解码线程已停止"),
            }
        }
        if self.last != Some(index) {
            self.request.try_send(index).context("无法请求影片帧")?;
            self.pending = Some((index, Instant::now()));
        }
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewind_drops_frames_from_the_previous_position() {
        let (request, work) = mpsc::sync_channel(1);
        let (send, frames) = mpsc::sync_channel(1);
        let mut playback = Playback {
            id: "OP00",
            request,
            frames,
            cancel: Default::default(),
            pending: Some((30, Instant::now())),
            last: Some(28),
            failed: false,
        };
        send.send(Ok(RgbaImage::new(1, 1))).unwrap();
        assert!(playback.rewound(0));
        assert!(playback.poll(0).unwrap().is_none());
        assert_eq!(work.try_recv().unwrap(), 0);
        send.send(Ok(RgbaImage::new(2, 1))).unwrap();
        assert_eq!(playback.poll(0).unwrap().unwrap().width(), 2);
        assert!(!playback.rewound(0));
    }

    #[test]
    fn stalled_reader_does_not_block_or_queue_and_reports_once() {
        let (request, work) = mpsc::sync_channel(1);
        let (send, frames) = mpsc::sync_channel(1);
        let mut playback = Playback {
            id: "OP00",
            request,
            frames,
            cancel: Default::default(),
            pending: None,
            last: None,
            failed: false,
        };
        assert!(playback.poll(0).unwrap().is_none());
        assert_eq!(work.try_recv().unwrap(), 0);
        assert!(playback.poll(5).unwrap().is_none());
        assert!(work.try_recv().is_err());
        send.send(Ok(RgbaImage::new(1, 1))).unwrap();
        assert!(playback.poll(7).unwrap().is_some());
        assert_eq!(work.try_recv().unwrap(), 7);
        playback.pending = Some((7, Instant::now() - FRAME_TIMEOUT));
        assert!(playback.poll(8).is_err());
        assert!(playback.cancel.lock().unwrap().stopped);
        assert!(playback.poll(9).unwrap().is_none());
    }
}
