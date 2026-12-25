use super::{Action, Signal, Ui, View, art_editor, settings::SettingChange};
use crate::settings;
use clannad_remake::direction::Gate;
use std::time::Instant;

impl Ui {
    pub(super) fn change_setting(&mut self, change: SettingChange) -> Signal {
        use SettingChange::*;
        let font_color = matches!(change, FontColor(..) | FontSize(..));
        let keep_revealed = matches!(change, TextSpeed(_) | InstantText) && self.complete();
        let mut window_changed = false;
        match change {
            ArtComparison(delta) => {
                self.adjust_art_comparison(delta);
                return Signal::None;
            }
            FontSize(target, delta) => {
                let value = self.font_preferences.size(target) + delta;
                self.font_preferences.set_size(target, value);
                self.font_preview_target = Some(target);
            }
            FontColor(target, kind, channel, delta) => {
                let mut color = self.font_preferences.color(target, kind);
                if let Some(value) = color.get_mut(channel) {
                    *value = (f32::from(*value) + delta).round().clamp(0., 255.) as u8;
                }
                self.font_preferences.set_color(target, kind, color);
            }
            TextSpeed(delta) => self.settings.text_speed += delta,
            GamepadDeadzone(delta) => self.settings.gamepad.deadzone += delta,
            GamepadScroll(delta) => self.settings.gamepad.scroll_speed += delta,
            InstantText => self.settings.instant_text = !self.settings.instant_text,
            AutoSpeed(speed) => self.settings.auto_speed = speed.min(2),
            TransitionSpeed(speed) => {
                self.settings.transition_speed = speed.min(1);
                self.settings.no_transition_animation = speed >= 2;
            }
            WindowOpacity(delta) => self.settings.window_opacity += delta,
            ShowDate => self.settings.show_date = !self.settings.show_date,
            CleanReading => self.settings.clean_reading = !self.settings.clean_reading,
            MarkChoices => self.settings.mark_choices = !self.settings.mark_choices,
            SkipUnread => self.settings.skip_unread = !self.settings.skip_unread,
            WheelAdvance => self.settings.wheel_advance = !self.settings.wheel_advance,
            ClickSkipTransitions => {
                self.settings.click_skip_transitions = !self.settings.click_skip_transitions
            }
            ReduceCpu => self.settings.reduce_cpu = !self.settings.reduce_cpu,
            OriginalArt(true) if self.hd_import.busy() => return Signal::None,
            OriginalArt(true) => {
                self.select_original_art(true);
                return Signal::None;
            }
            OriginalArt(false) => self.cancel_artwork_selection(),
            HdArt => {
                if self.settings.original_art || self.hd_import.busy() {
                    return Signal::None;
                }
                if !crate::render::hd_art::available() {
                    self.open_hd_import();
                    return Signal::None;
                }
                self.settings.hd_art = !self.settings.hd_art;
            }
            NoWindowAnimation => {
                self.settings.no_window_animation = !self.settings.no_window_animation
            }
            Fullscreen(enabled) => {
                self.settings.fullscreen = enabled;
                window_changed = true;
            }
            AudioVolume(bus, delta) => self.settings.audio.volumes[bus.index()] += delta,
            AudioEnabled(bus) => {
                let enabled = &mut self.settings.audio.enabled[bus.index()];
                *enabled = !*enabled;
            }
            BgmDucking => self.settings.audio.bgm_ducking = !self.settings.audio.bgm_ducking,
            DuckVolume(delta) => self.settings.audio.bgm_duck_volume += delta,
            MuteUnfocused => {
                self.settings.audio.mute_unfocused = !self.settings.audio.mute_unfocused
            }
            ContinueVoice => {
                self.settings.audio.continue_voice = !self.settings.audio.continue_voice
            }
            WaitForVoice => {
                self.settings.accessibility_wait_for_voice =
                    !self.settings.accessibility_wait_for_voice;
            }
            CharacterVolume(character, delta) => {
                if let Some(volume) = self.settings.audio.character_volumes.get_mut(character) {
                    *volume += delta;
                }
            }
            CharacterEnabled(character) => {
                if let Some(enabled) = self.settings.audio.character_enabled.get_mut(character) {
                    *enabled = !*enabled;
                }
            }
        }
        self.settings_preview_started = Instant::now();
        self.settings.normalize();
        if font_color {
            if self.panel.dragging.is_none() {
                self.save_font_preferences();
            }
            return Signal::None;
        }
        self.apply_settings();
        if keep_revealed {
            self.reveal_all = true;
        }
        if self.panel.dragging.is_none() {
            self.save_settings();
        }
        if window_changed {
            Signal::ApplyWindowSettings
        } else {
            Signal::None
        }
    }

