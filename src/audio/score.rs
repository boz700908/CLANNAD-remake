//! One decoder per player. Replacing the receiver invalidates the old cue,
//! including a completed decode which the UI hasn't consumed yet.
use super::{MusicSource, load_music, music, sources};
use anyhow::Result;
use std::{
    sync::{Arc, Weak, mpsc},
    time::Instant,
};

struct Job {
    theme: &'static str,
    source: Arc<sources::Sources>,
    live: Weak<()>,
    result: mpsc::Sender<Result<MusicSource>>,
}

struct Pending {
    _live: Arc<()>,
    theme: &'static str,
    source: Arc<sources::Sources>,
    result: mpsc::Receiver<Result<MusicSource>>,
    // A speculative decode has no clock and cannot be heard or unlock a track.
    play: Option<Playback>,
}

pub(super) struct Playback {
    pub theme: &'static str,
    start: Option<Instant>,
    pub offset_ms: u64,
    pub looping: bool,
    pub gain: f32,
}

impl Playback {
    pub fn paused(&self) -> bool {
        self.start.is_none()
    }

    fn position(&self) -> u64 {
        self.offset_ms
            .saturating_add(self.start.map_or(0, |t| t.elapsed().as_millis() as u64))
    }
}

#[derive(Default)]
pub(super) struct Loader {
    worker: Option<mpsc::Sender<Job>>,
    pending: Option<Pending>,
}

impl Loader {
    // The worker holds at most one upcoming score. A real cue always takes priority.
    pub fn prefetch(&mut self, theme: Option<&'static str>) {
        if self.busy() {
            return;
        }
        if let Some(theme) = theme {
            let _ = self.prepare(theme);
        } else {
            self.cancel();
        }
    }

    pub fn request(
        &mut self,
        theme: &'static str,
        offset_ms: u64,
        looping: bool,
        gain: f32,
    ) -> Result<()> {
        let pending = self.prepare(theme)?;
        pending.play = Some(Playback {
            theme,
            start: Some(Instant::now()),
            offset_ms,
            looping,
            gain,
        });
        Ok(())
    }

