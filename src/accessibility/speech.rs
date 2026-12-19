//! CPyMO interruption policy with a lossless timeline-caption lane.
use std::collections::{HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    /// The channel cannot reliably report completion. Use conservative timing.
    Unknown,
    Speaking,
    Finished,
    Unavailable,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Stop,
    Speak(String),
}
#[derive(Clone, Debug)]
struct Utterance {
    text: String,
    subtitle: bool,
}
#[derive(Default)]
pub struct Speech {
    active: Option<Utterance>,
    pending: VecDeque<Utterance>,
    deadline: u64,
    submitted_at: u64,
    last_input: Option<u64>,
    input_pending: bool,
    session: Option<u64>,
    caption_events: HashSet<String>,
    last_content: String,
    pub estimated: bool,
}
impl Speech {
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.pending.is_empty()
    }
    pub fn last_content(&self) -> &str {
        &self.last_content
    }
    pub fn note_input(&mut self, now: u64) {
        self.last_input = Some(now);
        self.input_pending = true;
    }
    pub fn respond(&mut self, text: String, now: u64) -> Vec<Effect> {
        if clean(&text).is_empty() {
            return vec![];
        }
        if std::mem::take(&mut self.input_pending) {
            self.answer(text, now)
        } else {
            self.automatic(text, now)
        }
    }
    /// Only a real answer interrupts. Input alone never calls stop.
    pub fn answer(&mut self, text: String, now: u64) -> Vec<Effect> {
        let text = clean(&text);
        if text.is_empty() {
            return vec![];
        }
        self.last_content = text.clone();
        self.last_input = Some(now);
        self.input_pending = false;
        // Movie captions and lyrics are a lossless timed lane. An explicit
        // focus or menu announcement waits behind the active caption session;
        // it must never stop a caption that may already be partly spoken.
        if self.active.as_ref().is_some_and(|item| item.subtitle) {
            // A later focus replaces an older waiting focus, never a caption.
            self.pending.retain(|item| item.subtitle);
            self.pending.push_back(Utterance {
                text,
                subtitle: false,
            });
            return vec![];
        }
        self.pending.retain(|item| item.subtitle);
        self.active = None;
        let mut result = vec![Effect::Stop];
        result.extend(self.start(
            Utterance {
                text,
                subtitle: false,
            },
            now,
        ));
        result
    }
    pub fn automatic(&mut self, text: String, now: u64) -> Vec<Effect> {
        let text = clean(&text);
        if text.is_empty()
            || self.active.as_ref().is_some_and(|a| a.text == text)
            || self.pending.iter().any(|a| a.text == text)
        {
            return vec![];
        }
        let utterance = Utterance {
            text,
            subtitle: false,
        };
        if self.active.is_none() && self.pending.is_empty() {
            return self.start(utterance, now);
        }
        let limit = if self
            .last_input
            .is_some_and(|input| now.saturating_sub(input) <= 700)
        {
            1
        } else {
            8
        };
        while self.pending.iter().filter(|a| !a.subtitle).count() >= limit {
            if let Some(i) = self.pending.iter().position(|a| !a.subtitle) {
                self.pending.remove(i);
            }
        }
        self.pending.push_back(utterance);
        vec![]
    }
    /// Dedupe by event identity, not text: two identical consecutive captions are valid.
    pub fn subtitle(&mut self, session: u64, event: String, text: String, now: u64) -> Vec<Effect> {
        let mut effects = vec![];
        if self.session != Some(session) {
            effects.extend(self.cancel_subtitles());
            self.session = Some(session);
        }
        let text = clean(&text);
        if text.is_empty() || !self.caption_events.insert(event) {
            return effects;
        }
        let utterance = Utterance {
            text,
            subtitle: true,
        };
        if self.active.is_none() && self.pending.is_empty() {
            effects.extend(self.start(utterance, now));
        } else {
            // New timed captions stay ahead of a deferred control response.
            // Otherwise that response could interrupt the caption sequence.
            let at = self
                .pending
                .iter()
                .position(|item| !item.subtitle)
                .unwrap_or(self.pending.len());
            self.pending.insert(at, utterance);
        }
        effects
    }
    pub fn cancel_subtitles(&mut self) -> Vec<Effect> {
        self.pending.retain(|a| !a.subtitle);
        self.session = None;
        self.caption_events.clear();
        if self.active.as_ref().is_some_and(|a| a.subtitle) {
            self.active = None;
            vec![Effect::Stop]
        } else {
            vec![]
        }
    }
    pub fn tick(&mut self, now: u64, completion: Completion) -> Vec<Effect> {
        self.estimated = completion == Completion::Unknown;
        let done = match completion {
            Completion::Unknown => now >= self.deadline,
            Completion::Finished => now.saturating_sub(self.submitted_at) >= 150,
            Completion::Unavailable => true,
            Completion::Speaking => false,
        };
        if self.active.is_some() && !done {
            return vec![];
        }
        self.active = None;
        self.pending
            .pop_front()
            .map_or_else(Vec::new, |next| self.start(next, now))
    }
    pub fn clear(&mut self) -> Vec<Effect> {
        self.active = None;
        self.pending.clear();
        self.session = None;
        self.caption_events.clear();
        vec![Effect::Stop]
    }
    /// A natural scene transition retires dialogue, while a movie's unread
    /// captions remain queued until an explicit skip or page change.
    pub fn cancel_normal(&mut self) -> Vec<Effect> {
        self.pending.retain(|item| item.subtitle);
        if self.active.as_ref().is_some_and(|item| !item.subtitle) {
            self.active = None;
            vec![Effect::Stop]
        } else {
            vec![]
        }
    }
    pub fn output_failed(&mut self) {
        self.active = None;
    }
    fn start(&mut self, item: Utterance, now: u64) -> Vec<Effect> {
        self.deadline = now.saturating_add(estimate_ms(&item.text));
        self.submitted_at = now;
        self.last_content = item.text.clone();
        let text = item.text.clone();
        self.active = Some(item);
        vec![Effect::Speak(text)]
    }
}

