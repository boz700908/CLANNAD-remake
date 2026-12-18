//! The lower display publishes the same stable targets as the upper display.
use super::*;

fn accessible_id(id: &str) -> u64 {
    id.bytes().fold(14695981039346656037u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1099511628211)
    }) & i64::MAX as u64
}
impl Ui {
    pub(crate) fn accessibility_apply_reader_handoff(&self) {
        let enabled = self.settings.accessibility_reader_handoff;
        let _ = crate::android_bridge::with_env(|env, activity| {
            env.call_method(
                activity.as_obj(),
                "a11yReaderHandoff",
                "(Z)V",
                &[jni::objects::JValue::Bool(u8::from(enabled))],
            )?;
            Ok(())
        });
    }
    pub(super) fn accessibility_mobile_vibrate(&self, milliseconds: i32) {
        let _ = crate::android_bridge::with_env(|env, activity| {
            env.call_method(
                activity.as_obj(),
                "a11yVibrate",
                "(I)V",
                &[jni::objects::JValue::Int(milliseconds)],
            )?;
            Ok(())
        });
    }
    pub(super) fn accessibility_subscreen_targets(&self, targets: &mut Vec<Target>) {
        if self.view != View::Play || !self.subscreen_reading() {
            return;
        }
        let options = self.director.choice_options();
        if !options.is_empty() {
            for (index, option) in options.iter().enumerate() {
                if targets
                    .iter()
                    .any(|t| matches!(t.action,Action::Choice(i) if i==index))
                {
                    continue;
                }
                let japanese = self
                    .engine
                    .japanese_choice(option.text_id)
                    .unwrap_or(&option.text);
                let suffix = option.level_suffix(&self.director.state.flags);
                let name = text::speech_languages(self.settings.text_mode)
                    .iter()
                    .map(|target| {
                        format!(
                            "{}{suffix}",
                            if *target == FontTarget::Japanese {
                                japanese
                            } else {
                                &option.text
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("，");
                targets.push(Target {
                    id: format!("choice/{index}"),
                    name,
                    rect: [0.; 4],
                    action: Action::Choice(index),
                });
            }
            return;
        }
        for (id, name, action) in self.reading_controls() {
            if !targets.iter().any(|t| t.id == id) {
                targets.push(Target {
                    id: id.into(),
                    name: self.accessibility_state_name(id, &action, name.into()),
                    rect: [0.; 4],
                    action,
                });
            }
        }
        if !self.hidden
            && let Some(date) = self.reading_date().filter(|date| !date.is_empty())
        {
            targets.push(Target {
                id: "play/date".into(),
                name: date.into(),
                rect: [0.; 4],
                action: Action::Ignore,
            });
        }
    }
    pub(crate) fn accessibility_panel(&self) -> Vec<crate::dualscreen::AccessibleNode> {
        if !cfg!(feature = "accessibility") {
            return vec![];
        }
        let a = &self.accessibility;
        let at = a
            .targets
            .iter()
            .position(|t| Some(&t.id) == a.focus.as_ref())
            .unwrap_or(0);
        a.targets
            .iter()
            .skip(at.saturating_sub(2))
            .take(6)
            .map(|t| crate::dualscreen::AccessibleNode {
                id: accessible_id(&t.id),
                text: t.name.clone(),
                focused: Some(&t.id) == a.focus.as_ref(),
            })
            .collect()
    }
    pub(super) fn accessibility_target_touch(
        &mut self,
        touch: crate::android_bridge::AccessibleTouch,
    ) {
        let phase = match touch.phase {
            0 => gesture::Phase::Start,
            1 => gesture::Phase::Move,
            2 => gesture::Phase::End,
            _ => gesture::Phase::Cancel,
        };
        let now = self.accessibility.now();
        if matches!(phase, gesture::Phase::Start) {
            self.accessibility.output.speech.note_input(now);
        }
        let actions = self
            .accessibility
            .gestures
            .update(touch.id, phase, touch.x, touch.y, now);
        for action in actions {
            if matches!(action, gesture::Action::Explore(..)) {
                let next = self
                    .accessibility
                    .targets
                    .iter()
                    .find(|t| accessible_id(&t.id) == touch.target)
                    .map(|t| t.id.clone());
                if next.is_some() && next != self.accessibility.focus {
                    self.accessibility.focus = next;
                    self.accessibility_announce();
                }
            } else {
                let signal = self.accessibility_gesture(action);
                if !matches!(signal, Signal::None) {
                    self.accessibility.pending_signal = Some(signal);
                }
            }
        }
    }
}
