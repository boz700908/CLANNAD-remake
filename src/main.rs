#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
mod audio;
mod desktop_touch;
mod bindings;
mod fonts;
#[cfg_attr(target_os = "horizon", path = "switch_movies.rs")]
mod movie_stream;
mod render;
mod settings;
mod updates;
mod ui;
mod title_lettering;
mod window_size;
#[cfg(target_os = "horizon")]
mod switch_input;
use anyhow::{Context, Result};
use clannad_remake::story::{OPENING_SHOTS, Scene};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use ui::{Action, Signal, Ui, View};

/// The Switch: small allocations off newlib's single malloc lock (see `switch_alloc`).
#[cfg(target_os = "horizon")]
#[global_allocator]
static ALLOCATOR: clannad_remake::switch_alloc::NxAlloc =
    clannad_remake::switch_alloc::NxAlloc::new();
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    window::{CursorIcon, Fullscreen, ResizeDirection, Window, WindowId},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum WindowGrip {
    #[default]
    Content,
    Move,
    Resize(ResizeDirection),
}

impl WindowGrip {
    fn at(window: &Window, position: PhysicalPosition<f64>) -> Self {
        // The Switch has one full-screen surface; touches never move or resize it.
        if cfg!(target_os = "horizon") || window.fullscreen().is_some() {
            return Self::Content;
        }
        let scale = window.scale_factor();
        let pos = position.to_logical::<f64>(scale);
        let size = window.inner_size().to_logical::<f64>(scale);
        const EDGE: f64 = 5.;
        const DRAG_BAND_HEIGHT: f64 = 32.;
        use ResizeDirection::*;
        let edge = match (
            pos.x < EDGE,
            pos.x >= size.width - EDGE,
            pos.y < EDGE,
            pos.y >= size.height - EDGE,
        ) {
            (true, _, true, _) => Some(NorthWest),
            (_, true, true, _) => Some(NorthEast),
            (true, _, _, true) => Some(SouthWest),
            (_, true, _, true) => Some(SouthEast),
            (true, _, _, _) => Some(West),
            (_, true, _, _) => Some(East),
            (_, _, true, _) => Some(North),
            (_, _, _, true) => Some(South),
            _ => None,
        };
        if let Some(direction) = edge
            && !window.is_maximized()
        {
            Self::Resize(direction)
        } else if pos.y < DRAG_BAND_HEIGHT {
            Self::Move
        } else {
            Self::Content
        }
    }

    fn cursor(self) -> CursorIcon {
        match self {
            Self::Content => CursorIcon::Default,
            Self::Move => CursorIcon::Grab,
            Self::Resize(direction) => direction.into(),
        }
    }
}

struct App {
    renderer: Option<render::Renderer>,
    ui: Ui,
    touch_contacts: desktop_touch::Contacts,
    pointer_touch: Option<u64>,
    next_frame: Instant,
    smoke: bool,
    stage: usize,
    stage_started: Instant,
    smoke_position: String,
    error: Option<String>,
    occluded: bool,
    focused: bool,
    font_ime: Option<[i32; 4]>,
    window_grip: WindowGrip,
    resize_direction: Option<ResizeDirection>,
    native_aspect: bool,
    consumed_window_press: bool,
    audio_setup: Option<ui::audio_setup::State>,
    background_import: audio::setup::BackgroundImport,
    offer_legacy_import: bool,
    awaiting_startup_title: bool,
    audio_config: std::path::PathBuf,
    force_original: bool,
    launch_actions: Vec<Action>,
    setup_smoke: Option<std::path::PathBuf>,
    setup_smoke_stage: u8,
    smoke_started: Instant,
    /// The Switch: real-time audio starts once the first frame is on screen, not before it.
    #[cfg(target_os = "horizon")]
    pending_audio: bool,
    #[cfg(target_os = "horizon")]
    switch: switch_input::SwitchState,
}
impl App {
    fn detach_desktop_touch(&mut self) -> Signal {
        self.touch_contacts.clear();
        if self.pointer_touch.take().is_some() {
            if let Some(setup) = &mut self.audio_setup {
                setup.cancel_pointer_input();
            } else {
                self.ui.cancel_pointer_input();
            }
        }
        if !cfg!(feature = "accessibility") {
            return Signal::None;
        }
        use clannad_remake::accessibility::gesture::Phase as P;
        if let Some(setup) = &mut self.audio_setup {
            let _ = setup.accessibility_touch(0, P::Cancel, 0., 0.);
            Signal::None
        } else {
            self.ui.accessibility_touch(0, P::Cancel, 0., 0.)
        }
    }

    fn detach_blocked_touch_owner(&mut self, blocked: bool) -> Option<Signal> {
        blocked.then(|| self.detach_desktop_touch())
    }

    fn cancel_desktop_touch(&mut self, events: &ActiveEventLoop) {
        let signal = self.detach_desktop_touch();
        self.signal(signal, events);
    }

