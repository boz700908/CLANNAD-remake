//! Touch gestures: turns touch-screen input into the mouse and key paths the
//! rest of the UI already understands.
//!
//! Nothing here runs unless the window actually reports touch events, so a
//! desktop mouse or trackpad keeps its existing behaviour. The mapping follows
//! the accessibility spec: a finger tap is an ordinary click (which is the
//! confirm / advance action itself), a swipe sends an arrow key, a long press
//! sends Escape, a two-finger swipe copies the current line (down: copy, up:
//! append) and a two-finger long press reads the key help (same as F1).
use std::time::{Duration, Instant};
use winit::{
    event::TouchPhase,
    keyboard::{Key, NamedKey},
};

/// A finger movement shorter than this is not forwarded as a pointer move.
const MOVE_STEP: f32 = 6.;
/// A movement at least this long in one axis counts as a swipe.
const SWIPE: f32 = 90.;
/// How long a still finger has to stay down to count as a long press.
const LONG_PRESS: Duration = Duration::from_millis(600);

/// What a finished touch gesture asks the application to do.
///
/// Not `Copy`: a `Key` owns its character payload.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Move the pointer so hover highlights and announcements follow the finger.
    Pointer((f32, f32)),
    /// A complete click at the given logical position.
    Click((f32, f32)),
    /// A key press, used for swipes and long presses.
    Key(Key),
    /// Copy the current line; `true` appends instead of replacing.
    Copy(bool),
    /// Read the key help, exactly like F1.
    Help,
}

/// Tracks one gesture from the first finger down to the last finger up.
#[derive(Debug, Default)]
pub(crate) struct State {
    fingers: u32,
    primary: Option<u64>,
    origin: (f32, f32),
    announced: (f32, f32),
    started: Option<Instant>,
    second: Option<(Instant, (f32, f32), (f32, f32))>,
}

impl State {
    /// Feeds one touch event and returns what should happen, if anything.
    pub(crate) fn event(
        &mut self,
        phase: TouchPhase,
        id: u64,
        at: (f32, f32),
        now: Instant,
    ) -> Option<Gesture> {
        match phase {
            TouchPhase::Started => {
                if self.fingers == 0 {
                    self.primary = Some(id);
                    self.origin = at;
                    self.announced = at;
                    self.started = Some(now);
                    self.second = None;
                }
                self.fingers = self.fingers.saturating_add(1);
                if self.fingers == 2 {
                    self.second = Some((now, at, at));
                }
                Some(Gesture::Pointer(at))
            }
            TouchPhase::Moved => {
                if self.primary == Some(id) {
                    if distance(self.announced, at) >= MOVE_STEP {
                        self.announced = at;
                        return Some(Gesture::Pointer(at));
                    }
                    return None;
                }
                if let Some((when, origin, _)) = self.second {
                    self.second = Some((when, origin, at));
                }
                Some(Gesture::Pointer(at))
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if self.primary != Some(id) {
                    if let Some((when, origin, _)) = self.second {
                        self.second = Some((when, origin, at));
                    }
                }
                self.fingers = self.fingers.saturating_sub(1);
                if self.fingers > 0 {
                    return None;
                }
                let gesture = if phase == TouchPhase::Ended {
                    self.classify(at, now)
                } else {
                    None
                };
                self.primary = None;
                self.started = None;
                self.second = None;
                gesture
            }
        }
    }

    fn classify(&self, at: (f32, f32), now: Instant) -> Option<Gesture> {
        if let Some((when, origin, end)) = self.second {
            let (dx, dy) = (end.0 - origin.0, end.1 - origin.1);
            if dy >= SWIPE {
                return Some(Gesture::Copy(false));
            }
            if dy <= -SWIPE {
                return Some(Gesture::Copy(true));
            }
            if dx.abs() >= SWIPE {
                return None;
            }
            if now.saturating_duration_since(when) >= LONG_PRESS {
                return Some(Gesture::Help);
            }
            return None;
        }
        let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
        if dx.abs().max(dy.abs()) >= SWIPE {
            let key = if dx.abs() >= dy.abs() {
                if dx > 0. {
                    NamedKey::ArrowRight
                } else {
                    NamedKey::ArrowLeft
                }
            } else if dy > 0. {
                NamedKey::ArrowDown
            } else {
                NamedKey::ArrowUp
            };
            return Some(Gesture::Key(Key::Named(key)));
        }
        let held = self
            .started
            .map_or(Duration::ZERO, |started| now.saturating_duration_since(started));
        if held >= LONG_PRESS {
            return Some(Gesture::Key(Key::Named(NamedKey::Escape)));
        }
        Some(Gesture::Click(at))
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: u64 = 1;
    const TWO: u64 = 2;

    fn press(state: &mut State, id: u64, at: (f32, f32), now: Instant) -> Option<Gesture> {
        state.event(TouchPhase::Started, id, at, now)
    }

    fn release(state: &mut State, id: u64, at: (f32, f32), now: Instant) -> Option<Gesture> {
        state.event(TouchPhase::Ended, id, at, now)
    }

    #[test]
    fn a_tap_clicks_where_the_finger_left() {
        let start = Instant::now();
        let mut state = State::default();
        assert_eq!(
            press(&mut state, ONE, (100., 200.), start),
            Some(Gesture::Pointer((100., 200.)))
        );
        let gesture = release(&mut state, ONE, (104., 202.), start + Duration::from_millis(80));
        assert_eq!(gesture, Some(Gesture::Click((104., 202.))));
    }

    #[test]
    fn a_swipe_sends_an_arrow_key() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 200.), start);
        let gesture = release(&mut state, ONE, (100., 400.), start + Duration::from_millis(150));
        assert_eq!(gesture, Some(Gesture::Key(Key::Named(NamedKey::ArrowDown))));
    }

    #[test]
    fn a_long_press_sends_escape() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (150., 180.), start);
        let gesture = release(&mut state, ONE, (152., 181.), start + Duration::from_millis(900));
        assert_eq!(gesture, Some(Gesture::Key(Key::Named(NamedKey::Escape))));
    }

    #[test]
    fn a_two_finger_swipe_copies() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 100.), start);
        assert_eq!(
            press(&mut state, TWO, (200., 100.), start),
            Some(Gesture::Pointer((200., 100.)))
        );
        assert_eq!(
            release(&mut state, ONE, (100., 100.), start + Duration::from_millis(100)),
            None
        );
        let gesture = release(&mut state, TWO, (200., 400.), start + Duration::from_millis(200));
        assert_eq!(gesture, Some(Gesture::Copy(false)));
    }

    #[test]
    fn a_two_finger_long_press_reads_help() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 100.), start);
        press(&mut state, TWO, (200., 100.), start);
        release(&mut state, ONE, (100., 100.), start + Duration::from_millis(100));
        let gesture = release(&mut state, TWO, (201., 101.), start + Duration::from_millis(1200));
        assert_eq!(gesture, Some(Gesture::Help));
    }

    #[test]
    fn a_cancelled_touch_does_nothing() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 200.), start);
        let gesture = state.event(
            TouchPhase::Cancelled,
            ONE,
            (100., 200.),
            start + Duration::from_millis(50),
        );
        assert_eq!(gesture, None);
    }
}
