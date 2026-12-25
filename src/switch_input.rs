//! The Switch build's per-frame glue: controller -> UI (clannad_remake::gamepad), the remap
//! overlay, HD Rumble on choices, applet events (HOME, sleep, docking) and save commits.
use crate::{App, render::Frame};
use clannad_remake::gamepad::{
    Action as PadAction, Config, Event, Mapper, Overlay, OverlayResult, Preset,
};
use clannad_remake::switch::{self, Pad};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use winit::event_loop::ActiveEventLoop;

/// Docked framebuffer when `docked_1080p` is on (from the next launch).
pub const DOCKED_HD: (u32, u32) = (1920, 1080);
/// Commit the save data at least this often, for writers that do not commit themselves.
const COMMIT_EVERY: Duration = Duration::from_secs(20);

pub struct SwitchState {
    pad: Option<Pad>,
    mapper: Option<Mapper>,
    overlay: Option<Overlay>,
    config_path: PathBuf,
    epoch: Instant,
    choices_seen: bool,
    last_commit: Instant,
    /// Framebuffer size when it differs from winit's 1280x720 (docked 1080p).
    pub render_size: Option<(u32, u32)>,
    paused: bool,
}

impl SwitchState {
    pub fn new() -> Self {
        Self {
            pad: None,
            mapper: None,
            overlay: None,
            config_path: switch::save_root().join("controller.json"),
            epoch: Instant::now(),
            choices_seen: false,
            last_commit: Instant::now(),
            render_size: None,
            paused: false,
        }
    }

    pub(crate) fn touch_blocked(&self) -> bool {
        self.overlay.is_some() || self.paused
    }

    /// Touch arrives in 1280x720 screen space; scale it to the framebuffer.
    pub fn touch_scale(&self) -> f64 {
        self.render_size.map_or(1., |(w, _)| w as f64 / 1280.)
    }

    fn config(&self) -> Config {
        self.mapper
            .as_ref()
            .map_or_else(|| Config::load(&self.config_path).0, |m| m.cfg.clone())
    }

    /// Before the renderer exists: picks the docked 1080p framebuffer when asked for.
    pub fn prepare_window(&mut self) {
        if self.config().docked_1080p
            && switch::docked()
            && switch::set_window_size(DOCKED_HD.0, DOCKED_HD.1)
        {
            self.render_size = Some(DOCKED_HD);
        }
    }

    fn save_config(&self, cfg: &Config) {
        if let Err(error) = cfg.save(&self.config_path) {
            eprintln!("controller.json: {error}");
        }
        if let Err(error) = switch::commit_saves() {
            eprintln!("{error}");
        }
    }
}

impl App {
    fn pulse_accessibility_feedback(&mut self, pad: &mut Pad, cfg: &Config) {
        if let Some(milliseconds) = self.ui.take_accessibility_vibration() {
            if milliseconds == 0 || self.switch.paused || !cfg.rumble {
                pad.stop_pulse();
            } else {
                pad.pulse(
                    0.35,
                    Duration::from_millis(u64::from(milliseconds.min(150))),
                );
            }
        }
    }

    pub(crate) fn poll_pad(&mut self, events: &ActiveEventLoop) {
        self.system_events(events);
        let mut pad = self.switch.pad.take().unwrap_or_default();
        let mut mapper = match self.switch.mapper.take() {
            Some(mapper) => mapper,
            None => {
                let (cfg, notice) = Config::load(&self.switch.config_path);
                if let Some(notice) = notice.or(switch::startup_notice().map(str::to_owned)) {
                    self.ui.show_notice(notice);
                }
                Mapper::new(cfg)
            }
        };
        pad.set_single_joycon(mapper.cfg.preset == Preset::SingleJoycon);
        let raw = pad.read();
        let now_ms = self.switch.epoch.elapsed().as_millis() as u64;
        let pad_events = if self.switch.paused {
            Vec::new()
        } else {
            mapper.update(&raw, now_ms)
        };

        if self.audio_setup.is_some() {
            self.pulse_accessibility_feedback(&mut pad, &mapper.cfg);
            if pad_events.iter().any(|event| {
                matches!(
                    event,
                    Event::Down(PadAction::Confirm | PadAction::Back | PadAction::Menu)
                )
            }) {
                events.exit();
            }
            self.switch.pad = Some(pad);
            self.switch.mapper = Some(mapper);
            return;
        }

        if mapper.pressed != 0 || !pad_events.is_empty() {
            self.ui.accessibility_note_input();
        }
        if pad_events.contains(&Event::Emergency) {
            self.switch.save_config(&mapper.cfg);
            self.ui
                .show_notice("按键已恢复默认（+ 与 - 同时按住 3 秒）");
        }
        if let Some(mut overlay) = self.switch.overlay.take() {
            let mut cfg = mapper.cfg.clone();
            match overlay.handle(&mut cfg, mapper.pressed, now_ms) {
                OverlayResult::Stay => {
                    mapper.cfg = cfg;
                    self.switch.overlay = Some(overlay);
                    self.ui.accessibility_native_screen(true);
                }
                OverlayResult::Close => {
                    mapper.cfg = cfg;
                    self.switch.save_config(&mapper.cfg);
                    mapper.reset(raw.buttons);
                    self.ui.accessibility_native_screen(false);
                    self.ui.show_notice("按键设置已保存");
                }
            }
        } else {
            for event in pad_events {
                match event {
                    Event::Emergency => {}
                    Event::Down(PadAction::Remap) => {
                        // Leave fast-forward and open the overlay; it reads raw presses.
                        self.ui.gamepad(Event::Up(PadAction::FastForward));
                        mapper.reset(raw.buttons);
                        self.cancel_desktop_touch(events);
                        self.switch.overlay = Some(Overlay::new());
                        pad.stop_pulse();
                        self.ui.accessibility_native_screen(true);
                        break;
                    }
                    event => {
                        let signal = self.ui.gamepad(event);
                        self.signal(signal, events);
                    }
                }
            }
        }

        self.pulse_accessibility_feedback(&mut pad, &mapper.cfg);
        // A light pulse when a choice appears.
        let choices = self.ui.has_choices();
        if choices && !self.switch.choices_seen && mapper.cfg.rumble && !self.switch.paused {
            pad.pulse(0.35, Duration::from_millis(90));
        }
        self.switch.choices_seen = choices;
        if self.switch.last_commit.elapsed() >= COMMIT_EVERY {
            self.switch.last_commit = Instant::now();
            if let Err(error) = switch::commit_saves() {
                self.ui.notify(error.to_string());
            }
        }
        self.switch.pad = Some(pad);
        self.switch.mapper = Some(mapper);
    }