    fn desktop_touch_event(&mut self, event: &WindowEvent, events: &ActiveEventLoop) -> bool {
        let WindowEvent::Touch(touch) = event else {
            return false;
        };
        #[cfg(target_os = "horizon")]
        let native_blocked = self.switch.touch_blocked();
        #[cfg(not(target_os = "horizon"))]
        let native_blocked = false;
        if let Some(signal) = self.detach_blocked_touch_owner(native_blocked) {
            self.signal(signal, events);
            return true;
        }
        if !self.focused || self.occluded || self.awaiting_startup_title {
            self.cancel_desktop_touch(events);
            return true;
        }
        let blocked = self.audio_setup.as_ref().map_or_else(
            || self.ui.accessibility_input_blocked(),
            ui::audio_setup::State::native_window_open,
        );
        if blocked {
            self.cancel_desktop_touch(events);
            return true;
        }
        let Some(renderer) = self.renderer.as_ref() else {
            self.cancel_desktop_touch(events);
            return true;
        };
        #[cfg(target_os = "horizon")]
        let location = {
            let scale = self.switch.touch_scale();
            PhysicalPosition::new(touch.location.x * scale, touch.location.y * scale)
        };
        #[cfg(not(target_os = "horizon"))]
        let location = touch.location;
        let (x, y) = renderer.logical_pointer(location.x as f32, location.y as f32);
        let Some(id) = self.touch_contacts.track(touch) else {
            return true;
        };
        use winit::event::TouchPhase as T;
        if !cfg!(feature = "accessibility") {
            if matches!(touch.phase, T::Cancelled) {
                self.cancel_desktop_touch(events);
                return true;
            }
            if matches!(touch.phase, T::Started) && self.pointer_touch.is_none() {
                self.pointer_touch = Some(id);
                if let Some(setup) = &mut self.audio_setup {
                    setup.pointer((x, y));
                    setup.mouse_down();
                } else {
                    self.ui.mouse_activity();
                    self.ui.pointer_moved((x, y));
                    self.ui.mouse_pressed(MouseButton::Left);
                }
            } else if self.pointer_touch == Some(id) {
                if let Some(setup) = &mut self.audio_setup {
                    setup.pointer((x, y));
                    if matches!(touch.phase, T::Ended) && setup.mouse_up() {
                        events.exit();
                    }
                } else {
                    self.ui.pointer_moved((x, y));
                    if matches!(touch.phase, T::Ended) {
                        let artwork = self
                            .renderer
                            .as_ref()
                            .map_or(&[][..], render::Renderer::presented_artwork);
                        let signal = self.ui.mouse_released(MouseButton::Left, artwork);
                        self.signal(signal, events);
                    }
                }
                if matches!(touch.phase, T::Ended) {
                    self.pointer_touch = None;
                }
            }
        } else {
            if self.ui.accessibility_input_blocked() && self.audio_setup.is_none() {
                self.cancel_desktop_touch(events);
                return true;
            }
            use clannad_remake::accessibility::gesture::Phase as P;
            let phase = match touch.phase {
                T::Started => P::Start,
                T::Moved => P::Move,
                T::Ended => P::End,
                T::Cancelled => P::Cancel,
            };
            if let Some(setup) = &mut self.audio_setup {
                if setup.accessibility_touch(id, phase, x, y) {
                    events.exit();
                }
                if let Some(kind) = setup.take_accessibility_feedback() {
                    self.ui.accessibility_setup_feedback(kind, false);
                }
            } else {
                let signal = self.ui.accessibility_touch(id, phase, x, y);
                self.signal(signal, events);
            }
        }
        self.next_frame = Instant::now();
        if let Some(renderer) = &self.renderer {
            renderer.window.request_redraw();
        }
        true
    }

    fn poll_desktop_setup_touch(&mut self, events: &ActiveEventLoop) {
        if !cfg!(feature = "accessibility")
            || self.awaiting_startup_title
            || !self.focused
            || self.occluded
        {
            return;
        }
        if let Some(setup) = &mut self.audio_setup {
            if setup.accessibility_touch_tick() {
                events.exit();
            }
            if let Some(kind) = setup.take_accessibility_feedback() {
                self.ui.accessibility_setup_feedback(kind, false);
            }
        }
    }

