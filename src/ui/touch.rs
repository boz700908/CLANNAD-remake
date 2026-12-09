//! Touch gestures: turns touch-screen input into the requests the rest of the
//! UI already understands.
//!
//! Nothing here runs unless the window actually reports touch events, so a
//! desktop mouse or trackpad keeps its existing behaviour. The mapping follows
//! the accessibility spec: one finger explores, so a tap only moves the pointer
//! and a double tap is what confirms; a swipe asks for a direction; a long
//! press asks to cancel. Two fingers copy the line when they go left, append it
//! when they go right, cancel when they go down, read the key help when they
//! stay down, and turn fast-forward on or off when they tap twice.
//!
//! No gesture names a key. Each one produces an [`Intent`], the same kind of
//! request a key press produces, so a page answers both through one entry.
use std::time::{Duration, Instant};

use winit::event::TouchPhase;

use super::Intent;

/// A finger movement shorter than this is not forwarded as a pointer move.
const MOVE_STEP: f32 = 6.;
/// A movement at least this long in one axis counts as a swipe.
const SWIPE: f32 = 90.;
/// How long a still finger has to stay down to count as a long press.
const LONG_PRESS: Duration = Duration::from_millis(600);
/// Two taps count as a double tap when they are at most this far apart in time.
const DOUBLE_TAP: Duration = Duration::from_millis(400);
/// ...and at most this far apart on screen.
const TAP_SLOP: f32 = 60.;

