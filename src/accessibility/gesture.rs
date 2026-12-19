//! Semantic touch recognizer. Ordinary taps are exploration, never activation.
//! A bridge must suppress the ordinary game gesture path for this whole sequence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Cancel,
    Copy,
    AppendCopy,
    Skip,
    SkipHoldStart,
    SkipHoldEnd,
    Explore(f32, f32),
}
#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Start,
    Move,
    End,
    Cancel,
}
#[derive(Clone, Copy)]
struct Contact {
    id: u64,
    x: f32,
    y: f32,
    down: bool,
}
#[derive(Default)]
pub struct Gestures {
    contacts: Vec<Contact>,
    origin: (f32, f32),
    position: (f32, f32),
    started: u64,
    fingers: usize,
    previous_tap: Option<(u64, usize, f32, f32)>,
    double: bool,
    hold: bool,
    consumed: bool,
    exploring: bool,
    moved: bool,
}
impl Gestures {
    pub fn exploring(&self) -> bool {
        self.exploring
    }
    pub fn cancel(&mut self) -> Vec<Action> {
        let held = self.hold;
        *self = Self::default();
        if held {
            vec![Action::SkipHoldEnd]
        } else {
            vec![]
        }
    }
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        if self.contacts.is_empty() {
            if let Some((time, fingers, x, y)) = self.previous_tap
                && now.saturating_sub(time) > 400
            {
                self.previous_tap = None;
                return if fingers == 1 {
                    vec![Action::Explore(x, y)]
                } else {
                    vec![]
                };
            }
        }
        if self.contacts.is_empty() || self.contacts.iter().any(|c| !c.down) || self.consumed {
            return vec![];
        }
        if self.fingers == 2 && self.double && !self.hold && now.saturating_sub(self.started) >= 200
        {
            self.hold = true;
            return vec![Action::SkipHoldStart];
        }
        if self.fingers == 1 && !self.moved && now.saturating_sub(self.started) >= 500 {
            self.consumed = true;
            return vec![Action::Cancel];
        }
        vec![]
    }
    pub fn update(&mut self, id: u64, phase: Phase, x: f32, y: f32, now: u64) -> Vec<Action> {
        if matches!(phase, Phase::Cancel) {
            return self.cancel();
        }
        let mut result = vec![];
        match phase {
            Phase::Start => {
                if self.contacts.is_empty() {
                    self.origin = (x, y);
                    self.position = (x, y);
                    self.started = now;
                    self.fingers = 1;
                    self.consumed = false;
                    self.moved = false;
                    self.exploring = false;
                    self.hold = false;
                    self.double = self
                        .previous_tap
                        .is_some_and(|(time, n, _, _)| n == 1 && now.saturating_sub(time) <= 400);
                }
                if self.contacts.iter().any(|c| c.id == id) {
                    return result;
                }
                self.contacts.push(Contact {
                    id,
                    x,
                    y,
                    down: true,
                });
                self.fingers = self.fingers.max(self.contacts.len());
                if self.fingers == 2 {
                    self.origin = self.center();
                    self.position = self.origin;
                    self.double = self
                        .previous_tap
                        .is_some_and(|(time, n, _, _)| n == 2 && now.saturating_sub(time) <= 400);
                } else if self.fingers > 2 {
                    return self.cancel();
                }
            }
            Phase::Move | Phase::End => {
                let Some(contact) = self.contacts.iter_mut().find(|c| c.id == id) else {
                    return result;
                };
                contact.x = x;
                contact.y = y;
                self.position = self.center();
                let (dx, dy) = (
                    self.position.0 - self.origin.0,
                    self.position.1 - self.origin.1,
                );
                if dx.hypot(dy) > 16. {
                    self.moved = true;
                }
                // Move after an initial hold is exploration, not a swipe or click.
                if self.fingers == 1
                    && !self.double
                    && self.moved
                    && now.saturating_sub(self.started) >= 250
                    && !self.consumed
                {
                    self.exploring = true;
                    result.push(Action::Explore(x, y));
                }
                if matches!(phase, Phase::End) {
                    // Keep released contacts until the whole gesture ends, so
                    // lifting one finger does not shift the centroid into a swipe.
                    if let Some(contact) = self.contacts.iter_mut().find(|c| c.id == id) {
                        contact.down = false;
                    }
                    if self.hold {
                        self.hold = false;
                        self.consumed = true;
                        result.push(Action::SkipHoldEnd);
                    }
                    if self.contacts.iter().all(|c| !c.down) {
                        if self.consumed || self.exploring {
                            self.previous_tap = None;
                        }
                        if !self.consumed && !self.exploring {
                            if dx.abs().max(dy.abs()) > 32. {
                                let direction = if dx.abs() > dy.abs() {
                                    if dx > 0. { Action::Right } else { Action::Left }
                                } else if dy > 0. {
                                    Action::Down
                                } else {
                                    Action::Up
                                };
                                let action = if self.fingers == 2 {
                                    match direction {
                                        Action::Left => Some(Action::Copy),
                                        Action::Right => Some(Action::AppendCopy),
                                        Action::Down => Some(Action::Cancel),
                                        _ => None,
                                    }
                                } else {
                                    Some(direction)
                                };
                                result.extend(action);
                                self.previous_tap = None;
                            } else if self.double {
                                result.push(if self.fingers == 2 {
                                    Action::Skip
                                } else {
                                    Action::Confirm
                                });
                                self.previous_tap = None;
                            } else {
                                self.previous_tap = Some((now, self.fingers, x, y));
                            }
                        }
                        self.contacts.clear();
                    }
                }
            }
            Phase::Cancel => unreachable!(),
        }
        result
    }
    fn center(&self) -> (f32, f32) {
        let n = self.contacts.len().max(1) as f32;
        (
            self.contacts.iter().map(|c| c.x).sum::<f32>() / n,
            self.contacts.iter().map(|c| c.y).sum::<f32>() / n,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn double_tap_confirms_without_advancing_on_first_tap() {
        let mut g = Gestures::default();
        g.update(1, Phase::Start, 10., 10., 0);
        assert_eq!(g.update(1, Phase::End, 10., 10., 50), vec![]);
        g.update(2, Phase::Start, 10., 10., 100);
        assert_eq!(
            g.update(2, Phase::End, 10., 10., 160),
            vec![Action::Confirm]
        );
    }
    #[test]
    fn one_tap_explores_after_double_tap_deadline_and_double_tap_anywhere_only_confirms() {
        let mut g = Gestures::default();
        g.update(1, Phase::Start, 10., 10., 0);
        assert!(g.update(1, Phase::End, 10., 10., 50).is_empty());
        assert!(g.tick(450).is_empty());
        assert_eq!(g.tick(451), vec![Action::Explore(10., 10.)]);
        assert!(g.tick(500).is_empty());
        g.update(2, Phase::Start, 500., 500., 600);
        g.update(2, Phase::End, 500., 500., 650);
        g.update(3, Phase::Start, 600., 600., 700);
        assert_eq!(
            g.update(3, Phase::End, 600., 600., 750),
            vec![Action::Confirm]
        );
        assert!(g.tick(1200).is_empty());
    }
    #[test]
    fn cancel_releases_skip_hold() {
        let mut g = Gestures::default();
        g.update(1, Phase::Start, 0., 0., 0);
        g.update(2, Phase::Start, 20., 0., 10);
        g.update(1, Phase::End, 0., 0., 50);
        g.update(2, Phase::End, 20., 0., 60);
        g.update(3, Phase::Start, 0., 0., 100);
        g.update(4, Phase::Start, 20., 0., 110);
        assert_eq!(g.tick(350), vec![Action::SkipHoldStart]);
        assert_eq!(g.cancel(), vec![Action::SkipHoldEnd]);
        assert!(g.cancel().is_empty());
    }
    #[test]
    fn swipe_is_navigation_and_hold_is_back() {
        let mut g = Gestures::default();
        g.update(1, Phase::Start, 0., 0., 0);
        assert_eq!(g.update(1, Phase::End, 0., 100., 100), vec![Action::Down]);
        g.update(1, Phase::Start, 0., 0., 200);
        assert_eq!(g.tick(700), vec![Action::Cancel]);
        assert!(g.update(1, Phase::End, 0., 0., 800).is_empty());
    }
    #[test]
    fn widely_spaced_two_finger_taps_are_not_copy_swipes() {
        let mut g = Gestures::default();
        for base in [0, 100] {
            g.update(1, Phase::Start, 0., 0., base);
            g.update(2, Phase::Start, 200., 0., base + 10);
            assert!(g.update(1, Phase::End, 0., 0., base + 30).is_empty());
            let result = g.update(2, Phase::End, 200., 0., base + 40);
            assert_eq!(
                result,
                if base == 0 {
                    vec![]
                } else {
                    vec![Action::Skip]
                }
            );
        }
    }
}
