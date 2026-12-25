#[cfg(not(any(target_os = "android", target_os = "ios")))]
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

#[cfg(any(target_os = "android", target_os = "ios"))]
struct TouchPress {
    id: u64,
    anchor: (f32, f32),
    scrolled: bool,
    deferred: bool,
}

struct App {
    #[cfg(target_os = "ios")]
    pad: clannad_remake::gamepad::Mobile,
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
    #[cfg(any(target_os = "android", target_os = "ios"))]
    touch: Option<TouchPress>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    gestures: crate::touch::Gestures,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    active: bool,
    #[cfg(target_os = "ios")]
    audio_resume: Option<crate::ui::AudioResume>,
    #[cfg(target_os = "ios")]
    audio_started: bool,
}
impl App {
    fn new(ui: Ui, smoke: bool) -> Self {
        Self {
            #[cfg(target_os = "ios")]
            pad: Default::default(),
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
            #[cfg(any(target_os = "android", target_os = "ios"))]
            touch: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            gestures: crate::touch::Gestures::default(),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            active: false,
            #[cfg(target_os = "ios")]
            audio_resume: None,
            #[cfg(target_os = "ios")]
            audio_started: false,
        }
    }
    fn signal(&mut self, signal: Signal, events: &ActiveEventLoop) {
        match signal {
            Signal::Quit => self.quit(events),
            Signal::Fullscreen if cfg!(any(target_os = "android", target_os = "ios")) => {}
            Signal::Fullscreen => {
                self.ui.settings.fullscreen = !self.ui.settings.fullscreen;
                self.ui.save_settings();
                self.apply_window_settings();
            }
            Signal::ApplyWindowSettings => self.apply_window_settings(),
            Signal::None => {}
        }
    }
    fn quit(&mut self, events: &ActiveEventLoop) {
        // iOS has no supported way to close an app: leaving the foreground is
        // what the user recognises as quitting, so everything is flushed first.
        #[cfg(target_os = "ios")]
        {
            let _ = events;
            if !self.smoke && self.ui.view != View::Title {
                self.ui.autosave();
            }
            self.ui.save_settings();
            unsafe extern "C" {
                fn clannad_ios_quit();
            }
            unsafe { clannad_ios_quit() };
        }
        #[cfg(not(target_os = "ios"))]
        events.exit();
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
            // iOS keeps the window and its surface across a background trip, so
            // returning only needs to restart the frame clock and the audio.
            #[cfg(target_os = "ios")]
            if !self.active {
                self.set_active(true);
                if let Some(renderer) = &self.renderer {
                    renderer.window.request_redraw();
                }
            }
            return;
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let attributes = Window::default_attributes();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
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
            #[cfg(target_os = "ios")]
            {
                use winit::platform::ios::WindowExtIOS;
                // The runtime owns every pixel: no status bar, no home pill, and
                // the safe area is folded into the layout instead.
                window.set_prefers_status_bar_hidden(true);
                window.set_prefers_home_indicator_hidden(true);
                sync_insets();
            }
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
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                self.ui.start_audio();
                #[cfg(target_os = "android")]
                self.set_active(renderer.window.has_focus());
                // UIKit reports Resumed when the scene becomes active.
                #[cfg(target_os = "ios")]
                self.set_active(true);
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
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.set_active(false);
        self.font_ime = None;
        // Android destroys the native surface; iOS only pauses the process, and
        // recreating the window there would drop the Metal layer for nothing.
        #[cfg(target_os = "android")]
        {
            self.renderer = None;
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        #[cfg(target_os = "ios")]
        if !crate::ios_resources::ready()
            && matches!(
                event,
                WindowEvent::Touch(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::KeyboardInput { .. }
                    | WindowEvent::Ime(_)
                    | WindowEvent::CursorMoved { .. }
            )
        {
            return;
        }

        if matches!(
            &event,
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
        ) {
            self.ui.mouse_activity();
        }
        // A page switch can change its geometry while the mouse stays still.
        // Re-map the physical position before the next click or scroll.
        if matches!(
            &event,
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
        ) && let (Some(renderer), Some((x, y))) = (&self.renderer, self.mouse_position)
        {
            self.ui
                .pointer_moved(renderer.logical_pointer(x, y, self.ui.ignores_safe_area()));
        }
        match event {
            WindowEvent::CloseRequested => {
                if !self.smoke && self.ui.view != View::Title {
                    self.ui.autosave();
                }
                events.exit();
            }
            WindowEvent::Resized(size) => {
                #[cfg(target_os = "ios")]
                sync_insets();
                #[cfg(any(target_os = "android", target_os = "ios"))]
                self.cancel_touch();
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
                #[cfg(target_os = "ios")]
                self.ui
                    .accessibility_context(self.active && !value, crate::ios_resources::ready());
                #[cfg(not(target_os = "ios"))]
                self.ui.accessibility_suspend(value);
                self.next_frame = Instant::now();
            }
            WindowEvent::Focused(focused) => {
                self.ui.audio.set_focused(focused);
                #[cfg(target_os = "ios")]
                self.ui.accessibility_context(
                    focused && !self.occluded,
                    crate::ios_resources::ready(),
                );
                #[cfg(not(target_os = "ios"))]
                self.ui.accessibility_suspend(!focused || self.occluded);
                #[cfg(any(target_os = "android", target_os = "ios"))]
                if self.renderer.is_some() {
                    self.set_active(focused);
                }
                if !focused {
                    self.ui.blur_text_search();
                    self.ui.clear_held_inputs();
                    self.ui.finish_slider();
                    self.ui.set_settings_shift(false);
                }
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            WindowEvent::Touch(touch) if self.active => self.touch_event(touch, events),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse_position = Some((position.x as f32, position.y as f32));
                if let Some(r) = &self.renderer {
                    let pointer = r.logical_pointer(
                        position.x as f32,
                        position.y as f32,
                        self.ui.ignores_safe_area(),
                    );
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
                self.ui.set_settings_shift(modifiers.state().shift_key());
                self.ui.set_settings_ctrl(modifiers.state().control_key());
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
                #[cfg(target_os = "android")]
                if event.logical_key == Key::Named(NamedKey::BrowserBack) {
                    if event.state == ElementState::Pressed && !event.repeat {
                        self.system_back(events);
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
                self.ui.keyboard_activity();
                if self.ui.controller_key(&event.logical_key) {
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
                #[cfg(any(target_os = "android", target_os = "ios"))]
                if !self.active || self.renderer.is_none() {
                    return;
                }
                #[cfg(target_os = "ios")]
                if self.audio_started && crate::audio::take_source_failure().is_some() {
                    self.audio_resume = self.ui.audio_resume_point();
                    self.ui.clear_held_inputs();
                    self.cancel_touch();
                    self.ui.audio = crate::audio::Audio::inactive();
                    self.audio_started = false;
                    crate::ios_resources::reopen();
                }
                #[cfg(target_os = "ios")]
                if crate::ios_resources::ready() || self.ui.view == View::Title {
                    self.ui.update();
                } else {
                    self.ui.reset_frame_clock();
                }
                #[cfg(not(target_os = "ios"))]
                self.ui.update();
                // UIKit can publish new safe-area insets after winit's Resized
                // event while rotating; refresh each frame so the layout does not
                // keep the previous orientation's insets.
                #[cfg(target_os = "ios")]
                sync_insets();
                let ignore_safe_area = self.ui.ignores_safe_area();
                if let Some(renderer) = &self.renderer {
                    self.ui.set_display_bounds(
                        renderer.ui_bounds(ignore_safe_area),
                        renderer.surface_bounds(ignore_safe_area),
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
                    match renderer.draw(frame) {
                        Ok(true) => {
                            #[cfg(target_os = "ios")]
                            crate::ios_resources::after_present();
                        }
                        Ok(false) => return,
                        Err(error) => {
                            self.error = Some(format!("{error:#}"));
                            events.exit();
                            return;
                        }
                    }
                }
                self.smoke_step(events);
                self.next_frame = Instant::now() + self.frame_interval();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if !self.active {
            events.set_control_flow(ControlFlow::Wait);
            return;
        }
        #[cfg(target_os = "ios")]
        if self.active && crate::ios_resources::ready() && !self.audio_started {
            if let Some(db) = crate::ios_resources::take_text()
                && let Err(error) = self.ui.bind_original(db)
            {
                eprintln!("原版剧情载入失败：{error:#}");
                crate::ios_resources::reopen();
                return;
            }
            if let Some(root) = crate::ios_resources::take_legacy_source() {
                self.ui.resume_artwork(&root);
                self.ui.legacy_import_source(&root);
                if self.ui.view == View::Title
                    && root.join(clannad_legacy::ENGINE_EXE).is_file()
                    && let Ok(documents) = clannad_remake::asset_data::documents()
                    && std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(documents.join(".legacy-import-offered"))
                        .is_ok()
                {
                    self.ui.offer_legacy_import();
                }
            }
            self.ui.start_audio_resuming(self.audio_resume.take());
            self.audio_started = true;
        }
        #[cfg(target_os = "ios")]
        if self.audio_started
            && crate::ios_resources::ready()
            && !self.occluded
            && self.renderer.is_some()
        {
            for event in self.pad.poll(&self.ui.settings.gamepad) {
                let signal = self.ui.gamepad(event);
                self.signal(signal, events);
            }
        }
        #[cfg(target_os = "ios")]
        {
            self.ui.accessibility_suspend(
                !self.active || self.occluded || !crate::ios_resources::ready(),
            );
            if let Some(milliseconds) = self.ui.take_accessibility_vibration() {
                unsafe extern "C" {
                    fn clannad_ios_accessibility_haptic(milliseconds: u32, controller: bool);
                }
                unsafe {
                    clannad_ios_accessibility_haptic(
                        milliseconds,
                        self.ui.accessibility_haptic_on_controller(),
                    );
                }
            }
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
    fn system_back(&mut self, events: &ActiveEventLoop) {
        self.cancel_touch();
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
#[cfg(any(target_os = "android", target_os = "ios"))]
impl App {
    fn cancel_touch(&mut self) {
        self.touch = None;
        self.gestures.clear();
        self.ui.cancel_touch();
    }

    fn set_active(&mut self, active: bool) {
        #[cfg(target_os = "ios")]
        self.ui
            .accessibility_context(active && !self.occluded, crate::ios_resources::ready());
        #[cfg(not(target_os = "ios"))]
        self.ui.accessibility_suspend(!active || self.occluded);
        if self.active == active {
            return;
        }
        self.active = active;

        #[cfg(target_os = "ios")]
        if !active {
            self.pad.suspend();
            self.ui.gamepad(clannad_remake::gamepad::Event::Reset);
        }
        self.next_frame = Instant::now();
        if active {
            #[cfg(target_os = "android")]
            if !self.ui.audio.set_stream_active(true) {
                self.ui.start_audio();
            }
            // CoreAudio tears the output down while the app is suspended, so the
            // stream is rebuilt here — at the position it stopped at.
            #[cfg(target_os = "ios")]
            {
                unsafe extern "C" {
                    fn clannad_ios_audio_activate();
                }
                unsafe { clannad_ios_audio_activate() };
                // Resume after both the scene and the original resource directory are ready.
            }
            self.ui.reset_frame_clock();
        } else {
            self.cancel_touch();
            #[cfg(target_os = "ios")]
            {
                if self.audio_started {
                    self.audio_resume = self.ui.audio_resume_point();
                    self.audio_started = false;
                }
            }
            #[cfg(target_os = "android")]
            self.ui.audio.set_stream_active(false);
            if self.ui.view != View::Title {
                self.ui.autosave();
            }
        }
    }

    fn touch_event(&mut self, touch: winit::event::Touch, events: &ActiveEventLoop) {
        use crate::touch::{Area, Phase};
        use winit::event::TouchPhase;
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let ignore_safe_area = self.ui.ignores_safe_area();
        let p = renderer.logical_pointer(
            touch.location.x as f32,
            touch.location.y as f32,
            ignore_safe_area,
        );
        let inside = renderer.touch_in_bounds(
            touch.location.x as f32,
            touch.location.y as f32,
            ignore_safe_area,
        );
        if touch.phase == TouchPhase::Started {
            self.ui.mouse_activity();
        }
        let phase = match touch.phase {
            TouchPhase::Started => Phase::Start,
            TouchPhase::Moved => Phase::Move,
            TouchPhase::Ended => Phase::End,
            TouchPhase::Cancelled => Phase::Cancel,
        };
        if cfg!(feature = "accessibility") {
            let phase = match touch.phase {
                TouchPhase::Started => clannad_remake::accessibility::gesture::Phase::Start,
                TouchPhase::Moved => clannad_remake::accessibility::gesture::Phase::Move,
                TouchPhase::Ended => clannad_remake::accessibility::gesture::Phase::End,
                TouchPhase::Cancelled => clannad_remake::accessibility::gesture::Phase::Cancel,
            };
            let signal = self.ui.accessibility_touch(touch.id, phase, p.0, p.1);
            renderer.window.request_redraw();
            self.signal(signal, events);
            return;
        }
        let area = if self.ui.dialogue_touch_available() {
            Area::Dialogue
        } else if inside && self.ui.timeline_pinch_allowed(p) {
            Area::Timeline
        } else {
            Area::Other
        };
        let gesture = self
            .gestures
            .update(touch.id, phase, p, area, Instant::now());
        if gesture.began {
            self.touch = None;
            self.ui.cancel_touch();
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
    if let Some(proxy) = WAKE_GAME.get() {
        let _ = proxy.send_event(());
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_setInsets(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    render::layout::set_insets([left, top, right, bottom]);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_requestBack(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) {
    BACK_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
    if let Some(proxy) = WAKE_GAME.get() {
        let _ = proxy.send_event(());
    }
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

// Touch platforms keep polling while the 100k-node story and direction indexes
// are being prepared on a worker.
#[cfg(any(target_os = "android", target_os = "ios"))]
struct Startup {
    story: std::sync::mpsc::Receiver<Result<ui::LoadedStory>>,
    saves: std::path::PathBuf,
    surface_ready: bool,
    game: Option<App>,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl ApplicationHandler for Startup {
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
        #[cfg(target_os = "android")]
        if EXIT_REQUESTED.load(std::sync::atomic::Ordering::Acquire) {
            events.exit();
            return;
        }
        if let Some(game) = &mut self.game {
            #[cfg(target_os = "android")]
            if BACK_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel) {
                game.system_back(events);
            }
            if let Some(renderer) = &game.renderer {
                renderer.window.request_redraw();
            }
            return;
        }
        let result = match self.story.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(error) => Err(error).context("story loader stopped"),
        };
        let loaded = result.and_then(|story| Ui::from_story(self.saves.clone(), story));
        match loaded {
            Ok(mut ui) => {
                ui.accessibility_context(false, false);
                let mut game = App::new(ui, false);
                if self.surface_ready {
                    game.resumed(events);
                }
                #[cfg(target_os = "android")]
                if BACK_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    game.system_back(events);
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
        if let Err(error) = render::hd_art::android::init(&app) {
            eprintln!("Android HD initialization: {error:#}; using bundled artwork");
        }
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
        let mut startup = Startup {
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

/// UIKit's safe area, in physical pixels, as reported by `packaging/ios/main.m`.
#[cfg(target_os = "ios")]
fn sync_insets() {
    unsafe extern "C" {
        fn clannad_ios_insets(out: *mut f64);
    }
    let mut insets = [0f64; 4];
    unsafe { clannad_ios_insets(insets.as_mut_ptr()) };
    render::layout::set_insets(insets.map(|value| value.round() as i32));
}

/// Entry point called from `packaging/ios/main.m`. `run_app` hands control to
/// `UIApplicationMain`, so this never returns.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn clannad_ios_start() {
    let launch = || -> Result<()> {
        crate::asset_data::mount()?;
        let saves = crate::asset_data::documents()?.join("saves");
        let events = EventLoop::builder().build()?;
        let proxy = events.create_proxy();
        let (tx, story) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("story-loader".into())
            .spawn(move || {
                let _ = tx.send(ui::LoadedStory::load());
                let _ = proxy.send_event(());
            })?;
        let mut startup = Startup {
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
        // There is no window to draw on yet, so leave the reason where the Files
        // app can show it.
        if let Ok(documents) = crate::asset_data::documents() {
            let _ = std::fs::write(documents.join("startup-error.txt"), format!("{error:#}\n"));
        }
    }
}
