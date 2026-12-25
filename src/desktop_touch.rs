//! Native desktop touch ownership. Recognition stays in the shared game gesture model.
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

// MI_WP_SIGNATURE is shared by touch and pen. Only touch sets bit 0x80;
// pen compatibility mouse messages must retain the original button semantics.
#[cfg(any(target_os = "windows", test))]
fn promoted_pointer_mouse(message: u32, extra: usize) -> bool {
    let mouse_message = matches!(message, 0x0200..=0x020e);
    mouse_message && extra & 0xffff_ff00 == 0xff51_5700 && extra & 0x80 != 0
}

#[cfg(any(target_os = "windows", test))]
#[derive(Default)]
struct PointerTypes {
    kinds: HashMap<u32, bool>,
}
#[cfg(any(target_os = "windows", test))]
impl PointerTypes {
    fn observe(&mut self, target: isize, hwnd: isize, id: u32, kind: Option<bool>) {
        if target != 0 && target == hwnd
            && let Some(kind) = kind
        {
            self.kinds.insert(id, kind);
        }
    }
    fn is_pen(&self, id: u64) -> bool {
        u32::try_from(id).ok()
            .and_then(|id| self.kinds.get(&id)).copied().unwrap_or(false)
    }
    fn clear(&mut self) {
        self.kinds.clear();
    }
}

#[cfg(target_os = "windows")]
fn pointer_type(id: u32) -> Option<bool> {
    let mut kind = 0;
    // SAFETY: kind is a valid output slot. A failed lookup supplies no type.
    (unsafe { windows_sys::Win32::UI::Input::Pointer::GetPointerType(id, &mut kind) } != 0)
        .then_some(kind == windows_sys::Win32::UI::WindowsAndMessaging::PT_PEN)
}

