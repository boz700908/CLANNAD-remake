//! SDL handles devices only; winit continues to own windows, focus and keyboard input.
use super::*;
use sdl3::{
    event::Event as SdlEvent,
    gamepad::{Axis, Button as SdlButton, Gamepad, GamepadType},
};
use std::time::Instant;

struct Opened {
    pad: Gamepad,
    info: Device,
    direction: Option<Direction>,
    triggers: [bool; 2],
}
pub struct Desktop {
    pads: BTreeMap<u32, Opened>,
    pump: sdl3::EventPump,
    subsystem: sdl3::GamepadSubsystem,
    _sdl: sdl3::Sdl,
    mapper: Mapper,
    config: Config,
    focused: bool,
    started: Instant,
    pending: Vec<Event>,
}
impl Desktop {
    pub fn vibrate(&mut self, milliseconds: u32) {
        if !self.focused {
            return;
        }
        for opened in self.pads.values_mut() {
            let _ = opened.pad.set_rumble(u16::MAX, u16::MAX, milliseconds);
        }
    }
    pub fn new() -> Result<Self, String> {
        // SDL cannot infer focus from a winit window. The application's focus gate
        // below owns this policy, including the release-to-rearm rule.
        sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let subsystem = sdl.gamepad().map_err(|e| e.to_string())?;
        let pump = sdl.event_pump().map_err(|e| e.to_string())?;
        let mut result = Self {
            pads: BTreeMap::new(),
            pump,
            subsystem,
            _sdl: sdl,
            mapper: Mapper::default(),
            config: Config::default(),
            focused: true,
            started: Instant::now(),
            pending: Vec::new(),
        };
        for id in result.subsystem.gamepads().map_err(|e| e.to_string())? {
            result.open(id.raw());
        }
        Ok(result)
    }
    fn open(&mut self, id: u32) {
        if self.pads.contains_key(&id) {
            return;
        }
        let Ok(pad) = self.subsystem.open(id.into()) else {
            return;
        };
        let family = match pad.r#type() {
            GamepadType::PS3 | GamepadType::PS4 | GamepadType::PS5 => Family::PlayStation,
            GamepadType::NintendoSwitchPro
            | GamepadType::NintendoSwitchJoyconLeft
            | GamepadType::NintendoSwitchJoyconRight
            | GamepadType::NintendoSwitchJoyconPair => Family::Nintendo,
            GamepadType::Xbox360 | GamepadType::XboxOne => Family::Xbox,
            _ => Family::Generic,
        };
        let info = Device {
            id,
            name: pad.name().unwrap_or_else(|| "手柄".into()),
            family,
        };
        self.pending.push(Event::Connected(info.clone()));
        self.mapper.previous.insert(
            id,
            Previous {
                quarantined: true,
                ..Default::default()
            },
        );
        self.pads.insert(
            id,
            Opened {
                pad,
                info,
                direction: None,
                triggers: [false; 2],
            },
        );
    }
    pub fn poll(&mut self, config: &Config, focused: bool) -> Vec<Event> {
        if self.config != *config {
            self.config = config.clone();
            self.mapper.quarantine();
            self.pending.push(Event::Reset);
        }
        if self.focused != focused {
            if !focused {
                for opened in self.pads.values_mut() {
                    let _ = opened.pad.set_rumble(0, 0, 0);
                }
            }
            self.focused = focused;
            self.mapper.focus(focused);
            self.pending.push(Event::Reset);
        }
        let events: Vec<_> = self.pump.poll_iter().collect();
        for event in events {
            match event {
                SdlEvent::GamepadAdded { which, .. } => self.open(which.raw()),
                SdlEvent::GamepadRemoved { which, .. } => {
                    if let Some(opened) = self.pads.remove(&which.raw()) {
                        self.pending.push(Event::Disconnected(opened.info));
                        self.mapper.remove(which.raw());
                    }
                }
                _ => {}
            }
        }
        let mut samples = Vec::new();
        for opened in self.pads.values_mut() {
            let pad = &opened.pad;
            if !pad.connected() {
                continue;
            }
            let mut buttons = BTreeSet::new();
            for (button, native) in [
                (Button::South, SdlButton::South),
                (Button::East, SdlButton::East),
                (Button::West, SdlButton::West),
                (Button::North, SdlButton::North),
                (Button::LeftShoulder, SdlButton::LeftShoulder),
                (Button::RightShoulder, SdlButton::RightShoulder),
                (Button::Menu, SdlButton::Start),
                (Button::View, SdlButton::Back),
                (Button::LeftStick, SdlButton::LeftStick),
                (Button::RightStick, SdlButton::RightStick),
            ] {
                if pad.button(native) {
                    buttons.insert(button);
                }
            }
            for (i, (button, axis)) in [
                (Button::LeftTrigger, Axis::TriggerLeft),
                (Button::RightTrigger, Axis::TriggerRight),
            ]
            .into_iter()
            .enumerate()
            {
                let value = pad.axis(axis) as f32 / 32767.;
                opened.triggers[i] = value > if opened.triggers[i] { 0.2 } else { 0.35 };
                if opened.triggers[i] {
                    buttons.insert(button);
                }
            }
            let (x, y) = (
                pad.axis(Axis::LeftX) as f32 / 32767.,
                pad.axis(Axis::LeftY) as f32 / 32767.,
            );
            let deadzone = config.deadzone * if opened.direction.is_some() { 0.65 } else { 1. };
            let direction = if pad.button(SdlButton::DPadUp) {
                Some(Direction::Up)
            } else if pad.button(SdlButton::DPadDown) {
                Some(Direction::Down)
            } else if pad.button(SdlButton::DPadLeft) {
                Some(Direction::Left)
            } else if pad.button(SdlButton::DPadRight) {
                Some(Direction::Right)
            } else if x.hypot(y) <= deadzone {
                None
            } else if x.abs() > y.abs() {
                Some(if x < 0. {
                    Direction::Left
                } else {
                    Direction::Right
                })
            } else {
                Some(if y < 0. {
                    Direction::Up
                } else {
                    Direction::Down
                })
            };
            opened.direction = direction;
            let scroll_axis = |value: i16| {
                let n = value as f32 / 32767.;
                ((n.abs() - config.deadzone).max(0.) / (1. - config.deadzone))
                    * n.signum()
                    * config.scroll_speed
            };
            let sample = Sample {
                buttons,
                direction,
                scroll: (
                    scroll_axis(pad.axis(Axis::RightX)),
                    -scroll_axis(pad.axis(Axis::RightY)),
                ),
            };
            samples.push((opened.info.clone(), sample));
        }
        let mut output = std::mem::take(&mut self.pending);
        if config.enabled {
            output.extend(
                self.mapper
                    .frame(samples, self.started.elapsed().as_millis() as u64),
            );
        } else {
            self.mapper.quarantine();
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3::joystick::{JoystickType, VirtualJoystickDescription};
    #[test]
    fn virtual_controller_hotplug_edges_focus_and_unplug() {
        let mut desktop = Desktop::new().unwrap();
        let joysticks = desktop._sdl.joystick().unwrap();
        let connection = joysticks
            .attach_virtual_joystick(
                VirtualJoystickDescription::new()
                    .name("CLANNAD PC controller test")
                    .joystick_type(JoystickType::Gamepad)
                    .with_buttons([SdlButton::South, SdlButton::East, SdlButton::DPadDown])
                    .with_axes([Axis::LeftX, Axis::LeftY, Axis::TriggerRight]),
            )
            .unwrap();
        let id = connection.id().raw();
        let joystick = joysticks.open(connection.id()).unwrap();
        let cfg = Config::default();
        let events = desktop.poll(&cfg, true);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Connected(d) if d.id == id))
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Active(d) if d.id == id))
        );
        joystick
            .set_virtual_button(SdlButton::South.to_ll().0 as u32, true)
            .unwrap();
        let events = desktop.poll(&cfg, true);
        assert!(events.iter().any(|event| matches!(event, Event::Button { id: i, button: Button::South, pressed: true } if *i == id)));
        assert!(
            !desktop
                .poll(&cfg, true)
                .iter()
                .any(|event| matches!(event, Event::Button { pressed: true, .. }))
        );
        desktop.poll(&cfg, false);
        assert!(
            !desktop
                .poll(&cfg, true)
                .iter()
                .any(|event| matches!(event, Event::Button { pressed: true, .. }))
        );
        joystick
            .set_virtual_button(SdlButton::South.to_ll().0 as u32, false)
            .unwrap();
        desktop.poll(&cfg, true);
        joystick
            .set_virtual_axis(Axis::LeftY.to_ll().0 as u32, 1500)
            .unwrap();
        assert!(
            !desktop
                .poll(&cfg, true)
                .iter()
                .any(|event| matches!(event, Event::Navigate(_)))
        );
        joystick
            .set_virtual_axis(Axis::LeftY.to_ll().0 as u32, 25000)
            .unwrap();
        assert!(
            desktop
                .poll(&cfg, true)
                .iter()
                .any(|event| matches!(event, Event::Navigate(Direction::Down)))
        );
        drop(joystick);
        drop(connection);
        assert!(
            desktop
                .poll(&cfg, true)
                .iter()
                .any(|event| matches!(event, Event::Disconnected(d) if d.id == id))
        );
    }
}
