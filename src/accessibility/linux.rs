use super::Completion;
use std::process::{Child, Command, Stdio};
#[derive(Default)]
pub struct Backend {
    utterance: Option<Child>,
    stopper: Option<Child>,
    pending: Option<String>,
}
impl Backend {
    pub fn speak(&mut self, text: &str) -> bool {
        self.reap_stopper();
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
        }
    }
    pub fn completion(&mut self) -> Completion {
        self.reap_stopper();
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
        }
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        if self.utterance.is_some() || self.pending.is_some() {
            self.stop();
        }
        if let Some(mut child) = self.stopper.take() {
            let _ = child.wait();
        }
    }
}
