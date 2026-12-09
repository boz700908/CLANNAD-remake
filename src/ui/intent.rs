//! The player's intent, apart from how it was expressed.
//!
//! A key press and a finger are two ways of asking for the same thing. Both
//! end up as an [`Intent`], so a page handles one request instead of a key
//! event plus a gesture. The shape follows CPyMO's `cpymo_input`: the four
//! directions, confirm, cancel, skip, copy and append-copy, plus the two
//! requests this game adds for its screen reader, help and repeat.
use winit::keyboard::{Key, NamedKey};

/// One thing the player asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intent {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Cancel,
    /// Fast-forward: on or off, whichever comes next.
    Skip,
    /// Copy the line being read.
    Copy,
    /// Add the line being read to what is already copied.
    AppendCopy,
    /// Read the key help aloud.
    Help,
    /// Say the last announcement again.
    Repeat,
}

impl Intent {
    /// The intent a key expresses, when it expresses one.
    ///
    /// Character keys, and everything the key bindings own, are left alone:
    /// the page still receives those as keys, because only the page knows
    /// what a letter means there.
    pub(crate) fn from_key(key: &Key) -> Option<Self> {
        Some(match key {
            Key::Named(NamedKey::ArrowUp) => Self::Up,
            Key::Named(NamedKey::ArrowDown) => Self::Down,
            Key::Named(NamedKey::ArrowLeft) => Self::Left,
            Key::Named(NamedKey::ArrowRight) => Self::Right,
            Key::Named(NamedKey::Enter) => Self::Ok,
            // CPyMO answers to every key an Android device sends for "back".
            Key::Named(NamedKey::Escape | NamedKey::Cancel | NamedKey::ContextMenu) => Self::Cancel,
            _ => return None,
        })
    }

    /// The key press this intent is, for the intents that are nothing more.
    ///
    /// Pages are written in terms of keys, and rewriting every one of them
    /// would gain nothing: an arrow means an arrow wherever it came from.
    pub(crate) fn key(self) -> Option<Key> {
        Some(Key::Named(match self {
            Self::Up => NamedKey::ArrowUp,
            Self::Down => NamedKey::ArrowDown,
            Self::Left => NamedKey::ArrowLeft,
            Self::Right => NamedKey::ArrowRight,
            Self::Ok => NamedKey::Enter,
            Self::Cancel => NamedKey::Escape,
            Self::Skip | Self::Copy | Self::AppendCopy | Self::Help | Self::Repeat => {
                return None;
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directions_survive_a_round_trip() {
        for intent in [Intent::Up, Intent::Down, Intent::Left, Intent::Right] {
            let key = intent.key().expect("a direction is a key press");
            assert_eq!(Intent::from_key(&key), Some(intent));
        }
    }

    #[test]
    fn enter_and_escape_keep_their_meaning() {
        assert_eq!(
            Intent::from_key(&Key::Named(NamedKey::Enter)),
            Some(Intent::Ok)
        );
        assert_eq!(
            Intent::from_key(&Key::Named(NamedKey::Escape)),
            Some(Intent::Cancel)
        );
    }

    #[test]
    fn requests_that_are_not_keys_have_no_key() {
        assert_eq!(Intent::Copy.key(), None);
        assert_eq!(Intent::AppendCopy.key(), None);
        assert_eq!(Intent::Help.key(), None);
        assert_eq!(Intent::Repeat.key(), None);
    }
}
