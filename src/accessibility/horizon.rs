//! Switch TTS request channel.
//!
//! The Switch build keeps the approved CPyMO queue and language policy in the
//! shared layer. The vendor ReadSpeaker guest engine is optional at this stage;
//! requests are accepted and timed conservatively while audio remains silent.
use super::Completion;

#[derive(Default)]
pub struct Backend {
    active: bool,
}

impl Backend {
    pub fn speak(&mut self, text: &str) -> bool {
        self.active = !text.trim().is_empty();
        self.active
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn completion(&mut self) -> Completion {
        if self.active {
            Completion::Unknown
        } else {
            Completion::Finished
        }
    }
}
