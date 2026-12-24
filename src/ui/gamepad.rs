//! Controller routing, remapping and input presentation.
use super::{Action, HeldInput, Signal, Ui, View};
use clannad_remake::gamepad::{
    self as pad, Action as Pad, Button, Device, Direction, Event, Family,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
mod art;
mod design;
use winit::keyboard::{Key, NamedKey};

#[derive(Default)]
pub(super) struct State {
    pub presentation: pad::Presentation,
    pub system_pad: bool,
    manual: bool,
    devices: BTreeMap<u32, Device>,
    active: Option<Device>,
    capture: Option<Pad>,
    pending: Option<(Pad, Button)>,
    selected: Option<Pad>,
    guard_confirm: bool,
    scroll_remainder: f32,
    pressed: BTreeSet<Button>,
    highlights: [f32; 12],
    painted_at: Option<Instant>,
}
#[derive(Clone, Debug)]
pub enum Control {
    Surface(bool),
    Follow,
    Capture(Pad),
    Cancel,
    Swap,
    Pick(Button),
    Icons,
}
impl Ui {
    pub(super) fn controller_swap_pending(&self) -> bool {
        self.controller.pending.is_some()
    }
    pub(super) fn accessibility_capturing(&self) -> bool {
        (self.controller.capture.is_some() && self.controller.pending.is_none())
            || self.inputs.edit.is_some()
    }
    pub(super) fn controller_editing(&self) -> bool {
        self.updates.open()
            || self.controller.capture.is_some()
            || self.controller.pending.is_some()
            || self.inputs.edit.is_some()
            || self.panel.dragging.is_some()
            || self.panel.reset.is_some()
    }
    pub(super) fn controller_back_hint(&self) -> Option<&'static str> {
        self.controller.presentation.gamepad.then(|| {
            let family = self
                .settings
                .gamepad
                .icon_family
                .or_else(|| self.controller.active.as_ref().map(|d| d.family))
                .unwrap_or_default();
            self.settings.gamepad.bindings[&Pad::Cancel].label(family)
        })
    }
    pub fn keyboard_activity(&mut self) {
        self.controller_leave_page();
        self.controller.presentation.keyboard_mouse();
        if !self.controller.manual && !self.controller_editing() && self.controller.system_pad {
            self.set_controller_surface(false);
        }
    }
    pub fn mouse_activity(&mut self) {
        // A mouse can edit a controller setting without changing the object being edited.
        if self.view == View::Settings && self.settings_tab == 4 && self.controller.system_pad {
            self.controller.manual = true;
        }
        self.controller.presentation.keyboard_mouse();
        if let Some(point) = self.controller.presentation.last_pointer() {
            self.pointer_moved(point);
        }
    }
    pub(super) fn controller_leave_page(&mut self) {
        if self.view != View::Settings || self.settings_tab != 4 {
            self.controller.manual = false;
            self.controller.capture = None;
            self.controller.pending = None;
            self.controller.guard_confirm = false;
        }
    }
    pub fn controller_key(&mut self, key: &Key) -> bool {
        if self.accessibility_input_blocked() { return true; }
        self.controller_leave_page();
        if self.controller.pending.is_some() {
            if cfg!(feature = "accessibility") {
                return false;
            }
            if matches!(key, Key::Named(NamedKey::Enter)) {
                self.controller_control(Control::Swap);
            } else if matches!(key, Key::Named(NamedKey::Escape)) {
                self.controller_control(Control::Cancel);
            }
            return true;
        }
        if self.controller.capture.is_some() {
            if matches!(key, Key::Named(NamedKey::Escape)) {
                self.controller_control(Control::Cancel);
            }
            return true;
        }
        false
    }
    pub fn gamepad(&mut self, event: Event) -> Signal {
        if self.native_input.active() {return Signal::None;}
        if self.accessibility_input_blocked()
            && matches!(
                event,
                Event::Button { pressed: true, .. } | Event::Navigate(_) | Event::Scroll(..)
            )
        {
            return Signal::None;
        }
        self.controller_leave_page();
        match event {
            Event::Connected(device) => {
                self.notify(format!("已连接：{}", device.name));
                self.controller.devices.insert(device.id, device);
            }
            Event::Disconnected(device) => {
                self.release_input(HeldInput::Gamepad(device.id));
                self.controller.devices.remove(&device.id);
                if self
                    .controller
                    .active
                    .as_ref()
                    .is_some_and(|d| d.id == device.id)
                {
                    self.controller.active = None;
                    self.controller.pressed.clear();
                    self.controller.capture = None;
                    self.controller.pending = None;
                    let was_gamepad = self.controller.presentation.gamepad;
                    self.controller.presentation.keyboard_mouse();
                    if !self.controller.manual {
                        self.controller.system_pad = false;
                        self.panel.focus = None;
                    }
                    if was_gamepad {
                        self.automatic = false;
                        self.stop_skipping();
                        if self.view == View::Play {
                            self.perform(Action::Open(View::Pause));
                        }
                    }
                }
                self.notify(format!("{} 已断开，可继续触控", device.name));
            }
            Event::Reset => {
                self.controller.pressed.clear();
                self.inputs
                    .held
                    .retain(|source| !matches!(source, HeldInput::Gamepad(_)));
                self.set_skip_held(!self.inputs.held.is_empty());
            }
            Event::Active(device) => {
                if self
                    .controller
                    .active
                    .as_ref()
                    .is_some_and(|d| d.id != device.id)
                {
                    self.controller.pressed.clear();
                }
                self.controller.active = Some(device);
                self.controller.presentation.pad();
                // Park hover without changing keyboard focus or the real mouse anchor.
                self.cursor = (-1., -1.);
                self.menu.keyboard = true;
                if !self.controller.manual
                    && !self.controller_editing()
                    && !self.controller.system_pad
                {
                    self.set_controller_surface(true);
                    self.controller.guard_confirm =
                        self.view == View::Settings && self.settings_tab == 4;
                    self.panel.focus = self
                        .controller
                        .guard_confirm
                        .then_some(design::binding_rect(0));
                }
            }
            Event::Button {
                id,
                button,
                pressed,
            } => {
                if pressed {
                    self.accessibility_note_input();
                }
                if self.controller.active.as_ref().is_none_or(|d| d.id == id) {
                    if pressed {
                        self.controller.pressed.insert(button);
                    } else {
                        self.controller.pressed.remove(&button);
                    }
                }
                if !pressed {
                    if self.settings.gamepad.owner(button) == Some(Pad::Skip) {
                        self.release_input(HeldInput::Gamepad(id));
                    }
                    return Signal::None;
                }
                if self.controller.pending.is_some() {
                    if cfg!(feature = "accessibility") && button == Button::South {
                        return self
                            .accessibility_key(&Key::Named(NamedKey::Enter))
                            .unwrap_or(Signal::None);
                    }
                    match button {
                        Button::South => self.controller_control(Control::Swap),
                        Button::East => self.controller_control(Control::Cancel),
                        _ => {}
                    }
                    return Signal::None;
                }
                if self.controller.capture.is_some() {
                    self.capture_controller_button(button);
                    return Signal::None;
                }
                if self.inputs.edit.is_some() {
                    if cfg!(feature = "accessibility") {
                        match self.settings.gamepad.owner(button) {
                            Some(Pad::Confirm) => {
                                return self.accessibility_gesture(
                                    clannad_remake::accessibility::gesture::Action::Confirm,
                                );
                            }
                            Some(Pad::Cancel) => {
                                self.edit_binding(super::bindings::BindingAction::Cancel);
                                self.frame();
                            }
                            _ => {}
                        }
                        return Signal::None;
                    }
                    if button == Button::East {
                        self.edit_binding(super::bindings::BindingAction::Cancel);
                    }
                    return Signal::None;
                }
                if cfg!(feature = "accessibility")
                    && matches!(button, Button::LeftStick | Button::RightStick)
                {
                    self.accessibility_copy(button == Button::RightStick);
                    return Signal::None;
                }
                let Some(action) = self.settings.gamepad.owner(button) else {
                    return Signal::None;
                };
                if std::mem::take(&mut self.controller.guard_confirm) && action == Pad::Confirm {
                    return Signal::None;
                }
                if self.view == View::Settings
                    && self.panel.reset.is_none()
                    && !self.settings_design.page.ready()
                    && action == Pad::Confirm
                {
                    return Signal::None;
                }
                let play = self.view == View::Play;
                if action == Pad::Confirm
                    && let Some(signal) = self.accessibility_key(&Key::Named(NamedKey::Enter))
                {
                    return signal;
                }
                match action {
                    Pad::Confirm if play && !self.director.choice_options().is_empty() => {
                        return self
                            .choice_key(&Key::Named(NamedKey::Enter))
                            .unwrap_or(Signal::None);
                    }
                    Pad::Confirm if play => return self.perform(Action::Advance),
                    Pad::Confirm => return self.key_pressed(&Key::Named(NamedKey::Enter)),
                    Pad::Cancel if play && self.subscreen_history && self.subscreen_reading() => {
                        self.set_subscreen_history(false);
                        return Signal::None;
                    }
                    Pad::Cancel if play => return self.perform(Action::Open(View::Pause)),
                    Pad::Cancel => return self.key_pressed(&Key::Named(NamedKey::Escape)),
                    Pad::Pause if play => return self.perform(Action::Open(View::Pause)),
                    Pad::Pause => return self.key_pressed(&Key::Named(NamedKey::Escape)),
                    Pad::Hide if self.view == View::Load => return self.perform(Action::Continue),
                    Pad::Hide if play => return self.perform(Action::ToggleDialogue),
                    Pad::Auto if self.view == View::Load => {
                        return self.key_pressed(&Key::Named(NamedKey::Tab));
                    }
                    Pad::QuickSave if self.view == View::Load => {
                        return self.perform(Action::PickArchive(0));
                    }
                    Pad::Auto if play => return self.perform(Action::Auto),
                    Pad::Backlog
                        if play
                            && self.subscreen_reading()
                            && self.director.choice_options().is_empty() =>
                    {
                        self.set_subscreen_history(!self.subscreen_history);
                        return Signal::None;
                    }
                    Pad::Backlog if play => return self.perform(Action::Open(View::History)),
                    Pad::Replay if play => return self.perform(Action::Replay),
                    Pad::Rollback if play => return self.perform(Action::Rollback),
                    Pad::QuickSave if play || self.view == View::Save => {
                        return self.perform(Action::Save(0));
                    }
                    Pad::Skip if play => {
                        self.inputs.held.insert(HeldInput::Gamepad(id));
                        self.set_skip_held(true);
                    }
                    Pad::Replay if self.view == View::History => {
                        return self.controller_history_replay();
                    }
                    Pad::Rollback | Pad::Skip if self.view == View::Timeline => {
                        return self.perform(Action::Timeline(super::timeline::Control::Zoom(
                            if action == Pad::Skip { 1.2 } else { 1. / 1.2 },
                        )));
                    }
                    Pad::Backlog | Pad::Replay
                        if cfg!(feature = "accessibility") && self.view == View::Timeline =>
                    {
                        let shifted = self.accessibility.shift;
                        self.accessibility.shift = action == Pad::Backlog;
                        let signal = self
                            .accessibility_key(&Key::Named(NamedKey::Tab))
                            .unwrap_or(Signal::None);
                        self.accessibility.shift = shifted;
                        return signal;
                    }
                    Pad::Backlog | Pad::Replay
                        if self.view == View::Settings && self.panel.reset.is_none() =>
                    {
                        let tabs = [0, 5, 1, 2, 3, 4];
                        let at = tabs
                            .iter()
                            .position(|&tab| tab == self.settings_tab)
                            .unwrap_or(0);
                        let at = (at + if action == Pad::Backlog { 5 } else { 1 }) % tabs.len();
                        return self.perform(Action::SettingsTab(tabs[at]));
                    }
                    Pad::Backlog | Pad::Replay if matches!(self.view, View::Save | View::Load) => {
                        return self.key_pressed(&Key::Named(if action == Pad::Backlog {
                            NamedKey::PageUp
                        } else {
                            NamedKey::PageDown
                        }));
                    }
                    _ => {}
                }
            }
            Event::Navigate(direction) => {
                if cfg!(feature = "accessibility") && self.inputs.edit.is_some() {
                    return self.accessibility_gesture(
                        if matches!(direction, Direction::Up | Direction::Left) {
                            clannad_remake::accessibility::gesture::Action::Up
                        } else {
                            clannad_remake::accessibility::gesture::Action::Down
                        },
                    );
                }
                if cfg!(feature = "accessibility") && !self.accessibility_capturing() {
                    let key = match direction {
                        Direction::Up => NamedKey::ArrowUp,
                        Direction::Down => NamedKey::ArrowDown,
                        Direction::Left => NamedKey::ArrowLeft,
                        Direction::Right => NamedKey::ArrowRight,
                    };
                    if let Some(signal) = self.accessibility_key(&Key::Named(key)) {
                        return signal;
                    }
                }
                if self.view == View::Settings
                    && self.panel.reset.is_none()
                    && !self.settings_design.page.ready()
                {
                    return Signal::None;
                }
                if self.controller.capture.is_some()
                    || self.controller.pending.is_some()
                    || self.inputs.edit.is_some()
                    || self.panel.dragging.is_some()
                {
                    return Signal::None;
                }
                self.controller.guard_confirm = false;
                if self.view == View::History
                    && matches!(direction, Direction::Up | Direction::Down)
                {
                    if cfg!(feature = "accessibility") {
                        let key = if direction == Direction::Up {
                            NamedKey::ArrowUp
                        } else {
                            NamedKey::ArrowDown
                        };
                        return self
                            .accessibility_key(&Key::Named(key))
                            .unwrap_or(Signal::None);
                    }
                    self.controller_history_move(if direction == Direction::Up { -1 } else { 1 });
                    return Signal::None;
                }
                let key = match direction {
                    Direction::Up => NamedKey::ArrowUp,
                    Direction::Down => NamedKey::ArrowDown,
                    Direction::Left => NamedKey::ArrowLeft,
                    Direction::Right => NamedKey::ArrowRight,
                };
                if self.view == View::Play {
                    if matches!(direction, Direction::Up | Direction::Down) {
                        return self.choice_key(&Key::Named(key)).unwrap_or(Signal::None);
                    }
                } else {
                    let previous_focus = self.panel.focus;
                    let signal = self.key_pressed(&Key::Named(key));
                    if matches!(self.view, View::Settings | View::Fonts)
                        && self.panel.focus != previous_focus
                    {
                        self.audio.play_menu_hover();
                    }
                    return signal;
                }
            }
            Event::Scroll(_, y) if self.updates.open() => self.updates.scroll(-y * 52.),
            Event::Scroll(x, y) => {
                if self.controller_editing() {
                    return Signal::None;
                }
                match self.view {
                    View::Timeline => self.timeline.controller_pan(x, y),
                    View::History => {
                        return self.perform(Action::Scroll((-y * 52.).round() as i32));
                    }
                    View::Settings if self.settings_tab == 3 => {
                        return self.perform(Action::ScrollVoice(-y * 38.));
                    }
                    View::Settings | View::Fonts if self.font_dropdown.is_some() => {
                        self.controller.scroll_remainder -= y * 3.;
                        let steps = self.controller.scroll_remainder.trunc() as i32;
                        self.controller.scroll_remainder -= steps as f32;
                        if steps != 0 {
                            return self.perform(Action::FontDropdownScroll(steps));
                        }
                    }
                    View::Play | View::Settings | View::Fonts => {}
                    _ => {
                        self.controller.scroll_remainder += y;
                        let steps = self.controller.scroll_remainder.trunc();
                        self.controller.scroll_remainder -= steps;
                        if steps != 0. {
                            return self.wheel(steps);
                        }
                    }
                }
            }
        }
        Signal::None
    }
    fn capture_controller_button(&mut self, button: Button) {
        let Some(action) = self.controller.capture else {
            return;
        };
        if self
            .settings
            .gamepad
            .owner(button)
            .is_some_and(|other| other != action)
        {
            self.controller.pending = Some((action, button));
        } else {
            self.settings.gamepad.assign(action, button);
            self.controller.capture = None;
            self.save_settings();
            self.notify("手柄按键已保存");
        }
    }
    pub(super) fn controller_control(&mut self, control: Control) {
        if self.view != View::Settings || self.settings_tab != 4 {
            return;
        }
        match control {
            Control::Surface(pad) if !self.controller_editing() => {
                self.set_controller_surface(pad);
                self.controller.manual = true;
                self.panel.focus = None;
                self.controller.guard_confirm = false;
            }
            Control::Follow if !self.controller_editing() => {
                self.controller.manual = !self.controller.manual;
            }
            Control::Capture(action) if self.controller.pending.is_none() => {
                self.controller.guard_confirm = false;
                self.controller.manual = true;
                self.controller.capture = Some(action);
                self.controller.pending = None;
                self.controller.selected = Some(action);
                self.inputs
                    .held
                    .retain(|source| !matches!(source, HeldInput::Gamepad(_)));
                self.set_skip_held(!self.inputs.held.is_empty());
            }
            Control::Cancel => {
                self.controller.capture = None;
                self.controller.pending = None;
                self.controller.guard_confirm = false;
            }
            Control::Swap => {
                if let Some((action, button)) = self.controller.pending.take() {
                    self.settings.gamepad.assign(action, button);
                    self.controller.capture = None;
                    self.save_settings();
                    self.notify("已交换手柄按键");
                }
            }
            Control::Pick(button) if self.controller.pending.is_none() => {
                if self.controller.capture.is_some() {
                    self.capture_controller_button(button);
                } else {
                    self.controller.selected = self.settings.gamepad.owner(button);
                }
            }
            Control::Icons if !self.controller_editing() => {
                self.settings_design.page.begin();
                self.panel.focus = None;
                self.settings.gamepad.icon_family = match self.settings.gamepad.icon_family {
                    None => Some(Family::Xbox),
                    Some(Family::Xbox) => Some(Family::PlayStation),
                    Some(Family::PlayStation) => Some(Family::Nintendo),
                    Some(Family::Nintendo) => Some(Family::Generic),
                    Some(Family::Generic) => None,
                };
                self.save_settings();
            }
            _ => {}
        }
    }
    fn set_controller_surface(&mut self, gamepad: bool) {
        if self.controller.system_pad != gamepad {
            if self.view == View::Settings && self.settings_tab == 4 {
                self.settings_design.page.begin();
            }
            self.controller.system_pad = gamepad;
            self.panel.focus = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pc_controller_atlas_has_complete_models_and_opaque_selected_keys() {
        let image =
            image::load_from_memory(include_bytes!("../../assets/ui/gamepad/controllers.png"))
                .unwrap()
                .to_rgba8();
        assert_eq!(image.dimensions(), (2048, 2048));
        for diagram in [&art::XBOX, &art::PLAYSTATION] {
            let actual: BTreeSet<_> = diagram.keys.iter().map(|key| key.button).collect();
            assert_eq!(actual, Button::ALL.into_iter().collect());
            for sprite in
                std::iter::once(diagram.base).chain(diagram.keys.iter().map(|key| key.sprite))
            {
                let [x, y, w, h] = sprite.uv;
                assert!(w > 0. && h > 0. && x >= 0. && y >= 0. && x + w <= 1. && y + h <= 1.);
            }
            let south = diagram
                .keys
                .iter()
                .find(|key| key.button == Button::South)
                .unwrap();
            let [x, y, w, h] = south.sprite.uv;
            let pixel =
                image.get_pixel(((x + w / 2.) * 2048.) as u32, ((y + h / 2.) * 2048.) as u32);
            assert_eq!(
                pixel.0,
                [40, 115, 79, 255],
                "Selected keys must use the solid green highlight"
            );
        }
    }

    #[test]
    fn pc_controller_native_diagrams_pick_the_right_key_and_sliders_persist() {
        use crate::render::GAMEPAD_TEXTURE;
        use crate::ui::settings_input::SliderTarget;
        use winit::event::MouseButton;
        let (mut ui, directory) = super::super::tests::temporary_ui("pc-controller-native");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(4));
        ui.controller_control(Control::Surface(true));
        ui.frame();
        ui.menu.tick(1000, false);
        ui.settings_design.tick(1000, false);
        for family in [Family::Xbox, Family::PlayStation] {
            ui.settings.gamepad.icon_family = Some(family);
            ui.frame();
            let diagram = if family == Family::PlayStation {
                &art::PLAYSTATION
            } else {
                &art::XBOX
            };
            for button in [
                Button::LeftTrigger,
                Button::LeftShoulder,
                Button::RightTrigger,
                Button::RightShoulder,
            ] {
                ui.frame();
                let rect = ui
                    .buttons
                    .iter()
                    .find_map(|hit| {
                        matches!(hit.action,Action::Controller(Control::Pick(b)) if b==button)
                            .then_some(hit.rect)
                    })
                    .unwrap();
                ui.pointer_moved((rect[0] + rect[2] / 2., rect[1] + rect[3] / 2.));
                ui.mouse_released(MouseButton::Left, &[]);
                assert_eq!(ui.controller.selected, ui.settings.gamepad.owner(button));
                let frame = ui.frame();
                let key = diagram
                    .keys
                    .iter()
                    .find(|key| key.button == button)
                    .unwrap();
                assert!(frame.quads.iter().any(|q| q.texture == GAMEPAD_TEXTURE
                    && q.uv == key.sprite.uv
                    && q.tint[3] > 0.99));
            }
            ui.gamepad(Event::Active(Device {
                id: 77,
                name: "Native UI test".into(),
                family,
            }));
            ui.gamepad(Event::Button {
                id: 77,
                button: Button::LeftStick,
                pressed: true,
            });
            let frame = ui.frame();
            let key = diagram
                .keys
                .iter()
                .find(|key| key.button == Button::LeftStick)
                .unwrap();
            assert!(
                frame
                    .quads
                    .iter()
                    .any(|q| q.texture == GAMEPAD_TEXTURE && q.uv == key.sprite.uv)
            );
            assert_eq!(
                frame
                    .text
                    .iter()
                    .find(|t| t.id == "settings_return_key")
                    .unwrap()
                    .value,
                Button::East.label(family)
            );
            ui.gamepad(Event::Button {
                id: 77,
                button: Button::LeftStick,
                pressed: false,
            });
            assert!(
                !ui.frame()
                    .quads
                    .iter()
                    .any(|q| q.texture == GAMEPAD_TEXTURE && q.uv == key.sprite.uv)
            );
        }
        ui.controller_control(Control::Capture(Pad::Auto));
        ui.frame();
        let west = ui
            .buttons
            .iter()
            .find_map(|hit| {
                matches!(hit.action, Action::Controller(Control::Pick(Button::West)))
                    .then_some(hit.rect)
            })
            .unwrap();
        ui.pointer_moved((west[0] + west[2] / 2., west[1] + west[3] / 2.));
        ui.mouse_released(MouseButton::Left, &[]);
        assert_eq!(ui.controller.pending, Some((Pad::Auto, Button::West)));
        ui.frame();
        assert!(!ui.buttons.iter().any(|hit| matches!(
            hit.action,
            Action::Controller(Control::Pick(_) | Control::Capture(_))
        )));
        ui.controller_control(Control::Cancel);
        if cfg!(target_os = "android") {
            ui.frame();
            assert!(!ui.panel.sliders.iter().any(|hit| matches!(
                hit.target,
                SliderTarget::GamepadDeadzone | SliderTarget::GamepadScroll
            )));
            std::fs::remove_dir_all(directory).unwrap();
            return;
        }
        let keyboard = ui.settings.bindings.clone();
        for (target, expected) in [
            (SliderTarget::GamepadDeadzone, 0.6),
            (SliderTarget::GamepadScroll, 30.),
        ] {
            ui.frame();
            let rect = ui
                .panel
                .sliders
                .iter()
                .find(|hit| hit.target == target)
                .unwrap()
                .rect;
            ui.mouse_activity();
            ui.pointer_moved((rect[0] + rect[2] / 2., rect[1] + rect[3] / 2.));
            ui.slider_pressed();
            ui.keyboard_activity();
            assert!(ui.controller.system_pad);
            ui.pointer_moved((2000., rect[1] + rect[3] / 2.));
            assert!((ui.slider_value(target) - expected).abs() < 0.0001);
            assert!(ui.finish_slider());
        }
        let saved = crate::settings::Settings::load(&ui.settings_path).unwrap();
        assert!((saved.gamepad.deadzone - 0.6).abs() < 0.0001);
        assert_eq!(saved.gamepad.scroll_speed, 30.);
        assert_eq!(saved.bindings, keyboard);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn pc_controller_actions_are_independent_and_editing_stays_on_the_controller_surface() {
        let (mut ui, directory) = super::super::tests::temporary_ui("pc-controller");
        ui.settings.no_window_animation = true;
        let device = Device {
            id: 42,
            name: "PC test controller".into(),
            family: Family::PlayStation,
        };
        ui.perform(Action::Jump("hill.sigh".into()));
        ui.settings
            .bindings
            .assign(crate::bindings::Shortcut::Pause, 0, "Q", true);
        ui.gamepad(Event::Active(device.clone()));
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::East,
            pressed: true,
        });
        assert_eq!(ui.view, View::Pause);
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(4));
        ui.controller.system_pad = false;
        ui.gamepad(Event::Active(device.clone()));
        assert!(ui.controller.system_pad);
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::South,
            pressed: true,
        });
        assert!(
            ui.controller.capture.is_none(),
            "The surface-switch press must not start capture"
        );
        ui.mouse_activity();
        assert!(ui.controller.system_pad && !ui.controller.presentation.gamepad);
        ui.controller_control(Control::Capture(Pad::Auto));
        ui.keyboard_activity();
        assert!(ui.controller.system_pad);
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::West,
            pressed: true,
        });
        assert!(ui.controller.pending.is_some());
        if cfg!(feature = "accessibility") {
            // Conflict confirmation defaults to Cancel. Explicitly select Swap
            // with the same navigation a player uses before confirming it.
            ui.frame();
            ui.gamepad(Event::Navigate(Direction::Down));
        }
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::South,
            pressed: true,
        });
        assert_eq!(ui.settings.gamepad.owner(Button::West), Some(Pad::Auto));
        assert_eq!(ui.settings.gamepad.owner(Button::North), Some(Pad::Hide));
        let keyboard = ui.settings.bindings.clone();
        ui.controller_control(Control::Capture(Pad::Replay));
        ui.perform(Action::RequestReset(
            super::super::settings_input::ResetScope::Page(4),
        ));
        assert!(ui.controller.capture.is_none());
        ui.gamepad(Event::Navigate(Direction::Right));
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::South,
            pressed: true,
        });
        assert!(ui.panel.reset.is_none());
        assert_eq!(ui.settings.gamepad, pad::Config::default());
        assert_eq!(ui.settings.bindings, keyboard);
        ui.perform(Action::Jump("hill.sigh".into()));
        ui.gamepad(Event::Active(device.clone()));
        ui.automatic = true;
        ui.gamepad(Event::Button {
            id: 42,
            button: Button::RightTrigger,
            pressed: true,
        });
        assert!(ui.inputs.held.contains(&HeldInput::Gamepad(42)));
        ui.gamepad(Event::Disconnected(device));
        assert!(ui.inputs.held.is_empty());
        assert!(!ui.automatic);
        assert!(!ui.controller.presentation.gamepad);
        assert_eq!(ui.view, View::Pause);
        let _ = std::fs::remove_dir_all(directory);
    }
}
