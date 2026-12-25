//! Native touch ownership. Recognition stays in the shared game gesture model.
use std::collections::HashMap;
use winit::event::{DeviceId, Touch, TouchPhase};

#[derive(Default)]
pub(crate) struct Contacts {
    ids: HashMap<(DeviceId, u64), u64>,
    next: u64,
}
impl Contacts {
    pub fn clear(&mut self) {
        self.ids.clear();
    }
    pub fn track(&mut self, touch: &Touch) -> Option<u64> {
        let key = (touch.device_id, touch.id);
        match touch.phase {
            TouchPhase::Started => {
                if let Some(id) = self.ids.get(&key) {
                    return Some(*id);
                }
                let id = self.next;
                self.next = self.next.wrapping_add(1);
                self.ids.insert(key, id);
                Some(id)
            }
            TouchPhase::Moved => self.ids.get(&key).copied(),
            TouchPhase::Ended => self.ids.remove(&key),
            TouchPhase::Cancelled => {
                let id = self.ids.get(&key).copied().unwrap_or(0);
                self.clear();
                Some(id)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn touch(id: u64, phase: TouchPhase) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: (20., 30.).into(),
            force: None,
            id,
        }
    }
    #[test]
    fn contact_lifetime_drops_stale_moves_and_resets_cancelled_sequences() {
        let mut contacts = Contacts::default();
        assert!(contacts.track(&touch(1, TouchPhase::Moved)).is_none());
        let first = contacts.track(&touch(1, TouchPhase::Started)).unwrap();
        assert_eq!(contacts.track(&touch(1, TouchPhase::Started)), Some(first));
        let second = contacts.track(&touch(2, TouchPhase::Started)).unwrap();
        assert_ne!(first, second);
        assert_eq!(contacts.track(&touch(1, TouchPhase::Ended)), Some(first));
        assert!(contacts.track(&touch(1, TouchPhase::Moved)).is_none());
        assert_eq!(
            contacts.track(&touch(2, TouchPhase::Cancelled)),
            Some(second)
        );
        assert!(contacts.track(&touch(2, TouchPhase::Moved)).is_none());
        contacts.track(&touch(3, TouchPhase::Started));
        contacts.clear();
        assert!(contacts.track(&touch(3, TouchPhase::Ended)).is_none());
    }
}
