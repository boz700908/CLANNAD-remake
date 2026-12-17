//! Shared accessibility policy. Platforms submit semantic input and speak one
//! utterance; queueing, cancellation and focus never live in a platform bridge.
pub mod backend;
pub mod clipboard;
pub mod gesture;
pub mod navigation;
pub mod speech;

pub use speech::{Completion, Effect, Speech};

/// Owns the platform channel for the lifetime of the application, including setup.
pub struct Output {
    pub speech: Speech,
    backend: Option<backend::Backend>,
    failed: bool,
    failure_notice: bool,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            speech: Speech::default(),
            backend: Some(backend::Backend::default()),
            failed: false,
            failure_notice: false,
        }
    }
}
impl Output {
    /// Keep semantic tests independent of installed readers and audio services.
    pub fn silent() -> Self {
        Self {
            speech: Speech::default(),
            backend: None,
            failed: false,
            failure_notice: false,
        }
    }
    pub fn take_failure(&mut self) -> bool {
        std::mem::take(&mut self.failure_notice)
    }
    pub fn tick(&mut self, now_ms: u64) {
        let completion = self
            .backend
            .as_mut()
            .map_or(Completion::Unavailable, |b| b.completion());
        if completion == Completion::Unavailable && self.speech.busy() && !self.failed {
            self.failure_notice = true;
            self.failed = true;
        }
        let effects = self.speech.tick(now_ms, completion);
        self.apply(effects);
    }
    pub fn answer(&mut self, text: impl Into<String>, now_ms: u64) {
        let effects = self.speech.answer(text.into(), now_ms);
        self.apply(effects);
    }
    pub fn respond(&mut self, text: impl Into<String>, now: u64) {
        let effects = self.speech.respond(text.into(), now);
        self.apply(effects);
    }
    pub fn automatic(&mut self, text: impl Into<String>, now_ms: u64) {
        let effects = self.speech.automatic(text.into(), now_ms);
        self.apply(effects);
    }
    pub fn subtitle(&mut self, session: u64, event: String, text: String, now_ms: u64) {
        let effects = self.speech.subtitle(session, event, text, now_ms);
        self.apply(effects);
    }
    pub fn clear(&mut self) {
        let effects = self.speech.clear();
        self.apply(effects);
    }
    pub fn cancel_normal(&mut self) {
        let effects = self.speech.cancel_normal();
        self.apply(effects);
    }
    fn apply(&mut self, effects: Vec<Effect>) {
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        for effect in effects {
            match effect {
                Effect::Stop => backend.stop(),
                Effect::Speak(text) => {
                    if !backend.speak(&text) {
                        // An unavailable channel is not an utterance that lasts forever.
                        self.speech.output_failed();
                        if !self.failed {
                            self.failure_notice = true;
                        }
                        self.failed = true;
                    } else {
                        self.failed = false;
                    }
                }
            }
        }
    }
}