/// What a finished touch gesture asks the application to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Move the pointer so hover highlights and announcements follow the finger.
    Pointer((f32, f32)),
    /// A complete click at the given logical position.
    Click((f32, f32)),
    /// A request, whichever key or gesture would have made it.
    Intent(Intent),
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
    /// When the last one-finger tap ended, and where it landed.
    tap: Option<(Instant, (f32, f32))>,
    /// When the last two-finger tap ended.
    two_finger_tap: Option<Instant>,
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

    fn classify(&mut self, at: (f32, f32), now: Instant) -> Option<Gesture> {
        if let Some((when, origin, end)) = self.second {
            return self.classify_two_fingers(when, origin, end, now);
        }
        let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
        if dx.abs().max(dy.abs()) >= SWIPE {
            self.tap = None;
            let intent = if dx.abs() >= dy.abs() {
                if dx > 0. {
                    Intent::Right
                } else {
                    Intent::Left
                }
            } else if dy > 0. {
                Intent::Down
            } else {
                Intent::Up
            };
            return Some(Gesture::Intent(intent));
        }
        let held = self
            .started
            .map_or(Duration::ZERO, |started| now.saturating_duration_since(started));
        if held >= LONG_PRESS {
            self.tap = None;
            return Some(Gesture::Intent(Intent::Cancel));
        }
        // One tap only moves the pointer, so a screen reader user can explore
        // what is on screen without activating it; the second tap of a double
        // tap is the one that confirms.
        let repeated = self.tap.is_some_and(|(ended, landed)| {
            now.saturating_duration_since(ended) <= DOUBLE_TAP && distance(landed, at) <= TAP_SLOP
        });
        if repeated {
            self.tap = None;
            return Some(Gesture::Click(at));
        }
        self.tap = Some((now, at));
        Some(Gesture::Pointer(at))
    }

    fn classify_two_fingers(
        &mut self,
        when: Instant,
        origin: (f32, f32),
        end: (f32, f32),
        now: Instant,
    ) -> Option<Gesture> {
        let (dx, dy) = (end.0 - origin.0, end.1 - origin.1);
        if dx.abs().max(dy.abs()) >= SWIPE {
            self.two_finger_tap = None;
            let intent = if dx.abs() >= dy.abs() {
                if dx > 0. {
                    Intent::AppendCopy
                } else {
                    Intent::Copy
                }
            } else {
                Intent::Cancel
            };
            return Some(Gesture::Intent(intent));
        }
        if now.saturating_duration_since(when) >= LONG_PRESS {
            self.two_finger_tap = None;
            return Some(Gesture::Intent(Intent::Help));
        }
        let repeated = self
            .two_finger_tap
            .is_some_and(|ended| now.saturating_duration_since(ended) <= DOUBLE_TAP);
        if repeated {
            self.two_finger_tap = None;
            return Some(Gesture::Intent(Intent::Skip));
        }
        self.two_finger_tap = Some(now);
        None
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
    fn a_tap_only_moves_the_pointer() {
        let start = Instant::now();
        let mut state = State::default();
        assert_eq!(
            press(&mut state, ONE, (100., 200.), start),
            Some(Gesture::Pointer((100., 200.)))
        );
        let gesture = release(&mut state, ONE, (104., 202.), start + Duration::from_millis(80));
        assert_eq!(gesture, Some(Gesture::Pointer((104., 202.))));
    }

    #[test]
    fn a_double_tap_clicks_where_the_second_tap_lands() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 200.), start);
        release(&mut state, ONE, (100., 200.), start + Duration::from_millis(60));
        let second = start + Duration::from_millis(200);
        press(&mut state, ONE, (102., 200.), second);
        let gesture = release(&mut state, ONE, (102., 200.), second + Duration::from_millis(60));
        assert_eq!(gesture, Some(Gesture::Click((102., 200.))));
    }

    #[test]
    fn a_second_tap_far_away_starts_a_new_one() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 200.), start);
        release(&mut state, ONE, (100., 200.), start + Duration::from_millis(60));
        let second = start + Duration::from_millis(200);
        press(&mut state, ONE, (400., 500.), second);
        let gesture = release(&mut state, ONE, (400., 500.), second + Duration::from_millis(60));
        assert_eq!(gesture, Some(Gesture::Pointer((400., 500.))));
    }

    #[test]
    fn a_swipe_asks_for_a_direction() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 200.), start);
        let gesture = release(&mut state, ONE, (100., 400.), start + Duration::from_millis(150));
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Down)));
    }

    #[test]
    fn a_long_press_asks_to_cancel() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (150., 180.), start);
        let gesture = release(&mut state, ONE, (152., 181.), start + Duration::from_millis(900));
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Cancel)));
    }

    fn two_fingers(
        state: &mut State,
        from: (f32, f32),
        to: (f32, f32),
        start: Instant,
    ) -> Option<Gesture> {
        press(state, ONE, from, start);
        press(state, TWO, (from.0 + 100., from.1), start);
        release(state, ONE, from, start + Duration::from_millis(100));
        release(
            state,
            TWO,
            (to.0 + 100., to.1),
            start + Duration::from_millis(200),
        )
    }

    #[test]
    fn a_two_finger_swipe_left_copies() {
        let start = Instant::now();
        let mut state = State::default();
        let gesture = two_fingers(&mut state, (300., 100.), (100., 100.), start);
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Copy)));
    }

    #[test]
    fn a_two_finger_swipe_right_appends() {
        let start = Instant::now();
        let mut state = State::default();
        let gesture = two_fingers(&mut state, (100., 100.), (300., 100.), start);
        assert_eq!(gesture, Some(Gesture::Intent(Intent::AppendCopy)));
    }

    #[test]
    fn a_two_finger_swipe_down_cancels() {
        let start = Instant::now();
        let mut state = State::default();
        let gesture = two_fingers(&mut state, (100., 100.), (100., 300.), start);
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Cancel)));
    }

    #[test]
    fn a_two_finger_long_press_reads_help() {
        let start = Instant::now();
        let mut state = State::default();
        press(&mut state, ONE, (100., 100.), start);
        press(&mut state, TWO, (200., 100.), start);
        release(&mut state, ONE, (100., 100.), start + Duration::from_millis(100));
        let gesture = release(&mut state, TWO, (201., 101.), start + Duration::from_millis(1200));
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Help)));
    }

    #[test]
    fn a_two_finger_double_tap_skips() {
        let start = Instant::now();
        let mut state = State::default();
        assert_eq!(
            two_fingers(&mut state, (100., 100.), (102., 101.), start),
            None
        );
        let again = start + Duration::from_millis(300);
        let gesture = two_fingers(&mut state, (101., 100.), (103., 101.), again);
        assert_eq!(gesture, Some(Gesture::Intent(Intent::Skip)));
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