pub fn clean(text: &str) -> String {
    let replaced = text.replace("\\n", "\n").replace("\\r", "\n");
    let mut out = String::new();
    let mut separator = None;
    for ch in replaced.chars() {
        if ch.is_whitespace() || ch.is_control() {
            if !out.is_empty() {
                let newline = matches!(ch, '\n' | '\r' | '\u{b}' | '\u{c}');
                if newline || separator.is_none() {
                    separator = Some(if newline { '，' } else { ' ' });
                }
            }
        } else {
            if let Some(sep) = separator.take() {
                out.push(sep);
            }
            out.push(ch);
        }
    }
    out
}
/// CPyMO's baseline estimate + 20% + 1s; no 20s cap for long text because that
/// would truncate arbitrarily long bilingual lines. Real completion takes priority.
pub fn estimate_ms(text: &str) -> u64 {
    let units: u64 = text
        .chars()
        .map(|ch| if ch.is_ascii() { 70 } else { 145 })
        .sum();
    (500 + units).max(700).saturating_mul(6) / 5 + 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_does_not_stop_but_answer_replaces() {
        let mut s = Speech::default();
        assert_eq!(
            s.automatic("第一句".into(), 0),
            vec![Effect::Speak("第一句".into())]
        );
        s.note_input(10);
        assert!(s.tick(20, Completion::Speaking).is_empty());
        assert_eq!(
            s.answer("历史".into(), 30),
            vec![Effect::Stop, Effect::Speak("历史".into())]
        );
    }
    #[test]
    fn only_first_response_to_input_interrupts_later_events_queue() {
        let mut s = Speech::default();
        s.automatic("旧正文".into(), 0);
        s.note_input(10);
        assert_eq!(
            s.respond("已保存".into(), 20),
            vec![Effect::Stop, Effect::Speak("已保存".into())]
        );
        assert!(s.respond("后台成就".into(), 30).is_empty());
        assert_eq!(
            s.tick(200, Completion::Finished),
            vec![Effect::Speak("后台成就".into())]
        );
    }
    #[test]
    fn rapid_automatic_events_keep_latest_but_captions_are_lossless() {
        let mut s = Speech::default();
        s.answer("开始".into(), 0);
        for i in 0..40 {
            s.subtitle(1, i.to_string(), format!("字幕{i}"), 10);
        }
        s.automatic("旧状态".into(), 20);
        s.automatic("新状态".into(), 30);
        assert_eq!(s.pending.len(), 41);
        assert_eq!(s.pending.back().unwrap().text, "新状态");
        assert_eq!(
            s.tick(200, Completion::Finished),
            vec![Effect::Speak("字幕0".into())]
        );
    }
    #[test]
    fn duplicate_event_is_ignored_but_same_text_in_different_events_is_read() {
        let mut s = Speech::default();
        s.subtitle(1, "a".into(), "你好".into(), 0);
        s.subtitle(1, "a".into(), "你好".into(), 1);
        s.subtitle(1, "b".into(), "你好".into(), 2);
        assert_eq!(s.pending.len(), 1);
        assert_eq!(s.cancel_subtitles(), vec![Effect::Stop]);
        assert!(!s.busy());
    }
    #[test]
    fn unknown_status_never_finishes_immediately_and_long_lines_are_not_capped() {
        let mut s = Speech::default();
        s.answer("很长的正文".repeat(100), 0);
        assert!(s.tick(20000, Completion::Unknown).is_empty());
        assert!(s.busy());
        assert!(s.tick(1000000, Completion::Unknown).is_empty());
        assert!(!s.busy());
    }
    #[test]
    fn clean_only_speech_and_preserve_literals() {
        assert_eq!(clean(" \n甲\\n\n 乙\r\n "), "甲，乙");
        assert_eq!(clean("--- --help\\t"), "--- --help\\t");
    }
    #[test]
    fn natural_transition_keeps_unread_captions_but_explicit_clear_cancels_them() {
        let mut s = Speech::default();
        s.subtitle(1, "first".into(), "第一条字幕".into(), 0);
        s.subtitle(1, "second".into(), "第二条字幕".into(), 1);
        assert!(s.cancel_normal().is_empty());
        assert_eq!(
            s.tick(200, Completion::Finished),
            vec![Effect::Speak("第二条字幕".into())]
        );
        assert_eq!(s.clear(), vec![Effect::Stop]);
        assert!(!s.busy());
    }

    #[test]
    fn explicit_focus_waits_behind_an_active_caption_without_stopping_it() {
        let mut s = Speech::default();
        assert_eq!(
            s.subtitle(1, "caption-a".into(), "第一条字幕".into(), 0),
            vec![Effect::Speak("第一条字幕".into())]
        );
        assert!(s.answer("播放语音".into(), 10).is_empty());
        assert_eq!(
            s.tick(200, Completion::Finished),
            vec![Effect::Speak("播放语音".into())]
        );
    }
    #[test]
    fn accessibility_new_captions_precede_only_the_latest_waiting_focus() {
        let mut speech = Speech::default();
        speech.subtitle(1, "a".into(), "字幕甲".into(), 0);
        assert!(speech.answer("旧焦点".into(), 10).is_empty());
        assert!(speech.answer("新焦点".into(), 20).is_empty());
        assert!(
            speech
                .subtitle(1, "b".into(), "字幕乙".into(), 30)
                .is_empty()
        );
        assert_eq!(
            speech.tick(200, Completion::Finished),
            vec![Effect::Speak("字幕乙".into())]
        );
        assert_eq!(
            speech.tick(400, Completion::Finished),
            vec![Effect::Speak("新焦点".into())]
        );
        assert_eq!(speech.pending.len(), 0);
    }
}
