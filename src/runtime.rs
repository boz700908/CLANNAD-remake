#[cfg(not(target_os = "android"))]
use crate::settings;
use crate::ui::{Action, Signal, Ui, View};
use crate::{bindings, render, ui, window_size};
use anyhow::{Context, Result};
#[cfg(not(target_os = "android"))]
use clannad_remake::story::OPENING_SHOTS;
use clannad_remake::story::Scene;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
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
        if window.fullscreen().is_some() {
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

#[cfg(target_os = "android")]
struct TouchPress {
    id: u64,
    anchor: (f32, f32),
    scrolled: bool,
    deferred: bool,
}

struct App {
    renderer: Option<render::Renderer>,
    ui: Ui,
    next_frame: Instant,
    smoke: bool,
    stage: usize,
    stage_started: Instant,
    smoke_position: String,
    error: Option<String>,
    occluded: bool,
    font_ime: Option<[i32; 4]>,
    window_grip: WindowGrip,
    resize_direction: Option<ResizeDirection>,
    native_aspect: bool,
    consumed_window_press: bool,
    mouse_position: Option<(f32, f32)>,
    #[cfg(target_os = "android")]
    touch: Option<TouchPress>,
    #[cfg(target_os = "android")]
    gestures: crate::touch::Gestures,
    #[cfg(target_os = "android")]
    nav: crate::ui::touch::State,
    #[cfg(target_os = "android")]
    active: bool,
    #[cfg(target_os = "android")]
    original_audio: crate::audio::documents::Gate,
}
impl App {
    fn new(ui: Ui, smoke: bool) -> Self {
        Self {
            renderer: None,
            ui,
            next_frame: Instant::now(),
            smoke,
            stage: 0,
            stage_started: Instant::now(),
            smoke_position: String::new(),
            error: None,
            occluded: false,
            font_ime: None,
            window_grip: WindowGrip::Content,
            resize_direction: None,
            native_aspect: false,
            consumed_window_press: false,
            mouse_position: None,
            #[cfg(target_os = "android")]
            touch: None,
            #[cfg(target_os = "android")]
            gestures: crate::touch::Gestures::default(),
            #[cfg(target_os = "android")]
            nav: Default::default(),
            #[cfg(target_os = "android")]
            active: false,
            #[cfg(target_os = "android")]
            original_audio: Default::default(),
        }
    }
    fn signal(&mut self, signal: Signal, events: &ActiveEventLoop) {
        match signal {
            Signal::Quit => events.exit(),
            Signal::Fullscreen if cfg!(target_os = "android") => {}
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
        if cfg!(target_os = "android") {
            return;
        }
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
        #[cfg(target_os = "android")]
        let attributes = Window::default_attributes();
        #[cfg(not(target_os = "android"))]
        let attributes = Window::default_attributes()
            .with_title("CLANNAD")
            .with_decorations(false)
            .with_inner_size({
                let (width, height) = settings::WINDOW_SIZES[self.ui.settings.window_size];
                winit::dpi::LogicalSize::new(width, height)
            })
            .with_fullscreen(
                self.ui
                    .settings
                    .fullscreen
                    .then_some(Fullscreen::Borderless(None)),
            )
            .with_min_inner_size(window_size::MIN_SIZE)
            .with_visible(false);
        let result = (|| -> Result<render::Renderer> {
            #[cfg(target_os = "linux")]
            let attributes = {
                // X11 reads the window icon; Wayland shells resolve the matching
                // desktop entry by app ID instead.
                const APP_ID: &str = "org.springhill.clannad-remake";
                let image = image::load_from_memory(include_bytes!("../assets/branding/app-icon.png"))
                    .context("decode Linux application icon")?
                    .thumbnail(256, 256)
                    .into_rgba8();
                let (width, height) = image.dimensions();
                let icon = winit::window::Icon::from_rgba(image.into_raw(), width, height)?;
                let attributes = attributes.with_window_icon(Some(icon));
                if winit::platform::x11::ActiveEventLoopExtX11::is_x11(events) {
                    winit::platform::x11::WindowAttributesExtX11::with_name(
                        attributes, APP_ID, "clannad-remake",
                    )
                } else {
                    winit::platform::wayland::WindowAttributesExtWayland::with_name(
                        attributes, APP_ID, "clannad-remake",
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
        match result {
            Ok(renderer) => {
                self.ui.set_available_fonts(renderer.font_families());
                // Decode/upload the scene library before starting real-time audio.
                #[cfg(not(target_os = "android"))]
                self.ui.start_audio();
                #[cfg(target_os = "android")]
                self.set_android_active(renderer.window.has_focus());
                eprintln!("Renderer: {}", renderer.adapter_name);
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
    #[cfg(target_os = "android")]
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.set_android_active(false);
        self.renderer = None;
        self.font_ime = None;
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        #[cfg(target_os = "android")]
        if !self.original_audio.ready && matches!(&event, WindowEvent::Touch(_) | WindowEvent::MouseInput{..} | WindowEvent::MouseWheel{..} | WindowEvent::KeyboardInput{..} | WindowEvent::Ime(_)) { return; }
        // A page switch can change its geometry while the mouse stays still.
        // Re-map the physical position before the next click or scroll.
        if matches!(&event, WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. })
            && let (Some(renderer), Some((x, y))) = (&self.renderer, self.mouse_position)
        {
            self.ui.pointer_moved(renderer.logical_pointer(x, y, self.ui.ignores_safe_area()));
        }
        match event {
            WindowEvent::CloseRequested => {
                if !self.smoke && self.ui.view != View::Title {
                    self.ui.autosave();
                }
                events.exit();
            }
            WindowEvent::Resized(size) => {
                #[cfg(target_os = "android")]
                self.cancel_android_touch();
                if let Some(r) = &mut self.renderer {
                    let size = if cfg!(target_os = "android") || self.native_aspect {
                        size
                    } else {
                        window_size::constrain(&r.window, size, self.resize_direction)
                    };
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::Occluded(value) => {
                self.occluded = value;
                self.next_frame = Instant::now();
            }
            WindowEvent::Focused(focused) => {
                self.ui.audio.set_focused(focused);
                #[cfg(target_os = "android")]
                if self.renderer.is_some() {
                    self.set_android_active(focused);
                }
                if !focused {
                    // Losing focus means the app is going away, so the reading stops with it.
                    self.ui.narrator.clear();
                    self.ui.blur_text_search();
                    self.ui.clear_held_inputs();
                    self.ui.finish_slider();
                    self.ui.set_settings_shift(false);
                }
            }
            #[cfg(target_os = "android")]
            WindowEvent::Touch(touch) if self.active => self.android_touch(touch, events),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse_position = Some((position.x as f32, position.y as f32));
                if let Some(r) = &self.renderer {
                    let pointer = r.logical_pointer(position.x as f32, position.y as f32, self.ui.ignores_safe_area());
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
                self.mouse_position = None;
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
                self.ui.set_settings_shift(modifiers.state().shift_key())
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
            WindowEvent::MouseWheel { delta, .. } => {
                self.ui.narrator.note_input();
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
                if event.state == ElementState::Pressed {
                    self.ui.narrator.note_input();
                }
                #[cfg(target_os = "android")]
                if event.logical_key == Key::Named(NamedKey::BrowserBack) {
                    if event.state == ElementState::Pressed && !event.repeat {
                        self.android_back(events);
                    }
                    return;
                }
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
                // A key is one way of asking; a finger is another. Both go
                // through the same entry, so a page never had to tell them
                // apart.
                let signal = match ui::Intent::from_key(&event.logical_key) {
                    Some(intent) => self.ui.intent(intent),
                    None => self.ui.key_pressed(&event.logical_key),
                };
                self.signal(signal, events);
            }
            WindowEvent::RedrawRequested => {
                #[cfg(target_os = "android")]
                if !self.active || self.renderer.is_none() {
                    return;
                }
                #[cfg(target_os = "android")]
                let advance = self.original_audio.ready || self.ui.view == View::Title;
                #[cfg(not(target_os = "android"))]
                let advance = true;
                if advance { self.ui.update(); }
                let ignore_safe_area = self.ui.ignores_safe_area();
                if let Some(renderer) = &self.renderer {
                    self.ui.set_display_bounds(
                        renderer.ui_bounds(ignore_safe_area), renderer.surface_bounds(ignore_safe_area),
                        renderer.canvas_bounds(ignore_safe_area),
                    );
                }
                let frame = self.ui.frame();
                if let Some(renderer) = &mut self.renderer {
                    let ime_rect = self.ui.text_search_rect().map(|[x, y, w, h]| {
                        let (scale, ox, oy) = renderer.geometry(ignore_safe_area);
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
                    renderer.window.set_cursor_visible(self.ui.cursor_visible());
                    let drawn = renderer.draw(&frame);
                    #[cfg(target_os = "android")]
                    if matches!(&drawn, Ok(true)) { self.original_audio.after_present(&mut self.ui); }
                    if let Err(error) = drawn {
                        self.error = Some(format!("{error:#}"));
                        events.exit();
                        return;
                    }
                }
                self.smoke_step(events);
                self.next_frame = Instant::now() + self.frame_interval();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Err(error)=self.original_audio.poll(&mut self.ui,self.active) {
            self.error=Some(error.to_string());events.exit();return;
        }
        #[cfg(target_os = "android")]
        if !self.active {
            events.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.occluded || self.renderer.is_none() {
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
    #[cfg(target_os = "android")]
    fn android_back(&mut self, events: &ActiveEventLoop) {
        if !self.original_audio.ready {return;}
        self.cancel_android_touch();
        let signal = if self.ui.view == View::Title {
            self.ui.perform(Action::Open(View::QuitConfirm))
        } else {
            self.ui.key_pressed(&Key::Named(NamedKey::Escape))
        };
        self.signal(signal, events);
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(if self.ui.settings.reduce_cpu { 33 } else { 16 })
    }
}
#[cfg(not(target_os = "android"))]
pub fn desktop_main() -> Result<()> {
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
    if std::env::args().any(|a| a == "--preview") {
        ui.perform(Action::Start(true));
    }
    if std::env::args().any(|a| a == "--timeline") {
        ui.perform(Action::Open(View::Timeline));
    }
    if std::env::args().any(|a| a == "--gallery") {
        ui.perform(Action::Open(View::Scenes));
    }
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--verbose-audio") {
        ui.enable_verbose_audio_diagnostics();
    }
    if let Some(position) = args.iter().position(|a| a == "--calendar") {
        let day = args
            .get(position + 1)
            .context("--calendar 后需要四位日期，例如 0428")?;
        ui.perform(Action::Calendar(day.clone()));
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
        ui.perform(Action::Jump(node));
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
    run(builder.build()?, ui, smoke, save_dir)
}

#[cfg(not(target_os = "android"))]
fn run(event_loop: EventLoop<()>, ui: Ui, smoke: bool, save_dir: std::path::PathBuf) -> Result<()> {
    let mut app = App::new(ui, smoke);
    event_loop.run_app(&mut app)?;
    if smoke {
        let _ = std::fs::remove_dir_all(save_dir);
    }
    if let Some(error) = app.error {
        anyhow::bail!(error)
    }
    Ok(())
}

#[cfg(target_os = "android")]
impl App {
    fn cancel_android_touch(&mut self) {
        self.touch = None;
        self.gestures.clear();
        self.nav = Default::default();
        self.ui.cancel_touch();
    }

    fn set_android_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.next_frame = Instant::now();
        if active {
            if self.original_audio.ready && !self.ui.audio.set_stream_active(true) {
                self.ui.start_audio();
            }
            self.ui.reset_frame_clock();
        } else {
            self.cancel_android_touch();
            self.ui.audio.set_stream_active(false);
            if self.ui.view != View::Title {
                self.ui.autosave();
            }
        }
    }

    fn android_touch(&mut self, touch: winit::event::Touch, events: &ActiveEventLoop) {
        use crate::touch::{Area, Phase};
        use winit::event::TouchPhase;
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let ignore_safe_area = self.ui.ignores_safe_area();
        let p = renderer.logical_pointer(touch.location.x as f32, touch.location.y as f32, ignore_safe_area);
        let inside = renderer.touch_in_bounds(touch.location.x as f32, touch.location.y as f32, ignore_safe_area);
        let phase = match touch.phase {
            TouchPhase::Started => Phase::Start,
            TouchPhase::Moved => Phase::Move,
            TouchPhase::Ended => Phase::End,
            TouchPhase::Cancelled => Phase::Cancel,
        };
        // A finger is user input: it keeps the speech queue from cutting the
        // line the player is still reading.
        if matches!(phase, Phase::Start) {
            self.ui.narrator.note_input();
        }
        let area = if self.ui.dialogue_touch_available() {
            Area::Dialogue
        } else if inside && self.ui.timeline_pinch_allowed(p) {
            Area::Timeline
        } else {
            Area::Other
        };
        let nav = self.nav.event(touch.phase, touch.id, p, Instant::now());
        let gesture = self.gestures.update(touch.id, phase, p, area, Instant::now());
        if gesture.began {
            self.touch = None;
            self.ui.cancel_touch();
        }
        // The accessibility gestures sit next to the pointer path rather than
        // replacing it: a swipe asks for the direction a keyboard would ask
        // for, and a drag that already scrolled the page keeps its scrolling
        // meaning.
        if let Some(nav) = nav {
            let scrolled = self.touch.as_ref().is_some_and(|press| press.scrolled);
            let mut signal = None;
            let acted = match nav {
                crate::ui::touch::Gesture::Intent(intent) if !scrolled && inside => {
                    signal = Some(self.ui.intent(intent));
                    true
                }
                // Copy, help and repeat are not about where the fingers were,
                // so a drag that already scrolled must not swallow them.
                crate::ui::touch::Gesture::Intent(
                    intent @ (crate::ui::Intent::Copy
                    | crate::ui::Intent::AppendCopy
                    | crate::ui::Intent::Help
                    | crate::ui::Intent::Repeat),
                ) => {
                    signal = Some(self.ui.intent(intent));
                    true
                }
                _ => false,
            };
            if acted {
                self.touch = None;
                self.ui.cancel_touch();
                if let Some(renderer) = self.renderer.as_ref() {
                    renderer.window.request_redraw();
                }
                if let Some(signal) = signal {
                    self.signal(signal, events);
                }
                return;
            }
        }
        if let Some(pinch) = gesture.pinch {
            self.ui.timeline_pinch(pinch);
        }
        if let Some(tap) = gesture.tap
            && self.ui.apply_dialogue_tap(tap)
        {
            self.touch = None;
            self.ui.cancel_touch();
            renderer.window.request_redraw();
            return;
        }
        if gesture.suppress {
            return;
        }
        if touch.phase == TouchPhase::Started {
            if self.touch.is_none() && inside {
                let deferred = self.ui.defer_dialogue_touch_press();
                self.touch = Some(TouchPress {
                    id: touch.id,
                    anchor: p,
                    scrolled: false,
                    deferred,
                });
                self.ui.pointer_moved(p);
                if !deferred {
                    self.ui.mouse_pressed(MouseButton::Left);
                }
            }
            return;
        }
        let Some(press) = self.touch.as_mut() else {
            return;
        };
        if press.id != touch.id {
            return;
        }
        match touch.phase {
            TouchPhase::Moved => {
                self.ui.pointer_moved(p);
                let dy = p.1 - press.anchor.1;
                if self.ui.touch_scrollable() && dy.abs() >= 32. {
                    self.ui.wheel(dy.signum());
                    press.scrolled = true;
                    press.anchor = p;
                }
            }
            TouchPhase::Ended if !press.scrolled && inside => {
                let deferred = press.deferred;
                self.touch = None;
                if deferred && gesture.tap.is_none() {
                    self.ui.cancel_touch();
                    return;
                }
                self.ui.pointer_moved(p);
                if deferred {
                    self.ui.mouse_pressed(MouseButton::Left);
                }
                let signal = self
                    .ui
                    .mouse_released(MouseButton::Left, renderer.presented_artwork());
                self.signal(signal, events);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.ui.cancel_touch();
                self.touch = None;
            }
            _ => {}
        }
    }
}

#[cfg(target_os = "android")]
static EXIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "android")]
static BACK_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "android")]
static WAKE_GAME: std::sync::OnceLock<winit::event_loop::EventLoopProxy<()>> =
    std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn wake_android() {
    if let Some(proxy) = WAKE_GAME.get() { let _ = proxy.send_event(()); }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_setInsets(
    _env: *mut std::ffi::c_void, _class: *mut std::ffi::c_void,
    left: i32, top: i32, right: i32, bottom: i32,
) {
    render::layout::set_insets([left, top, right, bottom]);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_requestBack(
    _env: *mut std::ffi::c_void, _class: *mut std::ffi::c_void,
) {
    BACK_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
    if let Some(proxy) = WAKE_GAME.get() { let _ = proxy.send_event(()); }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_requestExit(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) {
    EXIT_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
    if let Some(proxy) = WAKE_GAME.get() {
        let _ = proxy.send_event(());
    }
}

// Android synchronously waits for lifecycle acknowledgements. Keep polling while
// the 100k-node story and direction indexes are being prepared on a worker.
#[cfg(target_os = "android")]
struct AndroidStartup {
    story: std::sync::mpsc::Receiver<Result<ui::LoadedStory>>,
    saves: std::path::PathBuf,
    surface_ready: bool,
    game: Option<App>,
}

#[cfg(target_os = "android")]
impl ApplicationHandler for AndroidStartup {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.surface_ready = true;
        if let Some(game) = &mut self.game {
            game.resumed(events);
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.surface_ready = false;
        if let Some(game) = &mut self.game {
            game.suspended(events);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(game) = &mut self.game {
            game.window_event(events, id, event);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, _: ()) {
        if EXIT_REQUESTED.load(std::sync::atomic::Ordering::Acquire) {
            events.exit();
            return;
        }
        if let Some(game) = &mut self.game {
            if BACK_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel) {
                game.android_back(events);
            }
            if let Some(renderer) = &game.renderer { renderer.window.request_redraw(); }
            return;
        }
        let result = match self.story.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(error) => Err(error).context("Android story loader stopped"),
        };
        let loaded = result.and_then(|story| Ui::from_story(self.saves.clone(), story));
        match loaded {
            Ok(ui) => {
                let mut game = App::new(ui, false);
                if self.surface_ready {
                    game.resumed(events);
                }
                if BACK_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    game.android_back(events);
                }
                self.game = Some(game);
            }
            Err(error) => {
                eprintln!("CLANNAD story: {error:#}");
                events.exit();
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(game) = &mut self.game {
            game.about_to_wait(events);
        } else {
            events.set_control_flow(ControlFlow::Wait);
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let launch = || -> Result<()> {
        crate::asset_data::mount(&app)?;
        eprintln!("CLANNAD_AUDIO_POLICY_EXTERNAL_ORIGINAL_V1");
        crate::android_bridge::init(&app)?;
        if let Err(error) = render::hd_art::android::restore() {
            eprintln!("Android HD initialization: {error:#}; using bundled artwork");
        }
        crate::audio::documents::init(&app)?;
        let saves = app
            .internal_data_path()
            .context("Missing application files directory")?
            .join("saves");
        let events = EventLoop::builder().with_android_app(app).build()?;
        let proxy = events.create_proxy();
        let _ = WAKE_GAME.set(proxy.clone());
        if EXIT_REQUESTED.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        let (tx, story) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("story-loader".into())
            .spawn(move || {
                let _ = tx.send(ui::LoadedStory::load());
                let _ = proxy.send_event(());
            })?;
        let mut startup = AndroidStartup {
            story,
            saves,
            surface_ready: false,
            game: None,
        };
        events.run_app(&mut startup)?;
        if let Some(error) = startup.game.and_then(|game| game.error) {
            anyhow::bail!(error);
        }
        Ok(())
    };
    if let Err(error) = launch() {
        eprintln!("CLANNAD startup: {error:#}");
    }
}