    pub(super) fn apply_settings(&mut self) {
        self.speed = self.settings.text_speed;
        self.audio.apply_settings(&self.settings.audio);
        self.director.set_visual_preferences(
            self.settings.transition_speed,
            self.settings.no_transition_animation,
            self.settings.no_window_animation,
        );
    }

    pub(crate) fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(&self.settings_path) {
            self.notify(format!("设置已应用，但保存失败：{error}"));
        }
    }

    pub(super) fn voice_preview_id(&self, character: usize) -> Option<String> {
        crate::audio::voice_preview_id(character).map(str::to_owned)
    }

    pub fn is_fast_forwarding(&self) -> bool {
        self.view == View::Play && !self.skip_blocked && (self.skipping || self.skip_held)
    }

    pub fn set_skip_held(&mut self, held: bool) {
        if self.skip_held && !held {
            self.flush_read_progress();
        }
        if held != self.skip_held {
            self.skip_blocked = false;
        }
        self.skip_held = held;
        if held {
            self.automatic = false;
        }
        self.accessibility_report_play_state();
    }

    pub(super) fn stop_skipping(&mut self) {
        if self.skipping || self.skip_held {
            self.flush_read_progress();
        }
        self.inputs.held.clear();
        self.skipping = false;
        self.skip_held = false;
        self.skip_blocked = false;
        self.accessibility_report_play_state();
    }

    pub(super) fn record_read(&mut self) {
        if self.view == View::Play
            && !self.review_mode
            && self.director.is_message()
            && self.complete()
        {
            let id = &self.engine.node().id;
            if !self.read_progress.nodes.contains(id) && self.read_progress.nodes.insert(id.clone())
            {
                self.read_dirty = true;
                self.pending_read_count = self.pending_read_count.saturating_add(1);
            }
        }
    }

    pub fn flush_read_progress(&mut self) {
        if self.read_dirty {
            match settings::write_json(&self.read_progress_path, &self.read_progress) {
                Ok(()) => {
                    self.read_dirty = false;
                    self.pending_read_count = 0;
                }
                Err(error) => eprintln!("无法保存已读记录：{error}"),
            }
        }
    }

    pub(super) fn skipping_past_gate(&self) -> bool {
        let d = &self.director;
        if !self.is_fast_forwarding()
            || d.state.effects.movie.is_some()
            || d.state.effects.true_credits.is_some()
        {
            return false;
        }
        match d.gate {
            Gate::Message => {
                self.settings.skip_unread
                    || d.state
                        .message
                        .as_ref()
                        .is_some_and(|id| self.read_progress.nodes.contains(id))
            }
            Gate::Time { interruptible, .. } => interruptible,
            _ => false,
        }
    }

    pub(super) fn update_skipping(&mut self) {
        if self.director.state.effects.true_credits.is_some()
            || self
                .director
                .state
                .effects
                .movie
                .as_ref()
                .is_some_and(|m| m.resource == "SZZC")
        {
            return;
        }
        if !self.is_fast_forwarding() {
            return;
        }
        match self.director.gate {
            Gate::Message => {
                if !self.settings.skip_unread
                    && !self.read_progress.nodes.contains(&self.engine.node().id)
                {
                    self.skipping = false;
                    self.skip_blocked = true;
                    self.flush_read_progress();
                    self.notify("已到未读文本，快进已停止");
                } else {
                    self.reveal_all = true;
                    self.perform(Action::Advance);
                }
            }
            Gate::Time {
                interruptible: true,
                ..
            } => {
                let cues = self.director.advance();
                self.apply_cues(cues);
            }
            Gate::Choice | Gate::Finished => {
                self.skipping = false;
                self.skip_blocked = true;
                self.flush_read_progress();
            }
            _ => {}
        }
    }

    pub fn wheel(&mut self, y: f32) -> Signal {
        if self.accessibility_input_blocked() {
            return Signal::None;
        }
        if y != 0. {
            self.accessibility_note_input();
        }
        if self.art_editor.is_some() {
            if y != 0. {
                self.art_control(art_editor::Control::Step(if y > 0. { -1 } else { 1 }));
            }
            return Signal::None;
        }
        if self.updates.open() {
            if y != 0. {
                self.updates.scroll(-y.signum() * 52.);
            }
            return Signal::None;
        }
        if self.hd_import.help { return Signal::None; }
        if self.hd_import.prompt.is_some() && y != 0. {
            self.hd_control(super::hd_import::Control::Page(if y > 0. { -1 } else { 1 }));
            return Signal::None;
        }
        if y == 0. {
            return Signal::None;
        }
        if self.view == View::Timeline {
            self.timeline.wheel(y, self.cursor);
            return Signal::None;
        }
        if self.view == View::Continue {
            return self.review_wheel(y);
        }
        if matches!(self.view, View::Save | View::Load) {
            self.scroll_archive(if y > 0. { -1 } else { 1 });
            return Signal::None;
        }
        if self.view == View::LegacyImport {
            self.legacy_import_wheel(y);
            return Signal::None;
        }
        if self.view == View::CgGallery {
            self.gallery_wheel(y);
            return Signal::None;
        }
        if self.view == View::MusicRoom {
            self.scroll_music(if y > 0. { -3 } else { 3 });
            return Signal::None;
        }
        if self.view == View::Achievements {
            self.achievement_wheel(y);
            return Signal::None;
        }
        let input = if y > 0. { "WheelUp" } else { "WheelDown" };
        if self.inputs.edit.is_some() {
            return self.perform(Action::Binding(super::BindingAction::Input(input.into())));
        }
        if matches!(self.view, View::Fonts | View::Settings) && self.font_dropdown.is_some() {
            if self.pointer_in_font_list() {
                self.perform(Action::FontDropdownScroll(if y > 0. { -1 } else { 1 }));
            }
        } else if self.view == View::Settings
            && self.settings_tab == 3
            && self.panel.reset.is_none()
            && self.menu.pointer_ready()
        {
            self.perform(Action::ScrollVoice(if y > 0. { -38. } else { 38. }));
        } else if self.view == View::History {
            self.perform(Action::Scroll(if y > 0. { -52 } else { 52 }));
        } else if self.view == View::Play {
            if let Some(action) = self.mapped_action(input) {
                return self.perform(action);
            }
        }
        Signal::None
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::temporary_ui;
    use super::*;
    use crate::audio::AudioBus;
    use clannad_remake::direction::Barrier;

    #[test]
    fn changes_persist_and_reset_covers_all_settings_and_both_fonts() {
        let (mut ui, path) = temporary_ui("full-settings");
        ui.perform(Action::Setting(SettingChange::TextSpeed(15.)));
        ui.perform(Action::Setting(SettingChange::AudioVolume(
            AudioBus::System,
            -0.1,
        )));
        ui.perform(Action::Setting(SettingChange::AutoSpeed(2)));
        ui.perform(Action::Setting(SettingChange::WheelAdvance));
        ui.perform(Action::Setting(SettingChange::CharacterEnabled(0)));
        assert_eq!(Ui::new(path.clone()).unwrap().settings, ui.settings);
        ui.perform(Action::ResetSettings);
        assert_eq!(ui.settings, crate::settings::Settings::default());
        assert_eq!(Ui::new(path.clone()).unwrap().settings, ui.settings);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn skipping_defers_read_voice_but_plays_it_when_stopping_on_that_line() {
        let (mut ui, path) = temporary_ui("skip-voice");
        ui.perform(Action::Jump("hill.question".into()));
        let id = ui.director.state.effects.message_voice.clone().unwrap();
        let has_voice = ui.audio.diagnostics().iter().any(|t| t.channel == "voice");
        ui.audio.play_voice(None);
        ui.read_progress.nodes.insert("hill.question".into());
        ui.set_skip_held(true);
        ui.apply_cues(vec![super::super::Cue::Voice(id.clone())]);
        assert_eq!(ui.deferred_voice.as_ref(), Some(&id));
        assert!(ui.audio.diagnostics().iter().all(|t| t.channel != "voice"));
        ui.set_skip_held(false);
        ui.apply_cues(vec![]);
        assert!(ui.deferred_voice.is_none());
        if has_voice {
            assert!(
                ui.audio
                    .diagnostics()
                    .iter()
                    .any(|t| t.channel == "voice" && t.id == id)
            );
        }
        ui.read_progress.nodes.clear();
        ui.audio.play_voice(None);
        ui.set_skip_held(true);
        ui.apply_cues(vec![super::super::Cue::Voice(id.clone())]);
        assert!(ui.deferred_voice.is_none());
        ui.update_skipping();
        assert!(ui.skip_blocked);
        if has_voice {
            assert!(
                ui.audio
                    .diagnostics()
                    .iter()
                    .any(|t| t.channel == "voice" && t.id == id)
            );
        }
        if path.exists() {
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn unread_skip_stops_without_advancing_and_read_progress_survives_restart() {
        let (mut ui, path) = temporary_ui("read-progress");
        ui.perform(Action::Start(false));
        ui.director.seek("hill.question").unwrap();
        ui.engine.seek("hill.question").unwrap();
        ui.line_changed();
        ui.set_skip_held(true);
        ui.update_skipping();
        assert_eq!(ui.engine.node().id, "hill.question");
        assert!(ui.skip_blocked);
        ui.reveal_all = true;
        ui.record_read();
        ui.flush_read_progress();
        let mut reopened = Ui::new(path.clone()).unwrap();
        assert!(reopened.read_progress.nodes.contains("hill.question"));
        reopened.perform(Action::Jump("hill.question".into()));
        reopened.set_skip_held(true);
        reopened.update_skipping();
        assert_ne!(reopened.engine.node().id, "hill.question");
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn display_and_wheel_preferences_change_the_actual_reading_frame_and_input() {
        let (mut ui, path) = temporary_ui("display-input-settings");
        ui.perform(Action::Jump("chapter1.00700".into()));
        ui.director.now_ms += 500;
        assert!(ui.frame().text.iter().any(|text| text.id == "chapter"));
        ui.change_setting(SettingChange::ShowDate);
        ui.change_setting(SettingChange::WindowOpacity(-0.5));
        let frame = ui.frame();
        assert!(!frame.text.iter().any(|text| text.id == "chapter"));
        let band = frame
            .quads
            .iter()
            .find(|quad| quad.rect == [0., 572., 1280., 148.])
            .unwrap();
        assert!((band.tint[3] - 0.36).abs() < 0.001);
        ui.settings.wheel_advance = false;
        ui.wheel(-1.);
        assert_eq!(ui.engine.node().id, "chapter1.00700");
        ui.settings.wheel_advance = true;
        ui.wheel(-1.);
        assert_ne!(ui.engine.node().id, "chapter1.00700");
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn auto_wait_starts_after_reveal_and_skip_respects_forced_waits() {
        let (mut ui, _) = temporary_ui("auto-and-skip-waits");
        ui.perform(Action::Jump("hill.question".into()));
        ui.settings.auto_speed = 2;
        ui.automatic = true;
        ui.update();
        assert_eq!(ui.engine.node().id, "hill.question");
        ui.last_tick = Instant::now() - std::time::Duration::from_millis(110);
        ui.update();
        if cfg!(feature = "accessibility") {
            assert_eq!(
                ui.engine.node().id,
                "hill.question",
                "automatic reading must wait for TTS"
            );
            ui.frame();
            // Enabling auto first reports its new state. Only after that
            // response ends may the pending body be submitted to TTS.
            ui.accessibility_test_complete_speech();
            ui.update();
            assert_eq!(
                ui.engine.node().id,
                "hill.question",
                "finishing the auto-state response must not skip body speech"
            );
            assert!(!ui.accessibility_auto_ready());
            ui.accessibility_test_complete_speech();
            ui.update();
        }
        assert_ne!(ui.engine.node().id, "hill.question");
        ui.perform(Action::Jump("hill.question".into()));
        let now = ui.director.now_ms;
        ui.director.gate = Gate::Time {
            until_ms: now + 6000,
            interruptible: false,
            barrier: Barrier::Wait,
        };
        ui.set_skip_held(true);
        ui.update_skipping();
        assert!(matches!(
            ui.director.gate,
            Gate::Time {
                interruptible: false,
                ..
            }
        ));
        ui.director.gate = Gate::Time {
            until_ms: now + 6000,
            interruptible: true,
            barrier: Barrier::Wait,
        };
        ui.update_skipping();
        assert_eq!(ui.director.now_ms, now);
        assert_ne!(ui.engine.node().id, "hill.question");
    }

    #[test]
    fn changing_text_preferences_keeps_an_already_visible_sentence_revealed() {
        let (mut ui, path) = temporary_ui("preserve-revealed-text");
        ui.perform(Action::Jump("hill.question".into()));
        ui.reveal_all = false;
        ui.director.now_ms = ui.director.state.message_started_ms + 1000;
        assert!(ui.complete());
        ui.perform(Action::Open(View::Settings));
        ui.change_setting(SettingChange::TextSpeed(-17.));
        assert!(ui.reveal_all && ui.complete());
        ui.reveal_all = false;
        ui.settings.instant_text = true;
        ui.change_setting(SettingChange::InstantText);
        assert!(ui.reveal_all && ui.complete());
        std::fs::remove_dir_all(path).unwrap();
    }
}
