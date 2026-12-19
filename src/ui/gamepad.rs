//! Game-controller actions (clannad_remake::gamepad) applied to the UI. Menus reuse the
//! keyboard paths (arrows, Enter, Esc) so every screen keeps its own navigation; the story
//! screen gets the reading actions directly, independent of the keyboard bindings.
use super::cg_gallery::{Control as Gallery, Picker};
use super::timeline::Control as Timeline;
use super::{Action, HeldInput, Signal, Ui, View};
use clannad_remake::gamepad::{Action as Pad, Event};
use winit::keyboard::{Key, NamedKey};

impl Ui {
    /// True while the story waits on a choice (for the rumble cue).
    pub fn has_choices(&self) -> bool {
        self.view == View::Play && !self.director.choice_options().is_empty()
    }

    /// A message from outside the UI, such as the controller or the system.
    pub fn show_notice(&mut self, text: impl Into<String>) {
        self.notify(text);
    }

    pub fn gamepad(&mut self, event: Event) -> Signal {
        if self.accessibility_input_blocked()
            && matches!(event, Event::Down(_) | Event::Repeat(_) | Event::Scroll(_))
        {
            return Signal::None;
        }
        let key = |ui: &mut Self, key: NamedKey| ui.key_pressed(&Key::Named(key));
        self.accessibility_note_input();
        if cfg!(feature = "accessibility") {
            if self.inputs.edit.is_some() {
                use clannad_remake::accessibility::gesture::Action as Gesture;
                return match event {
                    Event::Down(Pad::Up | Pad::Left) | Event::Repeat(Pad::Up | Pad::Left) => {
                        self.accessibility_gesture(Gesture::Up)
                    }
                    Event::Down(Pad::Down | Pad::Right) | Event::Repeat(Pad::Down | Pad::Right) => {
                        self.accessibility_gesture(Gesture::Down)
                    }
                    Event::Down(Pad::Confirm) => self.accessibility_gesture(Gesture::Confirm),
                    Event::Down(Pad::Back) => self.accessibility_gesture(Gesture::Cancel),
                    _ => Signal::None,
                };
            }

            let semantic_key = match event {
                Event::Down(Pad::Up) | Event::Repeat(Pad::Up) => Some(NamedKey::ArrowUp),
                Event::Down(Pad::Down) | Event::Repeat(Pad::Down) => Some(NamedKey::ArrowDown),
                Event::Down(Pad::Left) | Event::Repeat(Pad::Left) => Some(NamedKey::ArrowLeft),
                Event::Down(Pad::Right) | Event::Repeat(Pad::Right) => Some(NamedKey::ArrowRight),
                Event::Down(Pad::Confirm) => Some(NamedKey::Enter),
                _ => None,
            };
            if let Some(key) = semantic_key
                && let Some(signal) = self.accessibility_key(&Key::Named(key))
            {
                return signal;
            }
            if matches!(event, Event::Down(Pad::Backlog | Pad::Rewind))
                && self.view == View::Timeline
            {
                self.accessibility.shift = matches!(event, Event::Down(Pad::Backlog));
                let signal = self.accessibility_key(&Key::Named(NamedKey::Tab));
                self.accessibility.shift = false;
                return signal.unwrap_or(Signal::None);
            }
        }
        let play = self.view == View::Play;
        match event {
            Event::Scroll(lines) if !play => self.wheel(lines),
            Event::Scroll(_) | Event::Emergency => Signal::None,
            Event::Up(Pad::FastForward) => {
                self.release_input(HeldInput::Pad);
                Signal::None
            }
            Event::Up(_) => Signal::None,
            Event::Down(Pad::FastForward) => {
                if play {
                    self.inputs.held.insert(HeldInput::Pad);
                    self.set_skip_held(true);
                }
                Signal::None
            }
            Event::Down(action) | Event::Repeat(action) => {
                let repeat = matches!(event, Event::Repeat(_));
                match action {
                    Pad::Up => key(self, NamedKey::ArrowUp),
                    Pad::Down => key(self, NamedKey::ArrowDown),
                    Pad::Left if matches!(self.view, View::Save | View::Load) => {
                        key(self, NamedKey::PageUp)
                    }
                    Pad::Right if matches!(self.view, View::Save | View::Load) => {
                        key(self, NamedKey::PageDown)
                    }
                    // Left / right page and adjust in menus; while reading they would roll back.
                    Pad::Left if !play => key(self, NamedKey::ArrowLeft),
                    Pad::Right if !play => key(self, NamedKey::ArrowRight),
                    _ if repeat => Signal::None,
                    // The same actions remain reachable when docked, without a touch screen.
                    Pad::HideUi if self.view == View::Timeline => {
                        self.perform(Action::Timeline(Timeline::Search))
                    }
                    Pad::QuickSave if self.view == View::Timeline => {
                        self.perform(Action::Timeline(Timeline::Favorite))
                    }
                    Pad::Backlog if self.view == View::Timeline => {
                        self.perform(Action::Timeline(Timeline::Favorites))
                    }
                    Pad::QuickSave if self.view == View::History => {
                        self.perform(Action::Timeline(Timeline::Favorites))
                    }
                    Pad::Auto if self.view == View::Timeline => {
                        self.perform(Action::Timeline(Timeline::Shield))
                    }
                    Pad::Rewind if self.view == View::Timeline => {
                        self.perform(Action::Timeline(Timeline::Unfinished))
                    }
                    Pad::HideUi if self.view == View::CgGallery => {
                        self.perform(Action::Gallery(Gallery::Open(Picker::Scope)))
                    }
                    Pad::QuickSave if self.view == View::CgGallery => {
                        self.perform(Action::Gallery(Gallery::Favorite))
                    }
                    Pad::Backlog if self.view == View::CgGallery => {
                        self.perform(Action::Gallery(Gallery::Open(Picker::Person)))
                    }
                    Pad::Auto if self.view == View::CgGallery => {
                        self.perform(Action::Gallery(Gallery::Open(Picker::Version)))
                    }
                    Pad::Rewind if self.view == View::CgGallery => {
                        self.perform(Action::Gallery(Gallery::OnlyFavorites))
                    }
                    Pad::Confirm if play && !self.has_choices() => self.perform(Action::Advance),
                    Pad::Confirm => key(self, NamedKey::Enter),
                    Pad::Back => key(self, NamedKey::Escape),
                    Pad::Menu if play => self.perform(Action::Open(View::Pause)),
                    Pad::Menu => key(self, NamedKey::Escape),
                    Pad::HideUi if self.view == View::LegacyImport => key(self, NamedKey::Space),
                    Pad::HideUi if self.view == View::Load => self.perform(Action::Continue),
                    Pad::HideUi if play => self.perform(Action::ToggleDialogue),
                    Pad::Backlog if play => self.perform(Action::Open(View::History)),
                    Pad::Backlog if self.view == View::History => key(self, NamedKey::Escape),
                    Pad::Rewind if play => self.perform(Action::Rollback),
                    Pad::Auto if self.view == View::Load => key(self, NamedKey::Tab),
                    Pad::QuickSave if self.view == View::Load => {
                        self.perform(Action::PickArchive(0))
                    }
                    Pad::Auto if play => self.perform(Action::Auto),
                    Pad::QuickSave if play || self.view == View::Save => {
                        self.perform(Action::Save(0))
                    }
                    _ => Signal::None,
                }
            }
        }
    }
}