#[derive(Clone, Default)]
pub(crate) struct NativeWindow {
    #[cfg(target_os = "windows")]
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    #[cfg(target_os = "windows")]
    pointer_types: std::sync::Arc<std::sync::Mutex<PointerTypes>>,
}
impl NativeWindow {
    pub fn attach(&self, window: &winit::window::Window) {
        self.clear();
        #[cfg(target_os = "windows")]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                self.hwnd
                    .store(handle.hwnd.get(), std::sync::atomic::Ordering::Release);
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = window;
    }
    pub fn clear_pointer_types(&self) {
        #[cfg(target_os = "windows")]
        self.pointer_types.lock().unwrap_or_else(|error| error.into_inner()).clear();
    }
    pub fn clear(&self) {
        #[cfg(target_os = "windows")]
        self.hwnd.store(0, std::sync::atomic::Ordering::Release);
        self.clear_pointer_types();
    }
    pub fn is_pen_touch(&self, touch: &Touch) -> bool {
        #[cfg(target_os = "windows")]
        {
            let target = self.hwnd.load(std::sync::atomic::Ordering::Acquire);
            let Ok(id) = u32::try_from(touch.id) else { return false; };
            let kind = pointer_type(id);
            let mut types = self.pointer_types.lock().unwrap_or_else(|error| error.into_inner());
            // Winit can emit several pointers from one native frame history.
            // Query this ID too, rather than only classifying the MSG's ID.
            types.observe(target, target, id, kind);
            // End/Cancel never deletes a type. A delayed old End must not erase
            // a newly reused ID's type. SDK observations replace that type;
            // focus loss, window replacement and destruction clear the cache.
            return target != 0 && types.is_pen(touch.id);
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = touch;
            false
        }
    }
}
#[cfg(any(target_os = "windows", test))]
fn promoted_for_window(target: isize, hwnd: isize, message: u32, extra: usize) -> bool {
    target != 0 && target == hwnd && promoted_pointer_mouse(message, extra)
}
pub(crate) fn install(builder: &mut winit::event_loop::EventLoopBuilder<()>) -> NativeWindow {
    let window = NativeWindow::default();
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageExtraInfo, MSG};
        use winit::platform::windows::EventLoopBuilderExtWindows;
        let target = window.hwnd.clone();
        let pointer_types = window.pointer_types.clone();
        builder.with_msg_hook(move |message| {
            // SAFETY: winit passes a live MSG for the duration of this callback.
            let message = unsafe { &*(message.cast::<MSG>()) };
            let target = target.load(std::sync::atomic::Ordering::Acquire);
            let hwnd = message.hwnd as isize;
            if target != 0 && target == hwnd {
                // WM_KILLFOCUS / WM_DESTROY / WM_NCDESTROY clear all old IDs.
                if matches!(message.message, 0x0008 | 0x0002 | 0x0082) {
                    pointer_types.lock().unwrap_or_else(|error| error.into_inner()).clear();
                } else if matches!(message.message, 0x0245..=0x0247) {
                    let id = (message.wParam & 0xffff) as u32;
                    let kind = pointer_type(id);
                    pointer_types.lock().unwrap_or_else(|error| error.into_inner())
                        .observe(target, hwnd, id, kind);
                }
            }
            // Original WM_POINTER / WM_TOUCH messages always pass to winit.
            promoted_for_window(
                target,
                hwnd,
                message.message,
                unsafe { GetMessageExtraInfo() } as usize,
            )
        });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = builder;
    window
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
    #[test]
    fn pen_compatibility_left_right_and_side_buttons_still_use_the_mouse_path() {
        for message in [0x0200, 0x0201, 0x0202, 0x0203, 0x0204, 0x0205,
                        0x0206, 0x020b, 0x020c, 0x020d] {
            for extra in [0xff51_5700, 0xff51_5701, 0xff51_577f] {
                assert!(!promoted_for_window(42, 42, message, extra),
                    "pen compatibility mouse message was swallowed");
            }
            assert!(promoted_for_window(42, 42, message, 0xff51_5780),
                "finger-generated compatibility message would duplicate touch");
        }
    }

    #[test]
    fn native_pen_classification_is_exact_window_and_cannot_erase_reused_ids_on_end() {
        let mut types = PointerTypes::default();
        types.observe(42, 99, 1, Some(true));
        types.observe(0, 0, 1, Some(true));
        assert!(!types.is_pen(1), "native dialog/unknown HWND leaked into game types");
        types.observe(42, 42, 1, Some(true));
        for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended,
                      TouchPhase::Cancelled] {
            assert!(types.is_pen(touch(1, phase).id));
        }
        // A new finger reusing a pen ID replaces the old SDK observation.
        types.observe(42, 42, 1, Some(false));
        assert!(!types.is_pen(touch(1, TouchPhase::Started).id));
        assert!(!types.is_pen(touch(1, TouchPhase::Ended).id));
        // The reverse reuse is retained even when an old End is examined.
        types.observe(42, 42, 1, Some(true));
        assert!(types.is_pen(touch(1, TouchPhase::Ended).id));
        assert!(types.is_pen(touch(1, TouchPhase::Started).id));
        types.observe(42, 42, 1, None);
        assert!(types.is_pen(1), "failed end-of-contact lookup forgot a known pen");
        types.clear();
        assert!(!types.is_pen(1));
        types.observe(42, 42, 1, Some(false));
        assert!(!types.is_pen(1));
    }

    #[test]
    fn ignored_native_pen_never_cancels_or_claims_the_finger_contact() {
        let mut types = PointerTypes::default();
        types.observe(42, 42, 1, Some(false));
        types.observe(42, 42, 2, Some(true));
        let mut contacts = Contacts::default();
        let finger = contacts.track(&touch(1, TouchPhase::Started));
        for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended,
                      TouchPhase::Cancelled] {
            let pen = touch(2, phase);
            if !types.is_pen(pen.id) {
                contacts.track(&pen);
            }
        }
        assert!(finger.is_some());
        assert_eq!(contacts.track(&touch(1, TouchPhase::Ended)), finger);
        assert!(contacts.track(&touch(2, TouchPhase::Moved)).is_none());
    }

    #[test]
    fn promoted_pointer_filter_keeps_real_mouse_keyboard_and_native_touch() {
        assert!(!promoted_for_window(0, 0, 0x0201, 0xff51_5780));
        assert!(promoted_for_window(42, 42, 0x0201, 0xff51_5780));
        assert!(
            !promoted_for_window(42, 99, 0x0201, 0xff51_5780),
            "native dialog HWND was intercepted"
        );
        assert!(
            !promoted_for_window(42, 42, 0x0201, 0),
            "real mouse on game window was intercepted"
        );
        for message in 0x0200..=0x020e {
            assert!(promoted_pointer_mouse(message, 0xff51_5780));
            assert!(promoted_pointer_mouse(message, 0xff51_57bf));
            assert!(!promoted_pointer_mouse(message, 0));
            assert!(!promoted_pointer_mouse(message, 0xff51_5700));
            assert!(!promoted_pointer_mouse(message, 0x1234_5780));
        }
        for message in [0x0100, 0x0240, 0x0245, 0x0246, 0x0247] {
            assert!(!promoted_pointer_mouse(message, 0xff51_5780));
        }
    }
}
