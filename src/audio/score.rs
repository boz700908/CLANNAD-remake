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
    source: Arc<sources::Sources>,
    result: mpsc::Receiver<Result<MusicSource>>,
    start: Instant,
    offset_ms: u64,
    looping: bool,
}

#[derive(Default)]
pub(super) struct Loader {
    worker: Option<mpsc::Sender<Job>>,
    pending: Option<Pending>,
}

impl Loader {
    pub fn request(&mut self, theme: &'static str, offset_ms: u64, looping: bool) -> Result<()> {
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
        let source = sources::current();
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
        self.pending = Some(Pending {
            _live: live,
            source,
            result: rx,
            start: Instant::now(),
            offset_ms,
            looping,
        });
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn poll(&mut self) -> Option<(Result<MusicSource>, u64, bool)> {
        let pending = self.pending.as_ref()?;
        let decoded = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err(anyhow::anyhow!("配乐解码线程已停止")),
        };
        let pending = self.pending.take().unwrap();
        if !Arc::ptr_eq(&pending.source, &sources::current()) {
            return None;
        }
        // The director's clock kept running during decode, including on restore.
        let at = pending
            .offset_ms
            .saturating_add(pending.start.elapsed().as_millis() as u64);
        Some((decoded, at, pending.looping))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_score_can_complete_even_if_an_old_result_was_ready() {
        let (tx, jobs) = mpsc::channel();
        let mut loader = Loader {
            worker: Some(tx),
            pending: None,
        };
        loader.request("town", 0, true).unwrap();
        let first = jobs.recv().unwrap();
        first.result.send(Err(anyhow::anyhow!("obsolete"))).unwrap();
        loader.request("nagisa", 8000, false).unwrap();
        assert_eq!(first.live.strong_count(), 0);
        assert!(loader.poll().is_none());
        let second = jobs.recv().unwrap();
        second.result.send(Err(anyhow::anyhow!("current"))).unwrap();
        let (result, offset, looping) = loader.poll().unwrap();
        assert_eq!(result.err().unwrap().to_string(), "current");
        assert!(offset >= 8000 && !looping);
        loader.request("town", 0, true).unwrap();
        let third = jobs.recv().unwrap();
        loader.cancel();
        assert!(third.result.send(Err(anyhow::anyhow!("late"))).is_err());
        assert!(!loader.busy() && loader.poll().is_none());
    }
}
