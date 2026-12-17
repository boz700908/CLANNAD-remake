use super::Completion;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
#[derive(Default)]
pub struct Backend {
    utterance: Option<Child>,
    stopper: Option<Child>,
    pending: Option<String>,
    stop_started: Option<Instant>,
    stop_failed: bool,
}
impl Backend {
    pub fn speak(&mut self, text: &str) -> bool {
        self.reap_stopper();
        if std::mem::take(&mut self.stop_failed) {
            return false;
        }
        if self.stopper.is_some() {
            self.pending = Some(text.into());
            return true;
        }
        self.spawn(text)
    }
    fn spawn(&mut self, text: &str) -> bool {
        // --wait keeps this process alive until Speech Dispatcher finishes.
        Command::new("spd-say")
            .args(["--wait", "--", text])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok_and(|child| {
                self.utterance = Some(child);
                true
            })
    }
    pub fn stop(&mut self) {
        self.pending = None;
        self.kill_utterance();
        self.reap_stopper();
        if self.stopper.is_none() {
            self.stopper = Command::new("spd-say")
                .arg("-S")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok();
            self.stop_started = self.stopper.as_ref().map(|_| Instant::now());
        }
    }
    pub fn completion(&mut self) -> Completion {
        self.reap_stopper();
        if std::mem::take(&mut self.stop_failed) {
            return Completion::Unavailable;
        }
        if self.stopper.is_some() {
            return Completion::Speaking;
        }
        if let Some(text) = self.pending.take() {
            if !self.spawn(&text) {
                return Completion::Unavailable;
            }
        }
        match self.utterance.as_mut() {
            None => Completion::Unavailable,
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => {
                    self.utterance = None;
                    if status.success() {
                        Completion::Finished
                    } else {
                        Completion::Unavailable
                    }
                }
                Ok(None) => Completion::Speaking,
                Err(_) => {
                    self.utterance = None;
                    Completion::Unknown
                }
            },
        }
    }
    fn kill_utterance(&mut self) {
        if let Some(mut c) = self.utterance.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn reap_stopper(&mut self) {
        if self
            .stopper
            .as_mut()
            .is_some_and(|c| c.try_wait().ok().flatten().is_some())
        {
            self.stopper = None;
            self.stop_started = None;
        } else if self
            .stop_started
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(2))
        {
            if let Some(mut child) = self.stopper.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            self.pending = None;
            self.stop_started = None;
            self.stop_failed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accessibility_stalled_stop_fails_without_blocking_or_starting_queued_text() {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let mut backend = Backend::default();
        backend.stopper = Some(child);
        backend.stop_started = Some(Instant::now() - Duration::from_secs(3));
        backend.pending = Some("must not start after a failed stop".into());
        let start = Instant::now();
        assert_eq!(backend.completion(), Completion::Unavailable);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(backend.pending.is_none() && backend.stopper.is_none());
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        if self.utterance.is_some() || self.pending.is_some() {
            self.stop();
        }
        if let Some(mut child) = self.stopper.take() {
            // A missing or stalled dispatcher must never block window teardown.
            // Give the final stop request time to arrive, then reap it off the UI thread.
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                loop {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            });
        }
    }
}