    fn system_events(&mut self, events: &ActiveEventLoop) {
        let sys = switch::take_events();
        if sys.focus_lost {
            self.cancel_desktop_touch(events);
            // HOME menu or sleep: stop the audio feed, drop held buttons, keep the saves.
            self.switch.paused = true;
            self.ui.accessibility_suspend(true);
            if let Some(pad) = &mut self.switch.pad {
                pad.stop_pulse();
            }
            self.ui.audio.pause_output(true);
            self.ui.audio.set_focused(false);
            self.ui.clear_held_inputs();
            if let Some(mapper) = &mut self.switch.mapper {
                mapper.reset(0);
            }
            if let Err(error) = switch::commit_saves() {
                self.ui.notify(error.to_string());
            }
        }
        if sys.focus_gained || sys.resumed {
            self.switch.paused = false;
            self.ui.accessibility_suspend(false);
            self.ui.audio.pause_output(false);
            self.ui.audio.set_focused(true);
            if let (Some(mapper), Some(pad)) = (&mut self.switch.mapper, &mut self.switch.pad) {
                let held = pad.read().buttons;
                mapper.reset(held);
            }
            self.next_frame = Instant::now();
        }
        if sys.mode_changed {
            let docked = switch::docked();
            let wants_hd = self.switch.config().docked_1080p && docked;
            if wants_hd != self.switch.render_size.is_some() {
                self.ui.show_notice("分辨率将在下次启动时切换");
            }
        }
        if sys.exit_requested {
            self.cancel_desktop_touch(events);
            if let Some(pad) = &mut self.switch.pad {
                pad.stop_pulse();
            }
            if self.ui.view != crate::ui::View::Title {
                self.ui.autosave();
            }
            if let Err(error) = switch::commit_saves() {
                self.ui.notify(error.to_string());
            }
            events.exit();
        }
    }

    /// The remap overlay, above everything else.
    pub(crate) fn draw_switch_overlay(&mut self, frame: &mut Frame) {
        let (Some(overlay), Some(mapper)) = (&self.switch.overlay, &self.switch.mapper) else {
            return;
        };
        use crate::render::{H, W};
        frame.begin_overlay();
        let text_start = frame.text.len();
        frame.rect([0., 0., W, H], [0.03, 0.05, 0.08, 0.82]);
        let (x, width) = (W * 0.5 - 380., 760.);
        frame.text(
            "switch_remap_title",
            "按键设置",
            [x, 28., width, 40.],
            28.,
            [240, 244, 248, 255],
        );
        let lines = overlay.lines(&mapper.cfg);
        let row_h = 30.;
        let top = 82.;
        for (i, (label, value, selected)) in lines.iter().enumerate() {
            let y = top + i as f32 * row_h;
            if *selected {
                frame.rect(
                    [x - 12., y - 2., width + 24., row_h],
                    [0.55, 0.75, 0.9, 0.28],
                );
            }
            let color = if *selected {
                [255, 255, 255, 255]
            } else {
                [200, 210, 220, 255]
            };
            frame.text(
                format!("switch_remap_l{i}"),
                label.clone(),
                [x, y, 360., row_h],
                19.,
                color,
            );
            frame.text(
                format!("switch_remap_v{i}"),
                value.clone(),
                [x + 380., y, width - 380., row_h],
                19.,
                color,
            );
        }
        frame.text(
            "switch_remap_hint",
            overlay.message.clone(),
            [x, H - 52., width, 36.],
            18.,
            [230, 236, 242, 255],
        );
        let selected = lines
            .iter()
            .enumerate()
            .find(|(_, (_, _, selected))| *selected)
            .map(|(index, (label, value, _))| (index, format!("{label}，{value}")));
        if let Some((index, selected)) = selected {
            let heading = frame.text[text_start..]
                .iter()
                .find(|text| text.id == "switch_remap_title")
                .map(|text| text.value.clone())
                .unwrap_or_default();
            let hint = frame.text[text_start..]
                .iter()
                .find(|text| text.id == "switch_remap_hint")
                .map(|text| text.value.clone())
                .unwrap_or_default();
            self.ui.accessibility_native_frame(
                format!("switch/remap/{index}"),
                heading,
                selected,
                hint,
            );
        }
    }
}