    fn setup_event(&mut self, event: &WindowEvent, events: &ActiveEventLoop) -> bool {
        let Some(setup) = &mut self.audio_setup else {
            return false;
        };
        match event {
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::MouseWheel { .. }
                if self.awaiting_startup_title => {}
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(renderer) = &self.renderer {
                    setup.pointer(renderer.logical_pointer(position.x as f32, position.y as f32));
                    self.window_grip = WindowGrip::at(&renderer.window, *position);
                    renderer
                        .window
                        .set_cursor(if self.window_grip != WindowGrip::Content {
                            self.window_grip.cursor()
                        } else if setup.input_hover() {
                            CursorIcon::Text
                        } else if setup.button_hover() {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Default
                        });
                }
            }
            WindowEvent::CursorLeft { .. } => {
                setup.pointer((-1., -1.));
                self.window_grip = WindowGrip::Content;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self.window_grip != WindowGrip::Content {
                    return false;
                }
                setup.mouse_down();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self.consumed_window_press {
                    return false;
                }
                if setup.mouse_up() {
                    events.exit();
                }
            }
            WindowEvent::MouseInput { .. } => {}
            WindowEvent::ModifiersChanged(modifiers) => setup.modifiers(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && setup.key(&event.logical_key) {
                    events.exit();
                }
            }
            WindowEvent::Ime(_) => {}
            WindowEvent::MouseWheel { delta, .. } => setup.wheel(match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(p) => (p.y / 30.) as f32,
            }),
            WindowEvent::Focused(focused) => {
                setup.focused(*focused);
                return false;
            }
            _ => return false,
        }
        if let Some(kind) = setup.take_accessibility_feedback() {
            self.ui.accessibility_setup_feedback(kind, false);
        }
        true
    }
    fn signal(&mut self, signal: Signal, events: &ActiveEventLoop) {
        match signal {
            Signal::Quit => {
                #[cfg(target_os = "horizon")]
                clannad_remake::switch::exit_mark("已确认退出游戏");
                events.exit();
            }
            Signal::Fullscreen => {
                self.ui.settings.fullscreen = !self.ui.settings.fullscreen;
                self.ui.save_settings();
                self.apply_window_settings();
            }
            Signal::ApplyWindowSettings => self.apply_window_settings(),
            Signal::None => {}
        }
    }
    fn apply_window_settings(&mut self) {
        if let Some(renderer) = &self.renderer {
            let fullscreen = self.ui.settings.fullscreen;
            self.window_grip = WindowGrip::Content;
            self.resize_direction = None;
            renderer.window.set_cursor(CursorIcon::Default);
            renderer
                .window
                .set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        }
    }
    fn smoke_step(&mut self, events: &ActiveEventLoop) {
        if !self.smoke || self.stage_started.elapsed() < Duration::from_millis(650) {
            return;
        }
        match self.stage {
            0 => {
                self.ui.perform(Action::Jump("prologue.1000160".into()));
                assert_eq!(self.ui.engine.node().scene, Scene::Snow);
            }
            1 => {
                self.ui.perform(Action::Jump("hill.00040".into()));
            }
            2 => {
                self.ui.perform(Action::Jump("hill.00160".into()));
            }
            3 => {
                self.ui.perform(Action::Jump("hill.sigh".into()));
                assert!(self.ui.audio.speaking());
            }
            4 => {
                self.ui.perform(Action::Start(true));
            }
            5 => {
                self.ui.perform(Action::Jump("hill.nod".into()));
            }
            6 => {
                // Advance once per real frame. Tight-loop clicks cannot finish
                // a transition when the reading preference forbids skipping it.
                if self.ui.engine.node().id != "hill.question" {
                    self.ui.perform(Action::Advance);
                    return;
                }
                assert_eq!(self.ui.engine.node().id, "hill.question");
                assert!(self.ui.audio.speaking());
                self.smoke_position = self.ui.engine.node().id.clone();
                self.ui.save(1);
            }
            7 => {
                self.ui.perform(Action::Jump("hill.surprised".into()));
                assert_eq!(self.ui.engine.node().scene, Scene::NagisaD);
            }
            8 => {
                self.ui.perform(Action::Advance);
                self.ui.perform(Action::Advance);
                self.ui.load(1);
                assert_eq!(self.ui.engine.node().id, self.smoke_position);
            }
            9 => {
                self.ui.perform(Action::Jump("hill.breeze".into()));
                assert_eq!(self.ui.engine.node().scene, Scene::NagisaE);
                assert!(!self.ui.audio.speaking());
            }
            10 => {
                self.ui.perform(Action::Jump("hill.uphill".into()));
                assert_eq!(self.ui.engine.node().scene, Scene::Uphill);
                assert_eq!(self.ui.director.state.resource, "BG011");
            }
            11 => {
                self.ui.load(1);
                assert_eq!(self.ui.engine.node().id, self.smoke_position);
                self.ui.perform(Action::Open(View::History));
            }
            12 => {
                self.ui.perform(Action::Back);
                self.ui.perform(Action::Open(View::Settings));
            }
            13 => {
                self.ui.perform(Action::Back);
                self.ui.perform(Action::Rollback);
            }
            14 => {
                self.ui.perform(Action::Open(View::Scenes));
            }
            15 => {
                println!(
                    "SMOKE_OK shots=10 adapter={:?} audio={} node={}",
                    self.renderer.as_ref().unwrap().adapter_name,
                    self.ui.audio.available(),
                    self.ui.engine.node().id
                );
                events.exit();
            }
            _ => {}
        }
        if self.stage <= 10 {
            eprintln!(
                "SMOKE_SHOT stage={} scene={:?}",
                self.stage,
                self.ui.engine.node().scene
            );
        }
        self.stage += 1;
        self.stage_started = Instant::now();
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }
        // The framebuffer must be handed back before the size is set and the EGL surface is
        // created: libnx cannot have both owning the window. Keeping both was tried behind a flag
        // (`late-splash-close`, since removed) and it crashed on hardware.
        #[cfg(target_os = "horizon")]
        {
            clannad_remake::switch::splash_close();
            clannad_remake::startup_mark("过渡已交回窗口");
        }
        let attributes = Window::default_attributes()
            .with_title("CLANNAD")
            .with_decorations(false)
            .with_inner_size({
                let (width, height) = settings::WINDOW_SIZES[self.ui.settings.window_size];
                LogicalSize::new(width, height)
            })
            .with_fullscreen(
                self.ui
                    .settings
                    .fullscreen
                    .then_some(Fullscreen::Borderless(None)),
            )
            .with_min_inner_size(window_size::MIN_SIZE)
            .with_visible(false);
        // The Switch: a 1920x1080 framebuffer when docked, if chosen (before the EGL surface).
        #[cfg(target_os = "horizon")]
        self.switch.prepare_window();
        let result = (|| -> Result<render::Renderer> {
            #[cfg(target_os = "linux")]
            let attributes = {
                // X11 reads the window icon; Wayland shells resolve the matching
                // desktop entry by app ID instead.
                const APP_ID: &str = "org.springhill.clannad-remake";
                let image =
                    image::load_from_memory(include_bytes!("../assets/branding/app-icon.png"))
                        .context("decode Linux application icon")?
                        .thumbnail(256, 256)
                        .into_rgba8();
                let (width, height) = image.dimensions();
                let icon = winit::window::Icon::from_rgba(image.into_raw(), width, height)?;
                let attributes = attributes.with_window_icon(Some(icon));
                if winit::platform::x11::ActiveEventLoopExtX11::is_x11(events) {
                    winit::platform::x11::WindowAttributesExtX11::with_name(
                        attributes,
                        APP_ID,
                        "clannad-remake",
                    )
                } else {
                    winit::platform::wayland::WindowAttributesExtWayland::with_name(
                        attributes,
                        APP_ID,
                        "clannad-remake",
                    )
                }
            };
            let window = Arc::new(events.create_window(attributes)?);
            #[cfg(target_os = "linux")]
            if winit::platform::x11::ActiveEventLoopExtX11::is_x11(events) {
                match window_size::set_x11_aspect(&window) {
                    Ok(()) => self.native_aspect = true,
                    Err(error) => eprintln!("X11 window aspect hint: {error}"),
                }
            }
            pollster::block_on(render::Renderer::new(window, events))
        })();
        clannad_remake::startup_mark("渲染器就绪");
        // FastLoad also slows the GPU: back to normal clocks before anything is drawn (the
        // story may still parse behind the title, a little slower from here).
        #[cfg(target_os = "horizon")]
        clannad_remake::switch::cpu_boost(false);
        match result {
            #[cfg_attr(not(target_os = "horizon"), allow(unused_mut))]
            Ok(mut renderer) => {
                #[cfg(target_os = "horizon")]
                if let Some((width, height)) = self.switch.render_size {
                    renderer.resize(width, height);
                }
                if let Some(setup) = &mut self.audio_setup {
                    setup.set_window(Arc::clone(&renderer.window));
                }
                self.ui.set_available_fonts(renderer.font_families());
                // The Switch: reading title.ogg and opening the audio renderer delayed the
                // picture by ~0.45 s; start them after the first frame is presented instead.
                #[cfg(target_os = "horizon")]
                {
                    self.pending_audio = true;
                }
                #[cfg(not(target_os = "horizon"))]
                if self.audio_setup.is_none() {
                    // Decode/upload the scene library before starting real-time audio.
                    self.ui.start_audio();
                    clannad_remake::startup_mark("音频就绪");
                }
                eprintln!("Renderer: {}", renderer.adapter_name);
                // The title intro counts from the first frame, not from the start of the
                // renderer build (see Ui::restart_clock).
                self.ui.restart_clock();
                renderer.window.set_visible(true);
                renderer.window.request_redraw();
                self.renderer = Some(renderer);
            }
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                events.exit();
            }
        }
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(&event, WindowEvent::Focused(false) | WindowEvent::Occluded(true)
            | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
            self.cancel_desktop_touch(events);
        }
        if self.desktop_touch_event(&event, events) { return; }
        if self.setup_event(&event, events) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                drop(self.audio_setup.take());
                self.background_import = Default::default();
                if !self.smoke && self.ui.view != View::Title {
                    self.ui.autosave();
                }
                events.exit();
            }
            WindowEvent::Resized(size) => {
                #[cfg(target_os = "horizon")]
                let size = self
                    .switch
                    .render_size
                    .map_or(size, |(w, h)| winit::dpi::PhysicalSize::new(w, h));
                if let Some(r) = &mut self.renderer {
                    let size = if self.native_aspect {
                        size
                    } else {
                        window_size::constrain(&r.window, size, self.resize_direction)
                    };
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::Occluded(value) => {
                self.occluded = value;
                self.ui
                    .accessibility_context(self.focused && !value, self.audio_setup.is_none());
                self.next_frame = Instant::now();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.ui
                    .accessibility_context(focused && !self.occluded, self.audio_setup.is_none());
                self.ui.audio.set_focused(focused);
                if !focused {
                    self.ui.blur_text_search();
                    self.ui.clear_held_inputs();
                    self.ui.finish_slider();
                    self.ui.set_settings_shift(false);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[cfg(target_os = "horizon")]
                let position = {
                    let scale = self.switch.touch_scale();
                    PhysicalPosition::new(position.x * scale, position.y * scale)
                };
                if let Some(r) = &self.renderer {
                    let pointer = r.logical_pointer(position.x as f32, position.y as f32);
                    let mut grip = WindowGrip::at(&r.window, position);
                    if grip == WindowGrip::Move
                        && (self.ui.gallery_hit(pointer) || self.ui.timeline_header_hit(pointer))
                    {
                        grip = WindowGrip::Content;
                    }
                    if grip != self.window_grip {
                        r.window.set_cursor(grip.cursor());
                        self.window_grip = grip;
                    }
                    self.ui.pointer_moved(pointer);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(r) = &self.renderer
                    && self.window_grip != WindowGrip::Content
                {
                    r.window.set_cursor(CursorIcon::Default);
                }
                self.window_grip = WindowGrip::Content;
                self.ui.pointer_moved((-1., -1.));
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                if button == MouseButton::Left
                    && let Some(r) = &self.renderer
                {
                    self.resize_direction = None;
                    self.consumed_window_press = match self.window_grip {
                        _ if self.ui.is_fast_forwarding() => false,
                        WindowGrip::Move => r.window.drag_window().is_ok(),
                        WindowGrip::Resize(direction) => {
                            let started = r.window.drag_resize_window(direction).is_ok();
                            if started {
                                self.resize_direction = Some(direction);
                            }
                            started
                        }
                        WindowGrip::Content => false,
                    };
                    if self.consumed_window_press {
                        return;
                    }
                }
                self.ui.mouse_pressed(button);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.ui.set_settings_shift(modifiers.state().shift_key());
                self.ui.set_settings_ctrl(modifiers.state().control_key())
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button,
                ..
            } => {
                if button == MouseButton::Left && std::mem::take(&mut self.consumed_window_press) {
                    self.resize_direction = None;
                    return;
                }
                let artwork = self
                    .renderer
                    .as_ref()
                    .map_or(&[][..], render::Renderer::presented_artwork);
                let signal = self.ui.mouse_released(button, artwork);
                self.signal(signal, events);
            }
            WindowEvent::DroppedFile(path) => self.ui.art_drop(path),
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) if self.ui.view == View::Timeline => {
                        (p.y / 60.) as f32
                    }
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                let signal = self.ui.wheel(y);
                self.signal(signal, events);
            }
            WindowEvent::Ime(Ime::Commit(text)) => self.ui.type_search_query(&text),
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.ui.search_preedit(text),
            WindowEvent::Ime(Ime::Disabled) => self.ui.search_preedit(String::new()),
            WindowEvent::KeyboardInput { event, .. } => {
                let held = ui::HeldInput::Key(event.physical_key);
                if event.state == ElementState::Released {
                    if event.logical_key == Key::Named(NamedKey::Space) {
                        self.ui.release_gallery_space();
                    }
                    self.ui.release_input(held);
                    return;
                }
                if event.repeat
                    && !self.ui.text_search_active()
                    && !self.ui.accessibility_navigation_repeat(&event.logical_key)
                    && !(matches!(self.ui.view, View::Settings | View::Fonts)
                        && matches!(
                            event.logical_key,
                            Key::Named(
                                NamedKey::ArrowLeft
                                    | NamedKey::ArrowRight
                                    | NamedKey::ArrowUp
                                    | NamedKey::ArrowDown
                                    | NamedKey::Home
                                    | NamedKey::End
                            )
                        ))
                {
                    return;
                }
                if !event.repeat
                    && let Some(name) = bindings::keyboard(&event.logical_key)
                    && self.ui.hold_skip_input(&name, held)
                {
                    return;
                }
                let signal = self.ui.key_pressed(&event.logical_key);
                self.signal(signal, events);
            }
            WindowEvent::RedrawRequested => {
                match self.ui.poll_story() {
                    Ok(_) => {}
                    Err(error) => {
                        self.error = Some(format!("{error:#}"));
                        events.exit();
                        return;
                    }
                }
                if self.audio_setup.is_none()
                    && let Some(error) = audio::take_source_failure()
                {
                    self.cancel_desktop_touch(events);
                    self.background_import = Default::default();
                    self.ui.clear_held_inputs();
                    self.ui.audio = audio::Audio::inactive();
                    self.audio_setup = Some(ui::audio_setup::State::recover(
                        self.audio_config.clone(),
                        self.force_original,
                        error,
                    ));
                    if let (Some(setup), Some(renderer)) = (&mut self.audio_setup, &self.renderer) {
                        setup.set_window(Arc::clone(&renderer.window));
                    }
                }
                let verified = self.audio_setup.as_mut().and_then(ui::audio_setup::State::poll);
                if let Some(mut verified) = verified {
                    self.cancel_desktop_touch(events);
                    let setup = self.audio_setup.as_mut().expect("verified setup owner");
                    if self.setup_smoke.is_some() {
                        assert_eq!(self.setup_smoke_stage, 2);
                        assert_eq!(
                            audio::setup::remembered(&self.audio_config)
                                .unwrap()
                                .map(|s| s.original_directory),
                            verified.root
                        );
                        println!(
                            "SMOKE_AUDIO_SETUP_OK invalid_path=rejected auto_enter=verified remembered=verified"
                        );
                        self.setup_smoke = None;
                    }
                    if let Some(db) = verified.text.take()
                        && let Err(e) = self.ui.bind_original(db)
                    {
                        *setup = ui::audio_setup::State::recover(
                            self.audio_config.clone(),
                            self.force_original,
                            format!("{e:#}"),
                        );
                        if let Some(renderer) = &self.renderer {
                            setup.set_window(Arc::clone(&renderer.window));
                        }
                        return;
                    }
                    let warning = setup.warning.take();
                    let offer_legacy_import = std::mem::take(&mut self.offer_legacy_import);
                    let original_root = verified
                        .root
                        .as_deref()
                        .or_else(|| setup.selected_directory());
                    let has_original_root = original_root.is_some();
                    if let Some(root) = original_root {
                        self.ui.legacy_import_source(root);
                    }
                    self.ui.artwork_directory(
                        verified
                            .root
                            .as_deref()
                            .or_else(|| setup.selected_directory()),
                    );
                    self.ui.resume_artwork();
                    self.background_import = audio::setup::install(verified);
                    let (speech, speech_origin) = setup.take_speech();
                    self.ui.accessibility_finish_setup(
                        speech,
                        speech_origin,
                        self.focused && !self.occluded,
                    );
                    self.audio_setup = None;
                    self.awaiting_startup_title = false;
                    for action in std::mem::take(&mut self.launch_actions) {
                        self.ui.perform(action);
                    }
                    self.ui.start_audio();
                    if offer_legacy_import && has_original_root && self.ui.view == View::Title {
                        self.ui.offer_legacy_import();
                    }
                    if let Some(warning) = warning {
                        self.ui.notify(warning);
                    }
                    self.stage_started = Instant::now();
                }
                let showing_setup = self.audio_setup.is_some() && !self.awaiting_startup_title;
                self.ui.accessibility_context(
                    self.focused && !self.occluded,
                    self.audio_setup.is_none(),
                );
                #[allow(unused_mut)]
                let mut frame = if let Some(setup) = &mut self.audio_setup
                    && showing_setup
                {
                    let title = (self.ui.view == View::Title).then(|| self.ui.frame());
                    setup.frame(self.ui.settings.hd_art, title)
                } else {
                    self.ui.update();
                    self.ui.frame()
                };
                #[cfg(target_os = "horizon")]
                self.draw_switch_overlay(&mut frame);
                if let Some(renderer) = &mut self.renderer {
                    let text_rect = if self.awaiting_startup_title {
                        None
                    } else {
                        self.audio_setup.as_ref().map_or_else(
                            || self.ui.text_search_rect(),
                            ui::audio_setup::State::text_rect,
                        )
                    };
                    let ime_rect = text_rect.map(|[x, y, w, h]| {
                        let (scale, ox, oy) = renderer.geometry();
                        [ox + x * scale, oy + y * scale, w * scale, h * scale]
                            .map(|v| v.round() as i32)
                    });
                    if self.font_ime != ime_rect {
                        if self.font_ime.is_some() != ime_rect.is_some() {
                            renderer.window.set_ime_allowed(ime_rect.is_some());
                        }
                        if let Some([x, y, w, h]) = ime_rect {
                            renderer.window.set_ime_cursor_area(
                                winit::dpi::PhysicalPosition::new(x, y),
                                winit::dpi::PhysicalSize::new(w as u32, h as u32),
                            );
                        }
                        self.font_ime = ime_rect;
                    }
                    renderer
                        .window
                        .set_cursor_visible(self.audio_setup.is_some() || self.ui.cursor_visible());
                    match renderer.draw(frame) {
                        Ok(true) => {}
                        Ok(false) => return,
                        Err(error) => {
                            self.error = Some(format!("{error:#}"));
                            events.exit();
                            return;
                        }
                    }
                    if self.audio_setup.is_none()
                        && (self.ui.view != View::Title || self.ui.title_menu_ready())
                        && let Some(message) =
                            self.background_import.after_present(&self.audio_config)
                    {
                        self.ui.notify(message);
                    }
                    if self.awaiting_startup_title && self.ui.title_menu_ready() {
                        self.awaiting_startup_title = false;
                        if self.setup_smoke.is_some() {
                            println!("SMOKE_TITLE_MENU_PRESENTED");
                        }
                    }
                }
                #[cfg(target_os = "horizon")]
                if std::mem::take(&mut self.pending_audio) {
                    // Decoding the title music is CPU work on this thread (0.40 s measured at
                    // normal clocks). No frame is drawn while it runs, so FastLoad's GPU cost
                    // does not apply here.
                    clannad_remake::switch::cpu_boost(true);
                    self.ui.start_audio();
                    clannad_remake::switch::cpu_boost(false);
                    clannad_remake::startup_mark("音频就绪");
                    // Start-up's own storage reads are all done now, so the story may have the
                    // card. Releasing at the first frame was measured to cost 1.6 s here:
                    // Audio::new() reads effect-SIZEN.wav from an asset bank (asset_data::
                    // read_slot), and that read queued behind the story's 117 MB. The music
                    // record write in heard_music() queues the same way when saves live on the
                    // card (.nro), so the gate waits for audio rather than for the first frame.
                    clannad_remake::switch::release_background_io();
                }
                if showing_setup
                    && let (Some(root), Some(setup)) = (&self.setup_smoke, &mut self.audio_setup)
                {
                    if self.setup_smoke_stage == 0
                        && self.stage_started.elapsed() > Duration::from_millis(650)
                    {
                        println!("SMOKE_AUDIO_SETUP_CARD_PRESENTED");
                        setup.set_input(
                            self.audio_config
                                .with_extension("missing-installation")
                                .to_string_lossy()
                                .into_owned(),
                        );
                        setup.check_path();
                        self.setup_smoke_stage = 1;
                    } else if self.setup_smoke_stage == 1 && !setup.checking() {
                        assert!(setup.failed());
                        setup.set_input(root.to_string_lossy().into_owned());
                        setup.check_path();
                        self.setup_smoke_stage = 2;
                    }
                }
                if self.audio_setup.is_none() {
                    self.smoke_step(events);
                }
                self.next_frame = Instant::now() + self.frame_interval();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.poll_desktop_setup_touch(events);
        if self.smoke && self.smoke_started.elapsed() > Duration::from_secs(60) {
            self.error = Some("游戏烟雾测试超时，已退出，避免测试进程持续运行。".into());
            events.exit();
            return;
        }
        #[cfg(target_os = "horizon")]
        if self.renderer.is_some() {
            self.poll_pad(events);
        }
        if self.occluded {
            events.set_control_flow(ControlFlow::Wait);
            return;
        }
        if Instant::now() >= self.next_frame {
            if let Some(renderer) = &self.renderer {
                renderer.window.request_redraw();
            }
            self.next_frame = Instant::now() + self.frame_interval();
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }
}
impl App {
    fn frame_interval(&self) -> Duration {
        Duration::from_millis(if self.ui.settings.reduce_cpu { 33 } else { 16 })
    }
}
fn main() -> Result<()> {
    if let Some(code) = clannad_remake::legacy_cli::run(std::env::args_os().skip(1))? {
        std::process::exit(code);
    }
    if std::env::args().any(|arg| arg == "--audio-policy") {
        println!(
            "{{\"schema\":1,\"policy\":\"CLANNAD_AUDIO_POLICY_EXTERNAL_ORIGINAL_V1\",\"original_audio_embedded\":false,\"content_policy\":\"CLANNAD_EXTERNAL_CONTENT_V1\",\"local_audio_directory\":\"assets/audio\"}}"
        );
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--version" || arg == "-V") {
        println!(
            "CLANNAD {} — {}",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_AUTHORS")
        );
        return Ok(());
    }
    // The Switch: open the asset banks (RomFS or SD card) before anything reads them.
    #[cfg(target_os = "horizon")]
    {
        clannad_remake::startup_mark("main");
        let boosted = clannad_remake::switch::cpu_boost(true);
        clannad_remake::startup_mark(if boosted {
            "CPU 加速开启"
        } else {
            "CPU 加速不可用"
        });
        clannad_remake::switch::init()?;
        // A black frame while the card is read. No picture is drawn (the white wordmark was
        // removed on request), but the framebuffer open/present/close hand-over is kept: winit/EGL
        // need the window released first, and the title intro was verified against this path.
        if clannad_remake::switch::splash_blank() {
            clannad_remake::startup_mark("启动过渡已就绪（黑帧）");
        }
        // The fonts (~85 MB) load on core 2 while the story and direction parse.
        fonts::prefetch();
    }
    let arguments: Vec<_> = std::env::args_os().collect();
    #[cfg(target_os = "horizon")]
    let original_directory = {
        let root = std::path::Path::new(clannad_remake::switch::SD_ROOT).join("original");
        if let Err(error) = audio::setup::verify_switch(&root) {
            clannad_remake::switch::cpu_boost(false);
            clannad_remake::switch::show_fatal_message(
                "请准备原版游戏资源",
                &format!(
                    "请在电脑上用 prepare-original.py 准备自己的《CLANNAD》资源，再将 original 文件夹复制到 SD 卡的 switch/clannad-remake/。\n\n{error:#}"
                ),
            );
            clannad_remake::switch::close_saves();
            return Err(error);
        }
        Some(root)
    };
    #[cfg(not(target_os = "horizon"))]
    let original_directory =
        if let Some(position) = arguments.iter().position(|a| a == "--original-audio") {
            let path = arguments
                .get(position + 1)
                .context("--original-audio 后需要原版游戏目录")?;
            anyhow::ensure!(
                !path.to_string_lossy().starts_with("--"),
                "--original-audio 后需要原版游戏目录"
            );
            Some(std::path::PathBuf::from(path))
        } else {
            None
        };
    let check_original = arguments.iter().any(|a| a == "--check-original-audio");
    let force_original = check_original || arguments.iter().any(|a| a == "--force-original-audio");
    if check_original || arguments.iter().any(|a| a == "--check-audio-playback") {
        audio::configure_sources(original_directory.clone(), force_original)?;
    }
    if check_original {
        return audio::check_original_audio();
    }
    if arguments.iter().any(|a| a == "--check-audio-playback") {
        return audio::check_audio_playback();
    }
    if arguments.iter().any(|a| a == "--check-audio-setup") {
        return audio::setup::check_headless(original_directory, force_original);
    }
    let smoke = std::env::args().any(|a| a == "--smoke-test");
    anyhow::ensure!(
        !(std::env::args().any(|a| a == "--x11") && std::env::args().any(|a| a == "--wayland")),
        "请只选择一种 Linux 窗口后端：--x11 或 --wayland"
    );
    let save_dir = if smoke {
        std::env::temp_dir().join(format!("clannad-runtime-smoke-{}", std::process::id()))
    } else {
        clannad_remake::persistence::save_directory()?
    };
    let mut ui = Ui::new(save_dir.clone())?;
    ui.accessibility_context(false, false);
    clannad_remake::startup_mark(if ui.story_loading() {
        "界面就绪，剧本在后台解析"
    } else {
        "剧本与演出就绪"
    });
    clannad_remake::startup_flush();
    clannad_remake::startup_mark("启动日志已交后台写");
    let audio_config = save_dir.join("audio-sources.json");
    let show_audio_setup = arguments.iter().any(|a| a == "--setup-original-audio");
    let setup_smoke = if smoke && show_audio_setup {
        original_directory.clone()
    } else {
        None
    };
    let remembered_art_root = audio::setup::remembered(&audio_config)
        .ok()
        .flatten()
        .map(|s| s.original_directory);
    if let Some(root) = original_directory
        .as_deref()
        .or(remembered_art_root.as_deref())
    {
        ui.legacy_import_source(root);
        #[cfg(target_os = "horizon")]
        if ui.has_sd_import()
            && std::fs::OpenOptions::new().write(true).create_new(true)
                .open(save_dir.join(".legacy-import-offered")).is_ok()
        {
            ui.offer_legacy_import();
        }
    }
    ui.artwork_directory(
        original_directory
            .as_deref()
            .or(remembered_art_root.as_deref()),
    );
    #[cfg(target_os = "horizon")]
    let audio_setup = {
        ui.resume_artwork();
        None
    };
    #[cfg(not(target_os = "horizon"))]
    let audio_setup = Some(ui::audio_setup::State::new(
        audio_config.clone(),
        original_directory,
        force_original,
        show_audio_setup,
    ));
    let mut launch_actions = Vec::new();
    if std::env::args().any(|a| a == "--preview") {
        launch_actions.push(Action::Start(true));
    }
    if std::env::args().any(|a| a == "--timeline") {
        launch_actions.push(Action::Open(View::Timeline));
    }
    if std::env::args().any(|a| a == "--gallery") {
        launch_actions.push(Action::Open(View::Scenes));
    }
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--verbose-audio") {
        ui.enable_verbose_audio_diagnostics();
    }
    if let Some(position) = args.iter().position(|a| a == "--calendar") {
        let day = args
            .get(position + 1)
            .context("--calendar 后需要四位日期，例如 0428")?;
        launch_actions.push(Action::Calendar(day.clone()));
    }
    if let Some(position) = args.iter().position(|a| a == "--shot") {
        let key = args.get(position + 1).context("--shot 后需要场景名称")?;
        let node = OPENING_SHOTS
            .iter()
            .find(|(name, _, _)| name == key)
            .map(|(_, _, node)| node.to_string())
            .or_else(|| {
                ui.engine
                    .story
                    .nodes
                    .iter()
                    .find(|n| n.id == *key)
                    .map(|n| n.id.clone())
            })
            .context("未知场景，可用开场场景名称或剧情节点编号")?;
        launch_actions.push(Action::Jump(node));
    }
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "linux")]
    if std::env::args().any(|a| a == "--x11") {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }
    #[cfg(target_os = "linux")]
    if std::env::args().any(|a| a == "--wayland") {
        use winit::platform::wayland::EventLoopBuilderExtWayland;
        builder.with_wayland();
    }
    let event_loop = builder.build().context("无法创建桌面窗口事件循环")?;
    // Winit's platform init is one of the few start-up steps with no mark of its own. If a gap
    // still shows up before the picture is handed back, this says whether it sits here.
    clannad_remake::startup_mark("事件循环已创建");
    let mut app = App {
        renderer: None,
        ui,
        touch_contacts: Default::default(),
        pointer_touch: None,
        next_frame: Instant::now(),
        smoke,
        stage: 0,
        stage_started: Instant::now(),
        smoke_position: String::new(),
        error: None,
        occluded: false,
        focused: true,
        font_ime: None,
        window_grip: WindowGrip::Content,
        resize_direction: None,
        native_aspect: false,
        consumed_window_press: false,
        audio_setup,
        background_import: Default::default(),
        offer_legacy_import: !smoke && remembered_art_root.is_none(),
        awaiting_startup_title: !cfg!(target_os = "horizon"),
        audio_config,
        force_original: force_original || show_audio_setup,
        launch_actions,
        setup_smoke,
        setup_smoke_stage: 0,
        smoke_started: Instant::now(),
        #[cfg(target_os = "horizon")]
        pending_audio: false,
        #[cfg(target_os = "horizon")]
        switch: switch_input::SwitchState::new(),
    };
    let result = event_loop.run_app(&mut app);
    // The Switch: commit and close the console save data.
    #[cfg(target_os = "horizon")]
    {
        clannad_remake::switch::exit_mark("事件循环已退出，正在提交存档");
        clannad_remake::switch::close_saves();
        clannad_remake::switch::exit_mark("存档已提交，结束进程");
        // Tearing down wgpu/mesa and the audio renderer can hang on the console, which made
        // 退出游戏 freeze. Saves are committed; end the process here. exit() still runs
        // libnx's service cleanup, and the kernel releases the GPU and audio with the process.
        let code = i32::from(result.is_err() || app.error.is_some());
        if let Err(error) = &result {
            clannad_remake::switch::exit_mark(&format!("事件循环错误：{error}"));
        }
        if let Some(error) = &app.error {
            clannad_remake::switch::exit_mark(&format!("错误：{error}"));
        }
        std::process::exit(code);
    }
    if smoke {
        let _ = std::fs::remove_dir_all(save_dir);
    }
    let error = app.error.take();
    #[cfg(target_os = "horizon")]
    eprintln!("[exit] dropping renderer and audio");
    drop(app);
    #[cfg(target_os = "horizon")]
    eprintln!("[exit] app dropped");
    result?;
    if let Some(error) = error {
        anyhow::bail!(error)
    }
    Ok(())
}