    fn prepare(&mut self, theme: &'static str) -> Result<&mut Pending> {
        let source = sources::current();
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.theme == theme && Arc::ptr_eq(&p.source, &source))
        {
            return Ok(self.pending.as_mut().unwrap());
        }
        self.cancel();
        if self.worker.is_none() {
            let (tx, jobs) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("score-decode".into())
                .spawn(move || {
                    for job in jobs {
                        let cancelled = || job.live.strong_count() == 0;
                        if cancelled() {
                            continue;
                        }
                        let decoded = load_music(&job.source, job.theme)
                            .map_err(anyhow::Error::from)
                            .and_then(|bytes| {
                                MusicSource::decode_until(
                                    bytes,
                                    music::specification(job.theme),
                                    cancelled,
                                )
                            });
                        let _ = job.result.send(decoded);
                    }
                })?;
            self.worker = Some(tx);
        }
        let live = Arc::new(());
        let (result, rx) = mpsc::channel();
        let job = Job {
            theme,
            result,
            source: source.clone(),
            live: Arc::downgrade(&live),
        };
        if self.worker.as_ref().unwrap().send(job).is_err() {
            self.worker = None;
            anyhow::bail!("配乐解码线程已停止");
        }
        Ok(self.pending.insert(Pending {
            _live: live,
            theme,
            source,
            result: rx,
            play: None,
        }))
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn busy(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.play.is_some())
    }

    // CoreAudio may be suspended again before the resumed track has decoded.
    // A speculative preload has no play command, so it is never a resume point.
    pub fn resume_point(&self) -> Option<(&'static str, u64, bool)> {
        let play = self.pending.as_ref()?.play.as_ref()?;
        Some((play.theme, play.position(), play.paused()))
    }

    pub fn pause_restore(&mut self) {
        if let Some(play) = self.pending.as_mut().and_then(|p| p.play.as_mut()) {
            play.start = None;
        }
    }

    pub fn set_gain(&mut self, gain: f32) -> bool {
        let Some(play) = self.pending.as_mut().and_then(|p| p.play.as_mut()) else {
            return false;
        };
        play.gain = gain;
        true
    }

    pub fn poll(&mut self) -> Option<(Result<MusicSource>, Playback)> {
        let pending = self.pending.as_ref()?;
        pending.play.as_ref()?;
        let decoded = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err(anyhow::anyhow!("配乐解码线程已停止")),
        };
        let pending = self.pending.take().unwrap();
        let mut play = pending.play?;
        play.offset_ms = play.position();
        // The background import can replace the source while a track is loading.
        if !Arc::ptr_eq(&pending.source, &sources::current()) {
            return match self.request(play.theme, play.offset_ms, play.looping, play.gain) {
                Ok(()) => {
                    if play.paused() {
                        self.pause_restore();
                    }
                    None
                }
                Err(error) => Some((Err(error), play)),
            };
        }
        Some((decoded, play))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefetch_is_silent_and_reuses_the_job_only_when_cued() {
        let (tx, jobs) = mpsc::channel();
        let mut loader = Loader {
            worker: Some(tx),
            pending: None,
        };
        loader.prefetch(Some("town"));
        let town = jobs.recv().unwrap();
        loader.prefetch(Some("town"));
        assert!(jobs.try_recv().is_err());
        assert!(!loader.busy() && !loader.set_gain(0.));
        loader.prefetch(None);
        assert_eq!(town.live.strong_count(), 0);
        loader.prefetch(Some("nagisa"));
        let next = jobs.recv().unwrap();
        next.result.send(Err(anyhow::anyhow!("ready"))).unwrap();
        assert!(loader.poll().is_none());
        loader.request("nagisa", 3700, false, 0.3).unwrap();
        loader.prefetch(Some("town"));
        assert!(jobs.try_recv().is_err());
        assert!(loader.set_gain(0.6));
        let (result, play) = loader.poll().unwrap();
        assert_eq!(result.err().unwrap().to_string(), "ready");
        assert_eq!(play.theme, "nagisa");
        assert!(play.offset_ms >= 3700 && !play.looping);
        assert_eq!(play.gain, 0.6);
    }

    #[test]
    fn paused_resume_retains_the_exact_position_while_decoding() {
        let (tx, jobs) = mpsc::channel();
        let mut loader = Loader {
            worker: Some(tx),
            pending: None,
        };
        loader.prefetch(Some("town"));
        assert!(loader.resume_point().is_none());
        loader.request("town", 1234, true, 1.).unwrap();
        loader.pause_restore();
        assert_eq!(loader.resume_point(), Some(("town", 1234, true)));
        jobs.recv()
            .unwrap()
            .result
            .send(Err(anyhow::anyhow!("ready")))
            .unwrap();
        let (_, play) = loader.poll().unwrap();
        assert!(play.paused());
        assert_eq!(play.offset_ms, 1234);
    }

    #[test]
    fn only_current_score_can_complete_even_if_an_old_result_was_ready() {
        let (tx, jobs) = mpsc::channel();
        let mut loader = Loader {
            worker: Some(tx),
            pending: None,
        };
        loader.request("town", 0, true, 1.).unwrap();
        let first = jobs.recv().unwrap();
        first.result.send(Err(anyhow::anyhow!("obsolete"))).unwrap();
        loader.request("nagisa", 8000, false, 1.).unwrap();
        assert_eq!(first.live.strong_count(), 0);
        assert!(loader.poll().is_none());
        let second = jobs.recv().unwrap();
        second.result.send(Err(anyhow::anyhow!("current"))).unwrap();
        let (result, play) = loader.poll().unwrap();
        assert_eq!(result.err().unwrap().to_string(), "current");
        assert!(play.offset_ms >= 8000 && !play.looping);
        loader.request("town", 0, true, 1.).unwrap();
        let third = jobs.recv().unwrap();
        loader.cancel();
        assert!(third.result.send(Err(anyhow::anyhow!("late"))).is_err());
        assert!(!loader.busy() && loader.poll().is_none());
    }
}
