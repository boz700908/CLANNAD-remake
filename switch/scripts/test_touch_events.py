"""Exercise the actual patched sampler with host types; native ABI still needs CI/device tests."""
from pathlib import Path
import os
import re
import subprocess
import tempfile
import unittest


def event_loop_source():
    patch = (Path(__file__).resolve().parents[1] / "patches/winit.patch").read_text(encoding="utf-8")
    section = patch.split("+++ b/src/platform_impl/nx/event_loop.rs\n", 1)[1]
    section = section.split("\ndiff ", 1)[0]
    return "".join(line[1:] for line in section.splitlines(keepends=True) if line.startswith("+"))


def routine(source, name):
    start = source.index("fn " + name + "(")
    opening = source.index("{", start)
    end = re.search(r"^}", source[opening + 1:], re.MULTILINE)
    if end is None:
        raise AssertionError("Missing function boundary: " + name)
    return source[start:opening + 1 + end.end()] + "\n"


class NativeTouchEvents(unittest.TestCase):
    def test_real_sampler_preserves_contacts_order_and_release_positions(self):
        source = event_loop_source()
        # The ABI-neutral harness substitutes only external data types. Both
        # production functions below are extracted unchanged from winit.patch.
        harness = r'''
use std::collections::VecDeque;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position { pub x: f64, pub y: f64 }
impl From<(f64, f64)> for Position {
    fn from(value: (f64, f64)) -> Self { Self { x: value.0, y: value.1 } }
}
mod event {
    #[derive(Clone, Copy, Debug, PartialEq)] pub struct DeviceId;
    #[derive(Clone, Copy, Debug, PartialEq)] pub enum TouchPhase { Started, Moved, Ended }
    #[derive(Clone, Debug)] pub struct Touch {
        pub device_id: DeviceId, pub phase: TouchPhase, pub location: super::Position,
        pub force: Option<()>, pub id: u64,
    }
    #[derive(Clone, Debug)] pub enum WindowEvent { Touch(Touch) }
}
mod ffi {
    #[derive(Clone, Copy, Default)]
    pub struct HidTouchState { pub finger_id: u32, pub x: u32, pub y: u32 }
}
use event::TouchPhase;
'''
        harness += routine(source, "update_touch_contacts") + routine(source, "finger")
        harness += r'''
fn sample(id: u32, x: u32, y: u32) -> ffi::HidTouchState {
    ffi::HidTouchState { finger_id: id, x, y }
}
fn events(out: &mut VecDeque<event::WindowEvent>) -> Vec<(u64, TouchPhase, (f64, f64))> {
    out.drain(..).map(|event| match event {
        event::WindowEvent::Touch(touch) => {
            assert_eq!(touch.device_id, event::DeviceId);
            assert!(touch.force.is_none());
            (touch.id, touch.phase, (touch.location.x, touch.location.y))
        }
    }).collect()
}
#[test]
fn every_contact_starts_in_native_order_without_a_mouse_action() {
    let mut previous = Vec::new(); let mut out = VecDeque::new();
    update_touch_contacts(&mut previous, &[sample(9, 100, 200), sample(2, 300, 400)], event::DeviceId, &mut out);
    assert_eq!(events(&mut out), vec![(9, TouchPhase::Started, (100., 200.)), (2, TouchPhase::Started, (300., 400.))]);
}
#[test]
fn new_fingers_start_before_existing_contacts_move() {
    let mut previous = vec![sample(9, 100, 200)]; let mut out = VecDeque::new();
    update_touch_contacts(&mut previous, &[sample(9, 120, 230), sample(5, 600, 500)], event::DeviceId, &mut out);
    assert_eq!(events(&mut out), vec![(5, TouchPhase::Started, (600., 500.)), (9, TouchPhase::Moved, (120., 230.))]);
}
#[test]
fn lifted_contacts_end_at_last_position_and_never_transfer_their_id() {
    let mut previous = vec![sample(9, 100, 200), sample(2, 300, 400)]; let mut out = VecDeque::new();
    update_touch_contacts(&mut previous, &[sample(9, 120, 230), sample(5, 600, 500)], event::DeviceId, &mut out);
    assert_eq!(events(&mut out), vec![(2, TouchPhase::Ended, (300., 400.)), (5, TouchPhase::Started, (600., 500.)), (9, TouchPhase::Moved, (120., 230.))]);
    update_touch_contacts(&mut previous, &[], event::DeviceId, &mut out);
    assert_eq!(events(&mut out), vec![(9, TouchPhase::Ended, (120., 230.)), (5, TouchPhase::Ended, (600., 500.))]);
    assert!(previous.is_empty());
}
'''
        with tempfile.TemporaryDirectory(prefix="switch-touch-events-") as temporary:
            root = Path(temporary)
            rust = root / "sampler.rs"
            binary = root / ("sampler.exe" if os.name == "nt" else "sampler")
            rust.write_text(harness, encoding="utf-8")
            subprocess.run(["rustc", "--edition=2024", "--test", str(rust), "-o", str(binary)], check=True)
            subprocess.run([str(binary)], check=True)


if __name__ == "__main__":
    unittest.main()