#[cfg(test)]
mod desktop_touch_owner_tests {
    use super::*;
    use winit::event::{DeviceId, Touch, TouchPhase};

    fn fixture(handoff: u8) -> (App, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "clannad-touch-owner-{}-{handoff}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let ui = Ui::new(path.clone()).unwrap();
        let audio_config = path.join("audio-sources.json");
        let app = App {
            focused: true, renderer: None, ui,
            touch_contacts: Default::default(), pointer_touch: None,
            next_frame: Instant::now(),
            smoke: false, stage: 0, stage_started: Instant::now(), smoke_position: String::new(),
            error: None, occluded: false, font_ime: None, window_grip: WindowGrip::Content,
            resize_direction: None, native_aspect: false, consumed_window_press: false,
            audio_setup: None, background_import: Default::default(), offer_legacy_import: false,
            awaiting_startup_title: false, audio_config, force_original: false,
            launch_actions: Vec::new(), setup_smoke: None, setup_smoke_stage: 0,
            smoke_started: Instant::now(),
            #[cfg(target_os = "horizon")]
            pending_audio: false,
            #[cfg(target_os = "horizon")]
            switch: switch_input::SwitchState::new(),
        };
        (app, path)
    }

    #[test]
    fn desktop_touch_native_owner_block_cancels_contacts_without_releasing_into_the_game() {
        let (mut app, path) = fixture(3);
        let mut touch = Touch { device_id: DeviceId::dummy(), phase: TouchPhase::Started,
            location: (400., 240.).into(), force: None, id: 31 };
        app.ui.settings.no_window_animation = true;
        app.ui.perform(Action::Open(View::Settings));
        app.ui.frame();
        let close = app.ui.buttons.iter().find(|button| button.enabled
            && matches!(button.action, Action::Back | Action::ReturnFromSettings))
            .expect("visible settings close control").rect;
        app.ui.pointer_moved((close[0] + close[2] * 0.5, close[1] + close[3] * 0.5));
        let contact = app.touch_contacts.track(&touch).unwrap();
        app.pointer_touch = Some(contact);
        app.ui.mouse_pressed(MouseButton::Left);
        let before = (app.ui.view, app.ui.director.snapshot());
        assert!(app.detach_blocked_touch_owner(false).is_none());
        assert_eq!(app.pointer_touch, Some(contact));
        assert!(matches!(app.detach_blocked_touch_owner(true), Some(Signal::None)));
        assert!(app.pointer_touch.is_none());
        touch.phase = TouchPhase::Moved;
        assert!(app.touch_contacts.track(&touch).is_none());
        touch.phase = TouchPhase::Ended;
        assert!(app.touch_contacts.track(&touch).is_none());
        assert_eq!((app.ui.view, app.ui.director.snapshot()), before);
        drop(app);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn desktop_touch_owner_handoff_discards_old_phases_and_accepts_a_new_contact() {
        use clannad_remake::accessibility::gesture::Phase as P;
        // Cover verified setup -> game, failed game -> setup, and replacing
        // setup after binding fails. No window or audio device is opened.
        for handoff in 0..3 {
            let (mut app, path) = fixture(handoff);
            let old_is_setup = handoff != 1;
            if old_is_setup {
                app.audio_setup = Some(ui::audio_setup::State::new(
                    app.audio_config.clone(), None, false, true));
            }
            let mut touch = Touch { device_id: DeviceId::dummy(), phase: TouchPhase::Started,
                location: (400., 240.).into(), force: None, id: 17 };
            let old = app.touch_contacts.track(&touch).unwrap();
            if cfg!(feature = "accessibility") {
                if let Some(setup) = &mut app.audio_setup {
                    setup.accessibility_touch(old, P::Start, 400., 240.);
                } else {
                    app.ui.accessibility_touch(old, P::Start, 400., 240.);
                }
            } else {
                app.pointer_touch = Some(old);
                if let Some(setup) = &mut app.audio_setup {
                    setup.frame(false, None);
                    setup.pointer((400., 240.));
                    setup.mouse_down();
                } else {
                    app.ui.pointer_moved((400., 240.));
                    app.ui.mouse_pressed(MouseButton::Left);
                }
            }
            assert!(matches!(app.detach_desktop_touch(), Signal::None));
            assert!(app.pointer_touch.is_none());
            app.audio_setup = if handoff == 0 { None } else {
                Some(ui::audio_setup::State::new(app.audio_config.clone(), None, false, true))
            };
            let node = app.ui.engine.node().id.clone();
            touch.phase = TouchPhase::Moved;
            assert!(app.touch_contacts.track(&touch).is_none());
            touch.phase = TouchPhase::Ended;
            assert!(app.touch_contacts.track(&touch).is_none(),
                "the old owner's release could be delivered to the new page");
            assert_eq!(app.ui.engine.node().id, node);
            touch.phase = TouchPhase::Started;
            let fresh = app.touch_contacts.track(&touch).unwrap();
            assert_ne!(fresh, old);
            touch.phase = TouchPhase::Ended;
            assert_eq!(app.touch_contacts.track(&touch), Some(fresh));
            drop(app);
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
