//! Semantic focus for the game-owned accessibility interface. Geometry is only
//! used for exploration and highlighting; identity and order come from controls.
use super::*;
use clannad_remake::accessibility::{Output, gesture};
use std::collections::HashMap;
use winit::keyboard::{Key, NamedKey};
#[cfg(target_os = "android")]
mod android;
mod content;
mod layout;

pub(super) fn action_semantic(action: &Action) -> Option<(String, String)> {
    let (id, name) = match action {
        Action::Back => ("back".into(), "返回".into()),
        Action::Quit => ("quit".into(), "退出游戏".into()),
        Action::Continue => ("continue".into(), "继续上次阅读".into()),
        Action::Open(view) => (
            format!("open/{view:?}"),
            match view {
                View::Play => "继续阅读",
                View::Title => "返回标题",
                View::Save => "存档",
                View::Load => "读取存档",
                View::Settings => "环境设置",
                View::History => "历史记录",
                View::Timeline => "剧情时间线",
                View::Extras => "特别收录",
                View::MusicRoom => "音乐鉴赏",
                View::CgGallery => "CG鉴赏",
                View::Achievements => "成就",
                View::Credits => "制作人员",
                View::Fonts => "文本与字体",
                View::TitleConfirm => "返回标题",
                View::QuitConfirm => "退出游戏",
                View::Pause => "菜单",
                View::Continue => "续读目录",
                View::LegacyImport => "导入旧存档",
                View::Scenes => "开场场景",
                View::End => "章节结束",
            }
            .into(),
        ),
        Action::ArchiveDecide(yes) => (
            format!("confirm/{yes}"),
            if *yes { "确定" } else { "取消" }.into(),
        ),
        Action::ConfirmReset => ("confirm/true".into(), "确认重置".into()),
        Action::CancelReset => ("confirm/false".into(), "取消".into()),
        Action::ArchiveRead => ("archive/read".into(), "读取选中的存档".into()),
        Action::ArchiveMode(branch) => (
            format!("archive/mode/{branch}"),
            if *branch {
                "分支自动存档"
            } else {
                "普通存档"
            }
            .into(),
        ),
        Action::ArchivePage(page) => (format!("archive/page/{page}"), format!("第{}页", page + 1)),
        Action::Replay => ("replay".into(), "重听语音".into()),
        Action::Auto => ("auto".into(), "自动阅读".into()),
        Action::Fullscreen => ("fullscreen".into(), "全屏".into()),
        Action::HistoryLanguages => ("history/languages".into(), "字幕语言".into()),
        Action::CloseHistory => ("history/close".into(), "关闭历史记录".into()),
        Action::ResetSettings => ("settings/reset".into(), "恢复默认设置".into()),
        Action::ResetFonts => ("fonts/reset".into(), "重置字体".into()),
        Action::TextMode(mode) => (format!("text/mode/{mode:?}"), mode.label().into()),
        Action::HistoryLanguage(mode) => (format!("history/mode/{mode:?}"), mode.label().into()),
        Action::FontDropdown(target) => (format!("fonts/choose/{target:?}"), "选择字体".into()),
        Action::SelectFont(target, name) => (format!("fonts/{target:?}/{name}"), name.clone()),
        Action::FontSizeInput => ("fonts/size/input".into(), "输入字号".into()),
        Action::FontSearch => ("fonts/search".into(), "搜索字体".into()),
        Action::CloseFontColor => ("fonts/color/close".into(), "关闭颜色设置".into()),
        Action::ReviewSearch => ("review/search".into(), "搜索章节".into()),
        Action::ReviewClearSearch => ("review/clear".into(), "清除搜索".into()),
        Action::Save(slot) => (
            format!("save/{slot}"),
            if *slot == 0 {
                "快速存档".into()
            } else {
                format!("保存到存档{slot}")
            },
        ),
        Action::Load(slot) => (
            format!("load/{slot}"),
            if *slot == 0 {
                "读取快速存档".into()
            } else {
                format!("读取存档{slot}")
            },
        ),
        Action::FinishHistoryJump => ("history/finish".into(), "完成回溯".into()),
        Action::SettingsShortcut(index) => (
            format!("settings/shortcut/{index}"),
            crate::bindings::Shortcut::ALL.get(*index)?.title().into(),
        ),
        Action::Binding(action) => {
            use bindings::BindingAction as B;
            match action {
                B::Edit(group, slot) => (
                    format!("binding/{group:?}/{slot}"),
                    format!("{}，第{}个绑定", group.title(), slot + 1),
                ),
                B::Input(input) => (
                    format!("binding/input/{input}"),
                    crate::bindings::label(input).into(),
                ),
                B::Cancel => ("binding/cancel".into(), "取消绑定".into()),
                B::Remove => ("binding/remove".into(), "解除绑定".into()),
                B::Confirm => ("binding/confirm".into(), "确认修改绑定".into()),
            }
        }
        Action::Slider(target) => (
            format!("settings/slider/{target:?}"),
            Ui::accessibility_slider_name(*target),
        ),
        Action::ReviewPage(delta) => (
            format!("review/page/{delta}"),
            if *delta < 0 { "上一页" } else { "下一页" }.into(),
        ),
        Action::ReviewChapterPage(delta) => (
            format!("review/chapters/page/{delta}"),
            if *delta < 0 {
                "上一页章节"
            } else {
                "下一页章节"
            }
            .into(),
        ),
        Action::FontEditTarget(target) => (
            format!("fonts/target/{target:?}"),
            format!(
                "编辑{}字体",
                match target {
                    FontTarget::Game => "中文",
                    FontTarget::Japanese => "日文",
                    FontTarget::Ui => "界面",
                }
            ),
        ),
        Action::FontSizeReset(target) => (format!("fonts/reset/{target:?}"), "恢复默认字号".into()),
        Action::FontStyle(target, _) => (format!("fonts/style/{target:?}"), "切换字体粗细".into()),
        Action::FontShadow(target) => (format!("fonts/shadow/{target:?}"), "文字阴影".into()),
        Action::OpenFontColor(color) => (
            format!("fonts/color/{color:?}"),
            format!("设置{}", color.label()),
        ),
        Action::FontColorPreset(rgb) => (
            format!("fonts/preset/{rgb:?}"),
            format!("颜色，红{}，绿{}，蓝{}", rgb[0], rgb[1], rgb[2]),
        ),
        Action::FontScope(all) => (
            format!("fonts/scope/{all}"),
            if *all { "全部字体" } else { "推荐字体" }.into(),
        ),
        Action::FontDropdownScroll(delta) => (
            format!("fonts/scroll/{delta}"),
            if *delta < 0 {
                "上一页字体"
            } else {
                "下一页字体"
            }
            .into(),
        ),
        Action::VoicePreview(i) => (
            format!("voice/preview/{i}"),
            format!("试听{}", crate::audio::VOICE_CHARACTERS.get(*i)?.name),
        ),
        Action::SelectVoice(i) => (
            format!("voice/select/{i}"),
            crate::audio::VOICE_CHARACTERS.get(*i)?.name.into(),
        ),
        Action::RequestReset(scope) => (format!("settings/reset/{scope:?}"), "恢复默认设置".into()),
        Action::ReturnFromSettings => ("settings/return".into(), "返回剧情".into()),
        _ => return None,
    };
    Some((id, name))
}

#[derive(Clone)]
pub(super) struct Target {
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub action: Action,
}
#[derive(Clone)]
pub(super) struct ChoiceGroup {
    pub id: String,
    pub heading: String,
    pub rect: Rect,
    pub selected: usize,
    pub choices: Vec<(String, Action)>,
    pub activate: Action,
}
pub(super) struct State {
    explored: Option<String>,
    pub(super) body_rect: Option<Rect>,
    pub output: Output,
    origin: Instant,
    scope: String,
    targets: Vec<Target>,
    focus: Option<String>,
    pending_focus: Option<String>,
    saved: HashMap<String, String>,
    pub shift: bool,
    body_read: bool,
    page_notice: String,
    notice_pending: bool,
    play_tools_requested: bool,
    regions: HashMap<u8, String>,
    region_notice: bool,
    focus_notice: bool,
    live_announced: String,
    native_screen: bool,
    native_key: Option<(String, String)>,
    native_hint: String,
    live_status: String,
    activation_feedback: bool,
    pending_controls: Vec<String>,
    pending_notification: Option<String>,
    touch_target: Option<String>,
    pub(super) disabled: std::collections::HashSet<String>,
    line_changed: bool,
    suspended: bool,
    external_suspended: bool,
    pub gestures: gesture::Gestures,
    clipboard: clannad_remake::accessibility::clipboard::Clipboard,
    vibration: Option<u32>,
    content_epoch: u64,
    content_seen: std::collections::HashSet<String>,
    content_clock: Option<u64>,
    pending_signal: Option<Signal>,
    refreshing: bool,
    retain_next_scope_notice: bool,
    pub choice_groups: Vec<ChoiceGroup>,
    reported_play_state: (bool, bool),
}
impl Default for State {
    fn default() -> Self {
        Self {
            explored: None,
            body_rect: None,
            output: if cfg!(test) {
                Output::silent()
            } else {
                Output::default()
            },
            origin: Instant::now(),
            scope: String::new(),
            targets: vec![],
            focus: None,
            pending_focus: None,
            saved: HashMap::new(),
            shift: false,
            body_read: false,
            page_notice: String::new(),
            notice_pending: false,
            play_tools_requested: false,
            regions: HashMap::new(),
            region_notice: false,
            focus_notice: false,
            live_announced: String::new(),
            native_screen: false,
            native_key: None,
            native_hint: String::new(),
            live_status: String::new(),
            activation_feedback: false,
            pending_controls: Vec::new(),
            pending_notification: None,
            touch_target: None,
            disabled: Default::default(),
            line_changed: true,
            suspended: false,
            external_suspended: false,
            gestures: Default::default(),
            clipboard: Default::default(),
            content_epoch: 0,
            content_seen: Default::default(),
            content_clock: None,
            vibration: None,
            pending_signal: None,
            refreshing: false,
            retain_next_scope_notice: false,
            choice_groups: Vec::new(),
            reported_play_state: (false, false),
        }
    }
}
impl State {
    pub(super) fn targets(&self) -> &[Target] {
        &self.targets
    }

    #[cfg(test)]
    pub(super) fn is_suspended(&self) -> bool {
        self.suspended
    }
    pub(super) fn navigation_focus(&self) -> Option<&str> {
        self.pending_focus.as_deref().or(self.focus.as_deref())
    }

    fn now(&self) -> u64 {
        self.origin.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
    fn current(&self) -> Option<&Target> {
        self.targets
            .iter()
            .find(|t| Some(&t.id) == self.focus.as_ref())
    }
    fn answer(&mut self, text: String) {
        if cfg!(feature = "accessibility") && !self.suspended && !self.refreshing {
            // This entry is reserved for an explicit focus/control/body
            // announcement. It interrupts ordinary automatic status output;
            // subtitles remain protected by Speech::answer's caption lane.
            self.output.answer(text, self.now());
        }
    }
}

#[cfg(all(test, feature = "accessibility"))]
mod tests {
    #[test]
    fn accessibility_modal_notice_keeps_static_text_and_excludes_owned_control_captions() {
        let (mut ui, path) = temporary_ui("a11y-modal-caption-notice");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.frame();
        ui.buttons.clear();
        ui.panel.sliders.clear();
        ui.accessibility.choice_groups.clear();
        let mut frame = Frame::default();
        frame.begin_modal();
        frame.text("panel_heading", "操作确认", [20., 20., 400., 30.], 20., [255; 4]);
        // This unowned description intentionally contains the active caption's
        // word. It is real static content, not another instance of that widget.
        frame.text("modal_static_detail", "这里的标准只是说明文字。", [20., 60., 500., 30.], 18., [255; 4]);
        let expected = frame.text.iter().map(|text|
            clannad_remake::accessibility::speech::clean(&text.value)).collect::<Vec<_>>().join("，");
        for (id, caption_id, caption, rect, action, enabled) in [
            ("confirm/true", "owned_active", "标准", [20., 110., 140., 30.], Action::SettingsTab(0), true),
            ("confirm/disabled", "owned_disabled", "缺少组件", [180., 110., 140., 30.], Action::Ignore, false),
            ("confirm/false", "owned_cancel", "取消", [340., 110., 140., 30.], Action::CancelReset, true),
        ] {
            frame.text(caption_id, caption, rect, 18., [255; 4]);
            let mut button = Button::captioned(id, rect, action, frame.text.last_mut().unwrap());
            button.enabled = enabled;
            ui.buttons.push(button);
        }
        ui.accessibility_frame(&mut frame);
        assert_eq!(ui.accessibility.page_notice, expected);
        assert!(ui.accessibility.disabled.contains("confirm/disabled"));
        assert!(ui.accessibility.targets.iter().find(|target|
            target.id == "confirm/true").unwrap().name.ends_with("已选中"));
        assert!(ui.accessibility.targets.iter().find(|target|
            target.id == "confirm/disabled").unwrap().name.contains("不可用"));
        assert!(!ui.accessibility.targets.iter().any(|target|
            target.id == "screen/text/modal_static_detail"));
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn accessibility_scope_requests_do_not_reuse_old_controls_or_override_safe_dialog_focus() {
        let (mut ui, path) = temporary_ui("a11y-scope-request-ownership");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.frame();
        let first_tab_controls: Vec<String> = ui.accessibility.targets().iter()
            .filter(|target| matches!(target.action, Action::SettingsTab(_)))
            .map(|target| target.id.clone()).collect();

        // Record the real destination default without a pending request. A
        // reused return button can itself be that default, so it cannot prove
        // whether a stale request was accepted or discarded.
        ui.perform(Action::SettingsTab(1));
        ui.frame();
        let baseline = ui.accessibility.navigation_focus()
            .expect("settings destination has no default focus").to_owned();
        let shared = ui.accessibility.targets().iter()
            .find(|target| matches!(target.action, Action::SettingsTab(_))
                && target.id != baseline
                && first_tab_controls.contains(&target.id))
            .expect("settings tabs have no shared non-default tab control").id.clone();

        ui.perform(Action::SettingsTab(0));
        ui.frame();
        ui.accessibility_request_focus(shared.clone());
        ui.perform(Action::SettingsTab(1));
        ui.frame();
        assert!(ui.accessibility.targets().iter().any(|target| target.id == shared));
        assert_eq!(ui.accessibility.navigation_focus(), Some(baseline.as_str()),
            "a pending request from the old tab changed the destination default");
        assert!(ui.accessibility.pending_focus.is_none());
        ui.perform(Action::RequestReset(settings_input::ResetScope::All));
        ui.accessibility_request_focus("confirm/true".into());
        ui.frame();
        assert_eq!(ui.accessibility.navigation_focus(), Some("confirm/false"));
        assert!(ui.accessibility.pending_focus.is_none());
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.panel.reset.is_none(), "safe confirmation action did not cancel");
        std::fs::remove_dir_all(path).unwrap();
    }


    #[test]
    fn accessibility_resource_setup_owns_feedback_while_story_input_is_suspended() {
        let (mut ui, path) = temporary_ui("a11y-setup-feedback-owner");
        ui.accessibility_suspend(true);
        for (kind, duration) in [(0, 10), (1, 50), (2, 10), (3, 20)] {
            ui.accessibility_setup_feedback(kind, true);
            assert_eq!(
                ui.take_accessibility_vibration(),
                cfg!(target_os = "horizon").then_some(duration)
            );
            ui.accessibility_feedback(kind);
            assert!(ui.take_accessibility_vibration().is_none());
        }
        ui.accessibility_setup_feedback(2, false);
        assert!(ui.take_accessibility_vibration().is_none());
        assert!(ui.accessibility_input_blocked());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn accessibility_history_language_modal_never_reintroduces_background_rows() {
        let (mut ui, path) = temporary_ui("a11y-language-modal-regression");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::History));
        ui.frame();
        ui.perform(Action::HistoryLanguages);
        for _ in 0..8 {
            let frame = ui.frame();
            assert!(frame.accessible_modal_start.is_some());
            assert!(!ui.accessibility.targets.iter().any(|target| matches!(
                target.action,
                Action::HistoryRead(_)
                    | Action::HistoryVoice(_)
                    | Action::HistoryJump(_)
                    | Action::FavoriteLine(_)
            )));
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        }
        ui.perform(Action::HistoryLanguages);
        ui.frame();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| matches!(target.action, Action::HistoryRead(_)))
        );
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn accessibility_modal_boundary_survives_an_outgoing_menu_surface() {
        let (mut ui, path) = temporary_ui("a11y-modal-menu-boundary");
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Pause));
        ui.menu.tick(500, true);
        ui.frame();
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(3));
        ui.menu.tick(20, true);
        ui.perform(Action::RequestReset(settings_input::ResetScope::Page(3)));
        let mut saw_modal = false;
        let mut saw_outgoing = false;
        for _ in 0..20 {
            ui.menu.tick(50, true);
            let frame = ui.frame();
            saw_outgoing |= frame
                .text
                .iter()
                .any(|text| text.id.starts_with("menu_outgoing_"));
            assert!(
                !ui.accessibility
                    .targets
                    .iter()
                    .any(|target| target.id.contains("menu_outgoing_"))
            );
            assert_eq!(
                frame.accessible_modal_start,
                frame.text.iter().position(|text| text.id == "reset_heading"),
                "modal ownership must track the current text even during transitions"
            );
            if !ui.menu.pointer_ready() {
                assert!(ui.accessibility.targets.is_empty());
                continue;
            }
            let start = frame
                .accessible_modal_start
                .expect("modal boundary was lost in menu cache");
            saw_modal = true;
            assert_eq!(frame.text[start].id, "reset_heading");
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .all(|target| target.id.starts_with("confirm/"))
            );
            assert_eq!(ui.accessibility.focus.as_deref(), Some("confirm/false"));
        }
        assert!(saw_modal && saw_outgoing);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn accessibility_voice_wait_switch_reads_once_in_both_modes() {
        for wait in [true, false] {
            let (mut ui, path) = temporary_ui(if wait {
                "a11y-wait-on"
            } else {
                "a11y-wait-off"
            });
            ui.settings.no_window_animation = true;
            ui.settings.accessibility_wait_for_voice = wait;
            ui.perform(Action::Jump("hill.question".into()));
            let cues = ui.director.tick(2000);
            ui.apply_cues(cues);
            ui.menu.tick(2000, false);
            ui.audio.test_voice_playback("active-voice", true);
            let body = ui.accessibility_body().unwrap();
            ui.accessibility.output.clear();
            ui.accessibility.output.take_recorded();
            ui.frame();
            let during = spoken(&mut ui);
            assert_eq!(
                during.iter().filter(|text| text.contains(&body)).count(),
                usize::from(!wait)
            );
            ui.audio.test_voice_playback("active-voice", false);
            ui.accessibility_tick();
            let after = spoken(&mut ui);
            assert_eq!(
                after.iter().filter(|text| text.contains(&body)).count(),
                usize::from(wait)
            );
            ui.frame();
            ui.accessibility_tick();
            assert!(!spoken(&mut ui).iter().any(|text| text.contains(&body)));
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn accessibility_enabling_auto_from_its_button_returns_to_body_and_advances() {
        let (mut ui, path) = temporary_ui("a11y-auto-button-regression");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        ui.settings.auto_speed = 2;
        ui.reveal_all = true;
        ui.frame();
        ui.accessibility_focus("auto");
        let previous = ui.engine.node().id.clone();
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.automatic);
        assert_eq!(ui.accessibility.focus.as_deref(), Some("play/body"));
        spoken(&mut ui);
        ui.accessibility_tick();
        assert!(ui.accessibility.body_read);
        assert!(!ui.accessibility_auto_ready());
        spoken(&mut ui);
        assert!(ui.accessibility_auto_ready());
        ui.last_tick = Instant::now() - std::time::Duration::from_millis(200);
        ui.line_completed_ms = Some(ui.director.now_ms.saturating_sub(200));
        ui.update();
        assert_ne!(ui.engine.node().id, previous);
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn accessibility_each_page_submits_its_current_focus_text_to_the_speech_channel() {
        let (mut ui, path) = temporary_ui("a11y-page-speech-output");
        ui.settings.no_window_animation = true;
        for view in [
            View::Title,
            View::Play,
            View::Pause,
            View::Save,
            View::Load,
            View::Settings,
            View::Fonts,
            View::Extras,
            View::Continue,
            View::CgGallery,
            View::MusicRoom,
            View::Achievements,
            View::Credits,
            View::LegacyImport,
            View::History,
            View::Timeline,
            View::Scenes,
            View::End,
            View::QuitConfirm,
            View::TitleConfirm,
        ] {
            ui.perform(Action::Jump("hill.question".into()));
            ui.perform(Action::Open(view));
            ui.title.finish();
            if matches!(view, View::Save | View::Load) {
                ui.wait_for_archive_preview();
            }
            ui.update();
            let frame = ui.frame();
            if view != View::Play {
                assert_visible_words_reachable(&ui, &frame);
            }
            let ids: Vec<_> = ui
                .accessibility
                .targets
                .iter()
                .filter(|target| target.id != "play/body") // Voice-gated body has its own test.
                .map(|target| target.id.clone())
                .collect();
            for id in ids {
                ui.accessibility.output.clear();
                ui.accessibility.output.take_recorded();
                ui.accessibility_select(id.clone(), true);
                let expected = ui
                    .accessibility
                    .current()
                    .expect("focus disappeared")
                    .name
                    .clone();
                let output = spoken(&mut ui);
                let expected = clannad_remake::accessibility::speech::clean(&expected);
                assert!(
                    output.iter().any(|text| text.contains(&expected)),
                    "focus text never reached speech on {view:?}/{id}: expected {expected:?}, output {output:?}"
                );
                println!("SPEECH {view:?}/{id}: {output:?}");
            }
        }
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn accessibility_hd_quality_uses_rendered_labels_and_owns_the_modal() {
        use super::super::hd_row::Tier;
        for (case, tier) in [Tier::Double, Tier::Quad, Tier::Mixed].into_iter().enumerate() {
            for enabled in [false, true] {
                let (mut ui, path) = temporary_ui(&format!("a11y-hd-quality-{case}-{enabled}"));
                ui.settings.no_window_animation = true;
                ui.perform(Action::Open(View::Settings));
                ui.perform(Action::SettingsTab(0));
                ui.settings.original_art = false;
                ui.settings.hd_art = enabled;
                ui.buttons.clear();
                let mut entry = Frame::default();
                entry.text("hd_art_label", "素材清晰度", [195., 248., 160., 28.], 17.5, [255; 4]);
                ui.draw_hd_entry(&mut entry, 240., tier);
                ui.accessibility_frame(&mut entry);
                assert_visible_words_reachable(&ui, &entry);
                let target = ui.accessibility.targets().iter().find(|target| target.id == "hd/open").unwrap();
                assert_eq!(target.name, format!("素材清晰度，{}", if enabled { tier.label() } else { "标准" }));
                assert!(!ui.accessibility.targets().iter().any(|target| {
                    matches!(target.id.as_str(), "screen/text/hd_art_label" | "screen/text/hd_quality")
                }));

                ui.accessibility.output.take_recorded();
                ui.panel.hd_quality = Some(tier);
                let frame = ui.frame();
                assert!(frame.accessible_modal_start.is_some());
                assert!(ui.accessibility.scope.ends_with("/hd-quality/confirm"));
                assert_visible_words_reachable(&ui, &frame);
                let notice = ["panel_heading", "confirm_detail"].into_iter().map(|id| {
                    let text = frame.text.iter().find(|text| text.id == id).unwrap();
                    assert!(text.accessible_owner.is_none(), "static context became a control caption");
                    clannad_remake::accessibility::speech::clean(&text.value)
                }).collect::<Vec<_>>().join("，");
                assert_eq!(ui.accessibility.page_notice, notice, "quality captions repeated in the automatic context");
                let current_name = ui.accessibility.current().unwrap().name.clone();
                assert_eq!(spoken(&mut ui), vec![clannad_remake::accessibility::speech::clean(&format!("{notice}，{current_name}"))]);
                ui.frame();
                assert!(spoken(&mut ui).is_empty(), "an unchanged modal repeated its context or caption");
                for (caption_id, owner) in [("confirm_cancel", "confirm/false"), ("confirm_accept", "confirm/true")] {
                    let caption = frame.text.iter().find(|text| text.id == caption_id).unwrap();
                    assert_eq!(caption.accessible_owner.as_deref(), Some(owner));
                }
                let current = if enabled { "confirm/true" } else { "confirm/false" };
                assert_eq!(ui.accessibility.navigation_focus(), Some(current));
                let choices = ui.accessibility.targets().iter().filter_map(|target| {
                    if let Action::SetHd(value) = target.action { Some((value, target.name.clone())) } else { None }
                }).collect::<Vec<_>>();
                assert_eq!(choices.len(), 2, "the modal filter must keep both drawn quality choices");
                for (value, name) in choices {
                    assert!(name.starts_with(if value { tier.label() } else { "标准" }));
                    assert!(name.ends_with(if value == enabled { "，已选中" } else { "，未选中" }));
                }
                assert!(ui.accessibility.targets().iter().all(|target| {
                    target.id.starts_with("confirm/") || matches!(target.action, Action::Ignore)
                }));
                ui.perform(Action::FontSizeInput);
                assert!(!ui.native_window_active(), "a hidden input opened behind quality selection");
                assert!(ui.panel.hd_quality.is_some());
                ui.accessibility.output.take_recorded();
                let toward_other = if enabled { NamedKey::ArrowLeft } else { NamedKey::ArrowRight };
                ui.key_pressed(&Key::Named(toward_other));
                assert_eq!(ui.accessibility.navigation_focus(), Some(if enabled { "confirm/false" } else { "confirm/true" }));
                assert_eq!(ui.settings.hd_art, enabled, "navigation must not activate a quality choice");
                let other_name = ui.accessibility.current().unwrap().name.clone();
                assert_eq!(spoken(&mut ui), vec![clannad_remake::accessibility::speech::clean(&other_name)]);
                ui.frame();
                assert!(spoken(&mut ui).is_empty(), "navigation repeated modal context on the next frame");
                ui.key_pressed(&Key::Named(if enabled { NamedKey::ArrowRight } else { NamedKey::ArrowLeft }));
                assert_eq!(ui.accessibility.navigation_focus(), Some(current));
                assert_eq!(spoken(&mut ui), vec![clannad_remake::accessibility::speech::clean(&current_name)]);
                // Without a real installed HD pack, only test the existing choice;
                // do not pretend that switching quality succeeded.
                ui.key_pressed(&Key::Named(NamedKey::Enter));
                assert!(!ui.panel.overlay_open());
                assert_eq!(ui.settings.hd_art, enabled);
                assert_eq!(ui.view, View::Settings);
                std::fs::remove_dir_all(path).ok();
            }
        }
    }

    use super::super::tests::temporary_ui;
    use super::*;
    fn assert_visible_words_reachable(ui: &Ui, frame: &Frame) {
        let words = |value: &str| {
            value
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .collect::<String>()
        };
        let [left, top, width, height] = [0., 0., 1280., 720.];
        for text in frame
            .text
            .iter()
            .skip(frame.accessible_modal_start.unwrap_or(0))
        {
            if text.id.starts_with("menu_outgoing_") {
                continue;
            }
            if ui.view == View::Timeline && text.id.starts_with("timeline/tree/") {
                continue;
            }
            let [x, y, w, h] = text.rect;
            if text.color[3] == 0
                || w <= 0.
                || h <= 0.
                || x + w <= left
                || y + h <= top
                || x >= left + width
                || y >= top + height
                || text.clip.is_some_and(|[cx, cy, cw, ch]| {
                    x + w <= cx || x >= cx + cw || y + h <= cy || y >= cy + ch
                })
            {
                continue;
            }
            let value = words(&text.value);
            if value.is_empty() {
                continue;
            }
            let adjustable_option = ui
                .accessibility
                .choice_groups
                .iter()
                .any(|group| group.choices.iter().any(|(label, _)| words(label) == value));
            assert!(
                adjustable_option
                    || words(&ui.accessibility.page_notice).contains(&value)
                    || ui
                        .accessibility
                        .targets
                        .iter()
                        .any(|target| words(&target.name).contains(&value)),
                "visible text has no reachable speech on {:?}: {} {:?}",
                ui.view,
                text.id,
                text.value
            );
        }
    }
    #[test]
    fn accessibility_related_captions_fields_and_calendar_dates_have_one_meaningful_stop() {
        let (mut ui, path) = temporary_ui("a11y-caption-ownership");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Extras));
        ui.frame();
        assert!(!ui.accessibility.targets.iter().any(
            |t| t.id.starts_with("screen/text/extras.en") || t.id == "screen/text/extras.back"
        ));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .find(|t| t.id == "extras/0")
                .unwrap()
                .name
                .contains("Music Room")
        );
        ui.perform(Action::Open(View::LegacyImport));
        ui.accessibility_test_focus_action(|action| {
            matches!(action, Action::LegacyImport(legacy_import::Control::Import))
        });
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        ui.frame();
        assert!(!ui.accessibility.targets.iter().any(|t| matches!(
            t.id.as_str(),
            "screen/text/import.source" | "screen/text/import.path"
        )));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .find(|t| t.id == "import/source")
                .unwrap()
                .name
                .contains("输入或粘贴")
        );
        ui.perform(Action::Open(View::Continue));
        ui.frame();
        for target in ui
            .accessibility
            .targets
            .iter()
            .filter(|t| t.id.starts_with("review/group/"))
        {
            assert!(
                !target
                    .name
                    .split('，')
                    .next()
                    .unwrap()
                    .chars()
                    .all(|ch| ch.is_ascii_digit())
            );
        }
        assert!(
            !ui.accessibility
                .targets
                .iter()
                .any(|t| t.id.starts_with("screen/text/review_weekday"))
        );
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(5));
        ui.frame();
        for (index, label) in ["粗体", "描边", "阴影"].iter().enumerate() {
            let field = ui
                .accessibility
                .targets
                .iter()
                .find(|t| t.id == format!("settings/choice/font_effect{index}"))
                .unwrap();
            assert!(
                field.name.starts_with(label),
                "incorrect inline caption: {}",
                field.name
            );
            assert!(field.name.contains("开启") || field.name.contains("关闭"));
        }
        ui.perform(Action::OpenFontColor(crate::fonts::FontColor::Text));
        ui.frame();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .all(|t| !t.id.starts_with("settings/tab/")
                    && !t.id.starts_with("screen/text/font_"))
        );
        assert!(!ui.accessibility.targets.iter().any(|t| matches!(
            t.id.as_str(),
            "screen/text/color_channel0"
                | "screen/text/color_channel1"
                | "screen/text/color_channel2"
        )));
        ui.perform(Action::CloseFontColor);
        ui.perform(Action::Open(View::Achievements));
        let frame = ui.frame();
        assert!(
            !ui.accessibility
                .targets
                .iter()
                .any(|t| t.id.starts_with("screen/text/ach.row."))
        );
        let first_row = ui
            .accessibility
            .targets
            .iter()
            .position(|t| {
                matches!(
                    t.action,
                    Action::Achievement(achievements::Control::Pick(_))
                )
            })
            .unwrap();
        for (index, target) in ui
            .accessibility
            .targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id.starts_with("ach.filter."))
        {
            assert!(index < first_row, "filter {} must precede rows", target.id);
        }
        for text in frame
            .text
            .iter()
            .filter(|t| t.id.starts_with("ach.row.") && t.id.ends_with(".caption"))
        {
            let target = ui
                .accessibility
                .targets
                .iter()
                .find(|t| layout::owns_text(t, text))
                .unwrap();
            assert!(
                target
                    .name
                    .contains(&clannad_remake::accessibility::speech::clean(&text.value))
            );
            assert!(contains(
                target.rect,
                (
                    text.rect[0] + text.rect[2] * 0.5,
                    text.rect[1] + text.rect[3] * 0.5
                )
            ));
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_page_audit_has_no_blank_or_duplicate_stops() {
        let (mut ui, path) = temporary_ui("a11y-page-order-audit");
        ui.settings.no_window_animation = true;
        for view in [
            View::Title,
            View::Play,
            View::Pause,
            View::Save,
            View::Load,
            View::Settings,
            View::Fonts,
            View::Extras,
            View::Continue,
            View::CgGallery,
            View::MusicRoom,
            View::Achievements,
            View::Credits,
            View::LegacyImport,
            View::History,
            View::Timeline,
            View::Scenes,
            View::End,
            View::QuitConfirm,
            View::TitleConfirm,
        ] {
            ui.perform(Action::Jump("hill.question".into()));
            ui.perform(Action::Open(view));
            if matches!(view, View::Save | View::Load) {
                ui.wait_for_archive_preview();
            }
            if view == View::Title {
                ui.title.finish();
            }
            ui.update();
            let frame = ui.frame();
            if !matches!(view, View::Play | View::Timeline) {
                assert_visible_words_reachable(&ui, &frame);
            }
            if view != View::Play {
                assert!(
                    !ui.accessibility.targets.is_empty(),
                    "page has no focus targets: {view:?}"
                );
            }
            let mut ids = std::collections::HashSet::new();
            for target in &ui.accessibility.targets {
                assert!(
                    ids.insert(target.id.clone()),
                    "duplicate on {view:?}: {}",
                    target.id
                );
                assert!(
                    target.name.chars().any(char::is_alphanumeric),
                    "blank on {view:?}: {}",
                    target.id
                );
                println!(
                    "FOCUS {view:?} {} {:?} {}",
                    target.id, target.rect, target.name
                );
            }
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_save_grid_and_settings_labels_follow_the_same_visible_widgets() {
        let (mut ui, path) = temporary_ui("a11y-save-and-field-labels");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Save));
        ui.wait_for_archive_preview();
        ui.frame();
        ui.accessibility_focus("archive/slot/1");
        for slot in 2..=8 {
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
            assert_eq!(
                ui.accessibility.focus.as_deref(),
                Some(format!("archive/slot/{slot}").as_str())
            );
        }
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("archive_back"));
        for tab in 0..6 {
            ui.perform(Action::Open(View::Settings));
            ui.perform(Action::SettingsTab(tab));
            let frame = ui.frame();
            assert_visible_words_reachable(&ui, &frame);
            for text in frame.text.iter().filter(|text| text.id.ends_with("_label")) {
                let owners = ui
                    .accessibility
                    .targets
                    .iter()
                    .filter(|target| {
                        !target.id.starts_with("screen/text/") && layout::owns_text(target, text)
                    })
                    .count();
                if owners == 1 && !text.id.starts_with("font_preview_") {
                    assert!(
                        !ui.accessibility
                            .targets
                            .iter()
                            .any(|target| target.id == format!("screen/text/{}", text.id)),
                        "label duplicated on tab {tab}: {}",
                        text.id
                    );
                }
            }
            if tab == 5 {
                let size = ui
                    .accessibility
                    .targets
                    .iter()
                    .find(|target| {
                        matches!(
                            target.action,
                            Action::Slider(settings_input::SliderTarget::FontSize(_))
                        )
                    })
                    .unwrap();
                assert!(size.name.contains("中文字号"));
                assert!(
                    !ui.accessibility
                        .targets
                        .iter()
                        .any(|target| target.id == "screen/text/font_size_label")
                );
                assert!(
                    ui.accessibility
                        .targets
                        .iter()
                        .find(|target| target.id == "fonts/size/input")
                        .unwrap()
                        .name
                        .contains("输入中文字号")
                );
            }
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_graph_focus_only_opens_details_and_keeps_story_unchanged() {
        let (mut ui, path) = temporary_ui("a11y-graph-contents");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Timeline));
        ui.perform(Action::Timeline(timeline::Control::Locate));
        ui.frame();
        let before = ui.director.snapshot();
        let id = ui
            .accessibility
            .targets
            .iter()
            .find(|target| {
                target.id.starts_with("timeline/graph/")
                    && matches!(
                        target.action,
                        Action::Timeline(timeline::Control::AccessibleDetails(_))
                    )
            })
            .expect("visible graph scene must have semantic focus")
            .id
            .clone();
        ui.accessibility_select(id, true);
        assert_eq!(ui.director.snapshot(), before);
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.timeline.accessible_details_open());
        assert_eq!(
            Ui::accessibility_timeline_region(ui.accessibility.focus.as_deref().unwrap()),
            2
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_archive_cards_are_single_stops_in_visual_order_and_footer_is_reachable() {
        let (mut ui, path) = temporary_ui("a11y-archive-reading-order");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.save(1);
        // The short save notification is a separate visible item. This case
        // verifies the persistent album controls after that notice has gone.
        ui.toast = None;
        ui.perform(Action::Open(View::Load));
        ui.wait_for_archive_preview();
        let frame = ui.frame();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .all(|target| !target.name.trim().is_empty())
        );
        assert!(
            !ui.accessibility
                .targets
                .iter()
                .any(|target| target.id.starts_with("screen/text/slot_"))
        );
        assert_eq!(
            ui.accessibility
                .targets
                .iter()
                .filter(|t| t.id.starts_with("archive/slot/"))
                .count(),
            8
        );
        for text in frame.text.iter().filter(|text| {
            text.id.starts_with("slot_1_") && text.value.chars().any(char::is_alphanumeric)
        }) {
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .find(|t| t.id == "archive/slot/1")
                    .unwrap()
                    .name
                    .contains(&clannad_remake::accessibility::speech::clean(&text.value)),
                "missing {} {:?}",
                text.id,
                text.value
            );
        }
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|t| t.id == "archive/page/0" && t.name.contains("已选中"))
        );
        ui.accessibility_focus("archive/slot/1");
        for slot in 2..=8 {
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
            assert_eq!(
                ui.accessibility.focus.as_deref(),
                Some(format!("archive/slot/{slot}").as_str())
            );
        }
        assert!(ui.accessibility.current().unwrap().name.contains("不可用"));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::Load);
        assert!(!ui.archive.confirming());
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("archive_back"));
        ui.accessibility_focus("archive/slot/1");
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("archive/slot/2"));
        ui.key_pressed(&Key::Named(NamedKey::ArrowLeft));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("archive/slot/1"));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.archive.confirming());
        assert_eq!(ui.accessibility.focus.as_deref(), Some("confirm/false"));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_fixed_timeline_entrances_work_at_every_height_and_empty_details_answer() {
        let (mut ui, path) = temporary_ui("a11y-three-fixed-entrances");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        let before = ui.director.snapshot();
        for bounds in [[0., 0., 1280., 720.]] {
            ui.frame();
            for y in [
                bounds[1] + 10.,
                bounds[1] + bounds[3] * 0.5,
                bounds[1] + bounds[3] - 10.,
            ] {
                for region in 0..3 {
                    let x = bounds[0] + bounds[2] * (region as f32 + 0.5) / 3.;
                    ui.accessibility_gesture(gesture::Action::Explore(x, y));
                    assert_eq!(
                        Ui::accessibility_timeline_region(&ui.accessibility.current().unwrap().id),
                        region
                    );
                }
            }
        }
        assert_eq!(
            ui.accessibility.focus.as_deref(),
            Some("timeline/details/empty")
        );
        assert!(
            spoken(&mut ui)
                .iter()
                .any(|text| text.contains("当前没有打开"))
        );
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_blank_metadata_is_not_a_focus_stop() {
        let (mut ui, path) = temporary_ui("a11y-blank-metadata");
        ui.view = View::Extras;
        ui.buttons = vec![Button::named(
            "blank",
            "　\n",
            [100., 100., 50., 40.],
            Action::Ignore,
        )];
        ui.accessibility_frame(&mut Frame::default());
        assert!(ui.accessibility.targets.is_empty());
        assert!(ui.accessibility.focus.is_none());
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_gallery_popups_only_read_their_own_options_and_selection() {
        let (mut ui, path) = temporary_ui("a11y-gallery-popups");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::CgGallery));
        ui.perform(Action::Gallery(cg_gallery::Control::Choose(
            cg_gallery::Picker::Scope,
            true,
        )));
        ui.frame();
        for picker in [
            cg_gallery::Picker::Scope,
            cg_gallery::Picker::Version,
            cg_gallery::Picker::Person,
        ] {
            ui.perform(Action::Gallery(cg_gallery::Control::Open(picker)));
            ui.frame();
            assert!(ui.accessibility.scope.ends_with("/picker"));
            assert!(!ui.accessibility.targets.is_empty());
            assert!(
                ui.accessibility.targets.iter().all(|target| {
                    matches!(
                        target.action,
                        Action::Gallery(
                            cg_gallery::Control::Choose(..) | cg_gallery::Control::Person(_)
                        )
                    )
                }),
                "background album content leaked into {picker:?}: {:?}",
                ui.accessibility
                    .targets
                    .iter()
                    .map(|t| &t.id)
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                ui.accessibility
                    .targets
                    .iter()
                    .filter(|target| { target.name.contains("已选中") })
                    .count(),
                1
            );
            ui.perform(Action::Gallery(cg_gallery::Control::Dismiss));
            ui.frame();
            assert!(!ui.accessibility.scope.ends_with("/picker"));
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_regions_keep_toolbar_and_detail_controls_in_visual_order() {
        let (mut ui, path) = temporary_ui("a11y-timeline-complete-regions");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Timeline));
        ui.perform(Action::Timeline(timeline::Control::Locate));
        ui.frame();
        let scene = ui
            .accessibility
            .targets
            .iter()
            .find_map(|target| match target.action {
                Action::Timeline(timeline::Control::AccessibleDetails(index)) => Some(index),
                _ => None,
            })
            .expect("visible graph scene");
        ui.perform(Action::Timeline(timeline::Control::AccessibleDetails(
            scene,
        )));
        ui.frame();
        let before = ui.director.snapshot();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "timeline/graph/status")
        );
        assert!(!ui.accessibility.targets.iter().any(|target| matches!(
            target.id.as_str(),
            "screen/text/tl-count" | "screen/text/tl-node-word" | "screen/text/tl-visited"
        )));
        // Every actual named control has one stop, including top-level toolbar,
        // disabled zoom/page controls and the complete detail action row.
        for button in &ui.buttons {
            if let Some((id, _)) = &button.semantic {
                assert_eq!(
                    ui.accessibility
                        .targets
                        .iter()
                        .filter(|t| &t.id == id)
                        .count(),
                    1,
                    "drawn timeline control missing or duplicated: {id}"
                );
            }
        }
        let index = |id: &str| {
            ui.accessibility
                .targets
                .iter()
                .position(|t| t.id == id)
                .unwrap_or_else(|| panic!("missing {id}"))
        };
        let toolbar = [
            "timeline/search",
            "tl-unfinished",
            "tl-favorites",
            "timeline/shield",
            "timeline/back",
        ];
        for pair in toolbar.windows(2) {
            assert!(index(pair[0]) < index(pair[1]), "toolbar order: {pair:?}");
        }
        for pair in ["minus", "scale", "plus", "fit", "locate"].windows(2) {
            assert!(
                index(pair[0]) < index(pair[1]),
                "graph tools order: {pair:?}"
            );
        }
        let detail_actions: Vec<_> = [
            "timeline/details/voice",
            "timeline/details/favorite",
            "timeline/details/read",
            "timeline/details/close",
        ]
        .into_iter()
        .filter(|id| ui.accessibility.targets.iter().any(|t| t.id == *id))
        .collect();
        for pair in detail_actions.windows(2) {
            assert!(
                index(pair[0]) < index(pair[1]),
                "detail action order: {pair:?}"
            );
        }
        ui.accessibility_select("timeline/tree".into(), true);
        ui.key_pressed(&Key::Named(NamedKey::Home));
        let mut visited = std::collections::HashSet::new();
        for _ in 0..ui.accessibility.targets.len() + 1 {
            ui.accessibility_gesture(gesture::Action::Up);
            if let Some(id) = &ui.accessibility.focus {
                assert_eq!(Ui::accessibility_timeline_region(id), 0);
                if !visited.insert(id.clone()) {
                    break;
                }
            }
        }
        for id in toolbar {
            assert!(visited.contains(id), "tree trapped navigation before {id}");
        }
        // Touching any height of a region keeps its saved item. Then moving
        // forward reaches every remaining item there without crossing regions.
        for region in [1, 2] {
            let expected: Vec<_> = ui
                .accessibility
                .targets
                .iter()
                .filter(|t| Ui::accessibility_timeline_region(&t.id) == region)
                .map(|t| t.id.clone())
                .collect();
            ui.accessibility_select(expected[0].clone(), true);
            ui.accessibility_timeline_explore(if region == 1 { 640. } else { 1100. }, 15.);
            for id in &expected {
                assert_eq!(ui.accessibility.focus.as_ref(), Some(id));
                ui.accessibility_gesture(gesture::Action::Down);
            }
            assert_eq!(ui.accessibility.focus.as_ref(), expected.last());
        }
        assert_eq!(ui.director.snapshot(), before);
        ui.perform(Action::Timeline(timeline::Control::Library));
        let frame = ui.frame();
        assert_visible_words_reachable(&ui, &frame);
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_history_language_popup_keeps_its_scope_and_selected_value() {
        let (mut ui, path) = temporary_ui("a11y-history-language-popup");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::History));
        ui.frame();
        ui.perform(Action::HistoryLanguages);
        ui.frame();
        assert!(ui.accessibility.scope.ends_with("/languages"));
        assert!(ui.accessibility.targets.iter().all(|target| matches!(
            target.action,
            Action::HistoryLanguage(_) | Action::CloseHistory
        )));
        assert_eq!(
            ui.accessibility
                .targets
                .iter()
                .filter(|target| target.name.contains("已选中"))
                .count(),
            1
        );
        let language_ids: Vec<_> = ui
            .accessibility
            .targets
            .iter()
            .filter(|target| matches!(target.action, Action::HistoryLanguage(_)))
            .map(|target| target.id.clone())
            .collect();
        assert_eq!(language_ids.len(), TextMode::ALL.len());
        ui.accessibility_select(language_ids[0].clone(), true);
        for id in &language_ids {
            assert_eq!(ui.accessibility.focus.as_ref(), Some(id));
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        }
        ui.perform(Action::HistoryLanguage(TextMode::Japanese));
        ui.frame();
        assert!(!ui.accessibility.scope.ends_with("/languages"));
        ui.perform(Action::HistoryLanguages);
        ui.frame();
        assert!(ui.accessibility.targets.iter().any(|target| matches!(
            target.action,
            Action::HistoryLanguage(TextMode::Japanese)
        ) && target.name.contains("已选中")));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_binding_capture_reuses_real_tools_and_keeps_them_reachable() {
        use crate::bindings::Shortcut;
        use clannad_remake::gamepad::{Action as PadAction, Event};
        let (mut ui, path) = temporary_ui("a11y-real-binding-tools");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(4));
        let frame = ui.frame();
        assert_visible_words_reachable(&ui, &frame);
        let binding = ui
            .accessibility
            .targets
            .iter()
            .find(|target| {
                matches!(
                    target.action,
                    Action::Binding(BindingAction::Edit(Shortcut::Advance, 0))
                )
            })
            .unwrap();
        assert!(binding.name.contains(Shortcut::Advance.title()));
        ui.perform(Action::Binding(BindingAction::Edit(Shortcut::Advance, 0)));
        ui.frame();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "binding/cancel")
        );
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "binding/remove")
        );
        ui.key_pressed(&Key::Named(NamedKey::Tab));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("binding/cancel"));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.inputs.edit.is_none());
        ui.perform(Action::Binding(BindingAction::Edit(Shortcut::Advance, 0)));
        ui.frame();
        ui.accessibility_select("binding/cancel".into(), true);
        ui.accessibility_gesture(gesture::Action::Confirm);
        assert!(ui.inputs.edit.is_none());
        ui.perform(Action::Binding(BindingAction::Edit(Shortcut::Advance, 0)));
        ui.perform(Action::Binding(BindingAction::Input("Space".into())));
        ui.frame();
        assert!(ui.inputs.edit.as_ref().unwrap().conflict.is_some());
        assert_eq!(ui.accessibility.focus.as_deref(), Some("binding/cancel"));
        assert!(ui.accessibility.page_notice.contains("已用于"));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "binding/confirm")
        );
        ui.accessibility_gesture(gesture::Action::Cancel);
        assert!(ui.inputs.edit.is_none());
        assert_eq!(
            ui.settings
                .bindings
                .owner("Space")
                .map(|(action, _)| action),
            Some(Shortcut::Hide)
        );
        ui.perform(Action::Binding(BindingAction::Edit(Shortcut::Advance, 0)));
        ui.frame();
        ui.accessibility_select("binding/cancel".into(), true);
        ui.gamepad(Event::Down(PadAction::Down));
        assert!(
            ui.inputs.edit.is_some(),
            "controller navigation must not assign a binding"
        );
        ui.accessibility_select("binding/cancel".into(), true);
        ui.gamepad(Event::Down(PadAction::Confirm));
        assert!(ui.inputs.edit.is_none());
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_collection_states_and_pointer_focus_follow_live_controls_once() {
        use winit::event::MouseButton;
        let (mut ui, path) = temporary_ui("a11y-collection-live-states");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::CgGallery));
        ui.perform(Action::Gallery(cg_gallery::Control::Choose(
            cg_gallery::Picker::Scope,
            true,
        )));
        ui.frame();
        let id = "gallery/OnlyFavorites";
        let target = ui
            .accessibility
            .targets
            .iter()
            .find(|target| target.id == id)
            .unwrap()
            .clone();
        assert!(target.name.contains("已关闭"));
        assert_eq!(
            ui.accessibility_hit(
                target.rect[0] + target.rect[2] * 0.5,
                target.rect[1] + target.rect[3] * 0.5
            )
            .as_deref(),
            Some(id)
        );
        ui.accessibility_test_complete_speech();
        spoken(&mut ui);
        ui.pointer_moved((
            target.rect[0] + target.rect[2] * 0.5,
            target.rect[1] + target.rect[3] * 0.5,
        ));
        ui.mouse_pressed(MouseButton::Left);
        ui.mouse_released(MouseButton::Left, &[]);
        ui.frame();
        assert_eq!(ui.accessibility.focus.as_deref(), Some(id));
        ui.accessibility_test_complete_speech();
        let speech = spoken(&mut ui);
        assert_eq!(
            speech
                .iter()
                .filter(|text| text.contains("只看收藏") && text.contains("已开启"))
                .count(),
            1
        );
        ui.perform(Action::Gallery(cg_gallery::Control::OnlyFavorites));
        ui.frame();
        ui.accessibility_test_complete_speech();
        assert!(
            spoken(&mut ui)
                .iter()
                .any(|text| text.contains("只看收藏") && text.contains("已关闭"))
        );
        ui.perform(Action::Open(View::MusicRoom));
        ui.frame();
        ui.perform(Action::Music(music_room::Control::Mute));
        ui.frame();
        assert!(ui.accessibility.targets.iter().any(|target| target.id=="music/transport/Mute"&&target.name.contains("已开启")));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "music/volume" && target.name.contains("0%"))
        );
        ui.accessibility_select("music/volume".into(), true);
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "music/volume" && target.name.contains("1%"))
        );
        assert!(ui.accessibility.targets.iter().any(|target| target.id=="music/transport/Mute"&&target.name.contains("已关闭")));
        std::fs::remove_dir_all(path).ok();
    }

    #[test]
    fn accessibility_collection_headings_are_automatic_after_returning_to_saved_focus() {
        let (mut ui, path) = temporary_ui("a11y-collection-heading-return");
        ui.settings.no_window_animation = true;
        for (view, id) in [
            (View::MusicRoom, "album.header"),
            (View::CgGallery, "album.name"),
            (View::Achievements, "ach.title"),
            (View::Credits, "staff_制作人员"),
        ] {
            ui.perform(Action::Open(view));
            let frame = ui.frame();
            let heading = frame
                .text
                .iter()
                .find(|text| text.id == id)
                .unwrap()
                .value
                .clone();
            assert!(ui.accessibility.page_notice.contains(&heading));
            assert!(
                !ui.accessibility
                    .targets
                    .iter()
                    .any(|target| target.id == format!("screen/text/{id}"))
            );
            let last = ui.accessibility.targets.last().unwrap().id.clone();
            ui.accessibility_select(last, true);
            ui.perform(Action::Open(View::Settings));
            ui.frame();
            ui.accessibility_test_complete_speech();
            spoken(&mut ui);
            ui.perform(Action::Open(view));
            ui.frame();
            ui.accessibility_test_complete_speech();
            assert!(
                spoken(&mut ui).iter().any(|text| text.contains(&heading)),
                "page title missing on return: {view:?}"
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_native_setup_keeps_feedback_for_each_separate_action() {
        let (mut ui, path) = temporary_ui("a11y-native-setup-feedback");
        for _ in 0..2 {
            ui.accessibility_setup_feedback(0, true);
            assert_eq!(
                ui.take_accessibility_vibration(),
                cfg!(target_os = "horizon").then_some(10)
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_drawn_progress_reads_latest_status_without_stealing_focus() {
        let (mut ui, path) = temporary_ui("a11y-live-drawn-progress");
        ui.view = View::LegacyImport;
        ui.buttons = vec![Button::named(
            "back",
            "返回",
            [100., 100., 120., 40.],
            Action::Back,
        )];
        let draw = |message: &str| {
            let mut frame = Frame::default();
            frame.text("progress", message, [100., 200., 600., 40.], 20., [255; 4]);
            frame.announce_last_text();
            frame
        };
        let drain = |ui: &mut Ui| {
            ui.accessibility
                .output
                .take_recorded()
                .into_iter()
                .filter_map(|effect| {
                    if let clannad_remake::accessibility::speech::Effect::Speak(text) = effect {
                        Some(text)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        let before = ui.director.snapshot();
        ui.accessibility_frame(&mut draw("正在核验素材 1/4"));
        ui.accessibility_select("back".into(), true);
        ui.accessibility_test_complete_speech();
        drain(&mut ui);
        ui.accessibility_frame(&mut draw("正在核验素材 1/4"));
        assert!(drain(&mut ui).iter().any(|text| text.contains("1/4")));
        ui.accessibility_frame(&mut draw("正在核验素材 2/4"));
        ui.accessibility_frame(&mut draw("正在核验素材 3/4"));
        assert!(
            drain(&mut ui).is_empty(),
            "progress must not interrupt the active response"
        );
        ui.accessibility_test_complete_speech();
        drain(&mut ui);
        ui.accessibility_frame(&mut draw("正在核验素材 3/4"));
        let latest = drain(&mut ui);
        assert!(latest.iter().any(|text| text.contains("3/4")));
        assert!(!latest.iter().any(|text| text.contains("2/4")));
        ui.accessibility_test_complete_speech();
        drain(&mut ui);
        ui.accessibility_frame(&mut draw("核验完成，全部素材通过"));
        assert!(
            drain(&mut ui)
                .iter()
                .any(|text| text.contains("全部素材通过"))
        );
        ui.accessibility_frame(&mut draw("核验完成，全部素材通过"));
        assert!(drain(&mut ui).is_empty());
        assert_eq!(ui.accessibility.focus.as_deref(), Some("back"));
        assert!(
            !ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "screen/text/progress")
        );
        ui.accessibility_select("screen/status".into(), true);
        drain(&mut ui);
        ui.accessibility_frame(&mut draw("正在核验下一组 1/4"));
        ui.accessibility_frame(&mut draw("正在核验下一组 2/4"));
        assert!(
            drain(&mut ui).is_empty(),
            "focused progress must not interrupt the active response"
        );
        ui.accessibility_test_complete_speech();
        drain(&mut ui);
        ui.accessibility_frame(&mut draw("正在核验下一组 2/4"));
        assert!(
            drain(&mut ui)
                .iter()
                .any(|text| text.contains("下一组 2/4"))
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_native_remap_owns_focus_without_activating_the_game_beneath() {
        let (mut ui, path) = temporary_ui("a11y-native-remap-owner");
        ui.perform(Action::Jump("hill.question".into()));
        ui.frame();
        let before = ui.director.snapshot();
        ui.accessibility_native_screen(true);
        ui.accessibility_note_input();
        ui.accessibility_native_frame(
            "row/0".into(),
            "按键设置".into(),
            "预设，默认".into(),
            "A 选择，B 返回".into(),
        );
        assert!(
            spoken(&mut ui)
                .iter()
                .any(|text| text.contains("按键设置，预设，默认"))
        );
        ui.accessibility_key(&Key::Named(NamedKey::Enter));
        ui.accessibility_gesture(gesture::Action::Confirm);
        ui.frame();
        assert_eq!(ui.director.snapshot(), before);
        ui.accessibility_native_frame(
            "row/0".into(),
            "按键设置".into(),
            "预设，默认".into(),
            "A 选择，B 返回".into(),
        );
        assert!(spoken(&mut ui).is_empty());
        ui.accessibility_note_input();
        ui.accessibility_native_frame(
            "row/1".into(),
            "按键设置".into(),
            "确认键位置，任天堂，A 确认".into(),
            "A 选择，B 返回".into(),
        );
        assert!(
            spoken(&mut ui)
                .iter()
                .any(|text| text.contains("确认键位置，任天堂"))
        );
        ui.accessibility_native_screen(false);
        ui.frame();
        assert!(!ui.accessibility_native_screen_active());
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_resource_verification_and_native_windows_keep_underlying_pages_silent() {
        let (mut ui, path) = temporary_ui("a11y-resource-output-owner");
        ui.settings.no_window_animation = true;
        ui.accessibility_context(true, false);
        ui.title.finish();
        for view in [
            View::Title,
            View::Play,
            View::Settings,
            View::Save,
            View::Load,
            View::Timeline,
            View::LegacyImport,
        ] {
            ui.perform(Action::Open(view));
            ui.frame();
            ui.accessibility_notify("游戏底层状态");
            let before = (
                ui.view,
                ui.director.snapshot(),
                ui.automatic,
                ui.is_fast_forwarding(),
            );
            ui.key_pressed(&Key::Named(NamedKey::Enter));
            ui.accessibility_gesture(gesture::Action::Confirm);
            for action in clannad_remake::gamepad::Action::ALL {
                ui.gamepad(clannad_remake::gamepad::Event::Down(action));
                ui.gamepad(clannad_remake::gamepad::Event::Repeat(action));
            }
            ui.gamepad(clannad_remake::gamepad::Event::Scroll(1.));
            assert_eq!(
                (
                    ui.view,
                    ui.director.snapshot(),
                    ui.automatic,
                    ui.is_fast_forwarding()
                ),
                before
            );
            assert!(
                spoken(&mut ui).is_empty(),
                "game content escaped the resource owner on {view:?}"
            );
        }
        ui.perform(Action::Open(View::Title));
        ui.title.finish();
        ui.frame();
        ui.accessibility_context(false, true);
        assert!(
            spoken(&mut ui).is_empty(),
            "verified resources alone must not resume a background page"
        );
        ui.accessibility_context(true, true);
        let first = spoken(&mut ui);
        assert_eq!(
            first.len(),
            1,
            "verified foreground title should announce once"
        );
        ui.accessibility_context(true, true);
        ui.frame();
        assert!(spoken(&mut ui).is_empty());
        ui.accessibility_context(true, false);
        ui.frame();
        assert!(
            spoken(&mut ui).is_empty(),
            "a recovered resource error must suspend the game again"
        );
        ui.perform(Action::Open(View::Settings));
        ui.settings_tab = 0;
        ui.frame();
        // A native window or an asynchronous task may change visible state
        // while game output is suspended. Resume from the current frame.
        ui.settings_tab = 3;
        ui.accessibility_context(true, true);
        let resumed = spoken(&mut ui);
        ui.frame();
        let current = ui.accessibility.current().unwrap().name.clone();
        assert_eq!(resumed.len(), 1);
        assert!(
            resumed[0].contains(&current),
            "resume read stale control state: {resumed:?}, actual={current:?}"
        );
        assert!(
            !spoken(&mut ui).iter().any(|text| text == &resumed[0]),
            "the next frame repeated the corrected state"
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_explanatory_text_is_not_a_heading_merely_because_of_its_id() {
        let (mut ui, path) = temporary_ui("a11y-explicit-heading-roles");
        ui.view = View::Save;
        ui.buttons = vec![Button::named(
            "save-action",
            "保存",
            [100., 160., 100., 40.],
            Action::Save(1),
        )];
        let mut frame = Frame::default();
        frame.text(
            "panel_heading",
            "保存故事",
            [100., 50., 300., 45.],
            28.,
            [255; 4],
        );
        for (index, id) in [
            "story_tagline_subtitle",
            "scene.preview.heading",
            "explanatory.subtitle",
        ]
        .iter()
        .enumerate()
        {
            frame.text(
                *id,
                format!("普通说明 {index}"),
                [100., 230. + index as f32 * 45., 500., 35.],
                18.,
                [255; 4],
            );
        }
        ui.accessibility_frame(&mut frame);
        assert_eq!(ui.accessibility.page_notice, "保存故事");
        for id in [
            "story_tagline_subtitle",
            "scene.preview.heading",
            "explanatory.subtitle",
        ] {
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .any(|target| target.id == format!("screen/text/{id}")),
                "ordinary visible text lost its focus: {id}"
            );
        }
        ui.accessibility_select("save-action".into(), true);
        spoken(&mut ui);
        ui.accessibility_select("screen/text/story_tagline_subtitle".into(), false);
        assert!(
            !spoken(&mut ui).iter().any(|text| text.contains("保存故事")),
            "page heading was repeated during same-page browsing"
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_tree_only_reports_its_region_on_entry_and_rumbles_on_toggle() {
        let (mut ui, path) = temporary_ui("a11y-tree-status-feedback");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        ui.accessibility_timeline_explore(60., 300.);
        spoken(&mut ui);
        ui.key_pressed(&Key::Named(NamedKey::Home));
        spoken(&mut ui);
        ui.key_pressed(&Key::Named(NamedKey::ArrowLeft));
        spoken(&mut ui);

        ui.take_accessibility_vibration();
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        if cfg!(target_os = "horizon") {
            assert_eq!(
                ui.take_accessibility_vibration(),
                Some(10),
                "expanding a parent did not issue activation haptics"
            );
        }
        let expand = spoken(&mut ui);
        assert!(expand.iter().any(|text| text.contains("已展开")));
        assert!(!expand.iter().any(|text| text.contains("左侧，剧情目录")));
        ui.key_pressed(&Key::Named(NamedKey::ArrowLeft));
        if cfg!(target_os = "horizon") {
            assert_eq!(
                ui.take_accessibility_vibration(),
                Some(10),
                "collapsing a parent did not issue activation haptics"
            );
        }
        let collapse = spoken(&mut ui);
        assert!(collapse.iter().any(|text| text.contains("已折叠")));
        assert!(!collapse.iter().any(|text| text.contains("左侧，剧情目录")));
        ui.accessibility_timeline_explore(60., 550.);
        let reenter = spoken(&mut ui);
        assert_eq!(
            reenter
                .iter()
                .filter(|text| text.contains("左侧，剧情目录"))
                .count(),
            1
        );
        assert!(
            reenter
                .iter()
                .all(|text| !text.contains("剧情目录，剧情目录"))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_suspension_releases_held_gestures_and_discards_pending_feedback() {
        let (mut ui, path) = temporary_ui("a11y-suspend-cleanup");
        ui.perform(Action::Jump("hill.question".into()));
        ui.frame();
        spoken(&mut ui);
        let g = &mut ui.accessibility.gestures;
        use gesture::Phase::{End, Start};
        g.update(1, Start, 0., 0., 0);
        g.update(2, Start, 20., 0., 10);
        g.update(1, End, 0., 0., 50);
        g.update(2, End, 20., 0., 60);
        g.update(3, Start, 0., 0., 100);
        g.update(4, Start, 20., 0., 110);
        let held = g.tick(350);
        assert_eq!(held, vec![gesture::Action::SkipHoldStart]);
        for action in held {
            ui.accessibility_gesture(action);
        }
        assert!(ui.skip_held);
        // Discard only effects emitted before the resource/window handoff.
        ui.accessibility.output.take_recorded();
        ui.accessibility.vibration = Some(60);
        ui.accessibility.pending_controls.push("play/skip".into());
        ui.accessibility.touch_target = Some("play/history".into());
        ui.accessibility_context(true, false);
        assert!(
            !ui.skip_held,
            "native-window handoff left a touch hold running"
        );
        assert_eq!(ui.take_accessibility_vibration(), None);
        assert!(ui.accessibility.pending_controls.is_empty());
        assert!(ui.accessibility.touch_target.is_none());
        assert!(ui.accessibility.gestures.tick(1000).is_empty());
        assert!(spoken(&mut ui).is_empty());
        ui.accessibility_context(true, true);
        assert!(!ui.skip_held);
        assert_eq!(ui.take_accessibility_vibration(), None);
        assert!(
            !spoken(&mut ui)
                .iter()
                .any(|text| text.contains("快进已开启"))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_play_state_shortcuts_and_hold_release_share_single_feedback() {
        let (mut ui, path) = temporary_ui("a11y-shortcut-feedback");
        ui.perform(Action::Jump("hill.question".into()));
        ui.frame();
        spoken(&mut ui);
        for mode in 0..4 {
            if mode != 3 {
                ui.accessibility_note_input();
            }
            ui.take_accessibility_vibration();
            match mode {
                0 | 1 => {
                    ui.perform(Action::Auto);
                }
                2 => {
                    ui.gamepad(clannad_remake::gamepad::Event::Down(
                        clannad_remake::gamepad::Action::FastForward,
                    ));
                }
                _ => {
                    ui.gamepad(clannad_remake::gamepad::Event::Up(
                        clannad_remake::gamepad::Action::FastForward,
                    ));
                }
            }
            #[cfg(target_os = "horizon")]
            assert_eq!(
                ui.take_accessibility_vibration(),
                Some(if mode == 2 { 20 } else { 10 }),
                "missing state feedback at transition {mode}"
            );
            ui.frame();
            assert_eq!(
                ui.take_accessibility_vibration(),
                None,
                "repeated feedback without another transition"
            );
            let expected = match mode {
                0 => "自动阅读已开启",
                1 => "自动阅读已关闭",
                2 => "快进已开启",
                _ => "快进已关闭",
            };
            assert_eq!(
                spoken(&mut ui)
                    .iter()
                    .filter(|text| text.as_str() == expected)
                    .count(),
                1
            );
        }
        ui.gamepad(clannad_remake::gamepad::Event::Down(
            clannad_remake::gamepad::Action::FastForward,
        ));
        ui.take_accessibility_vibration();
        // Observe the live start announcement without finishing it. A physical
        // release must immediately replace it with the current off state.
        ui.accessibility.output.take_recorded();
        ui.gamepad(clannad_remake::gamepad::Event::Up(
            clannad_remake::gamepad::Action::FastForward,
        ));
        let released = ui.accessibility.output.take_recorded();
        assert!(
            released.iter().any(|effect| matches!(
                effect,
                clannad_remake::accessibility::speech::Effect::Stop
            ))
        );
        assert!(released.iter().any(|effect| matches!(effect, clannad_remake::accessibility::speech::Effect::Speak(text) if text == "快进已关闭")));
        #[cfg(target_os = "horizon")]
        assert_eq!(ui.take_accessibility_vibration(), Some(10));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_fast_forward_gestures_do_not_change_state_outside_reading() {
        let (mut ui, path) = temporary_ui("a11y-gesture-context");
        ui.settings.no_window_animation = true;
        for view in [
            View::Title,
            View::Pause,
            View::Save,
            View::Load,
            View::Settings,
            View::Fonts,
            View::History,
            View::Timeline,
            View::Continue,
            View::Scenes,
            View::Extras,
            View::MusicRoom,
            View::CgGallery,
            View::Achievements,
            View::Credits,
            View::LegacyImport,
            View::End,
            View::QuitConfirm,
            View::TitleConfirm,
        ] {
            ui.perform(Action::Jump("hill.question".into()));
            ui.perform(Action::Open(view));
            ui.frame();
            ui.automatic = true;
            let before = (
                ui.view,
                ui.director.snapshot(),
                ui.automatic,
                ui.skipping,
                ui.skip_held,
            );
            for gesture in [gesture::Action::Skip, gesture::Action::SkipHoldStart] {
                ui.accessibility_gesture(gesture);
                assert_eq!(
                    (
                        ui.view,
                        ui.director.snapshot(),
                        ui.automatic,
                        ui.skipping,
                        ui.skip_held
                    ),
                    before,
                    "fast-forward gesture changed state on {view:?}"
                );
            }
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_speaker_badge_stays_in_the_body_focus_control() {
        let (mut ui, path) = temporary_ui("a11y-speaker-focus-order");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        ui.frame();
        assert!(
            ui.accessibility
                .targets()
                .iter()
                .any(|target| target.id == "play/body")
        );
        assert!(
            !ui.accessibility
                .targets()
                .iter()
                .any(|target| target.id == "screen/text/speaker")
        );
        assert!(
            !ui.accessibility
                .targets()
                .iter()
                .any(|target| target.id.starts_with("screen/text/dialogue"))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_continuous_exploration_reads_a_target_only_once_per_contact() {
        let (mut ui, path) = temporary_ui("a11y-exploration-speech");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        spoken(&mut ui);
        let target = ui
            .accessibility
            .targets
            .iter()
            .find(|target| target.id == "settings/tab/0")
            .unwrap()
            .clone();
        let x = target.rect[0] + target.rect[2] * 0.5;
        let y = target.rect[1] + target.rect[3] * 0.5;
        use gesture::Phase;
        ui.accessibility.gestures.update(99, Phase::Start, x, y, 0);
        let actions = ui
            .accessibility
            .gestures
            .update(99, Phase::Move, x + 17., y, 300);
        for action in actions {
            ui.accessibility_gesture(action);
        }
        let first = ui.accessibility.output.take_recorded();
        assert!(
            first
                .iter()
                .any(|effect| matches!(effect, clannad_remake::accessibility::Effect::Speak(_)))
        );
        for action in ui
            .accessibility
            .gestures
            .update(99, Phase::Move, x + 18., y, 320)
        {
            ui.accessibility_gesture(action);
        }
        assert!(
            ui.accessibility.output.take_recorded().is_empty(),
            "small exploration motion restarted speech"
        );
        ui.accessibility.gestures.cancel();
        ui.accessibility_gesture(gesture::Action::Explore(x, y));
        assert!(
            ui.accessibility
                .output
                .take_recorded()
                .iter()
                .any(|effect| matches!(effect, clannad_remake::accessibility::Effect::Speak(_))),
            "a new tap must repeat the focused item"
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_combined_auto_and_skip_changes_are_one_complete_response() {
        let (mut ui, path) = temporary_ui("a11y-combined-state-response");
        ui.perform(Action::Jump("hill.question".into()));
        ui.frame();
        ui.automatic = true;
        ui.accessibility_report_play_state();
        ui.accessibility.output.take_recorded();
        ui.set_skip_held(true);
        let spoken: Vec<_> = ui
            .accessibility
            .output
            .take_recorded()
            .into_iter()
            .filter_map(|effect| match effect {
                clannad_remake::accessibility::Effect::Speak(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(spoken, vec!["自动阅读已关闭，快进已开启"]);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_background_notifications_wait_but_input_results_respond_immediately() {
        use clannad_remake::accessibility::Effect;
        let (mut ui, path) = temporary_ui("a11y-background-response-policy");
        let now = ui.accessibility.now();
        ui.accessibility.output.answer("当前焦点".to_owned(), now);
        ui.accessibility.output.take_recorded();
        ui.accessibility_notify("后台加载完成");
        assert!(
            ui.accessibility.output.take_recorded().is_empty(),
            "background completion interrupted focus speech"
        );
        ui.accessibility_note_input();
        ui.accessibility_notify("保存成功");
        assert_eq!(
            ui.accessibility.output.take_recorded(),
            vec![Effect::Stop, Effect::Speak("保存成功".into())]
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_suspended_notifications_only_resume_the_latest_visible_result() {
        let (mut ui, path) = temporary_ui("a11y-suspended-result");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        ui.accessibility_suspend(true);
        ui.notify("过期结果");
        ui.toast.as_mut().unwrap().1 =
            Instant::now() - toast::LIFETIME - std::time::Duration::from_secs(1);
        ui.accessibility.output.take_recorded();
        ui.accessibility_suspend(false);
        assert!(!spoken(&mut ui).iter().any(|text| text == "过期结果"));
        ui.accessibility_suspend(true);
        ui.notify("已被替代的结果");
        ui.notify("目前屏幕上的结果");
        ui.accessibility.output.take_recorded();
        ui.accessibility_suspend(false);
        let result = spoken(&mut ui);
        assert!(!result.iter().any(|text| text == "已被替代的结果"));
        assert_eq!(
            result
                .iter()
                .filter(|text| text.as_str() == "目前屏幕上的结果")
                .count(),
            1
        );
        std::fs::remove_dir_all(path).unwrap();
    }
    fn spoken(ui: &mut Ui) -> Vec<String> {
        ui.accessibility_test_complete_speech();
        ui.accessibility
            .output
            .take_recorded()
            .into_iter()
            .filter_map(|effect| {
                if let clannad_remake::accessibility::speech::Effect::Speak(text) = effect {
                    Some(text)
                } else {
                    None
                }
            })
            .collect()
    }
    #[test]
    fn accessibility_dialog_context_is_automatic_and_buttons_only_have_their_own_names() {
        let (mut ui, path) = temporary_ui("a11y-dialog-context");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::QuitConfirm));
        let frame = ui.frame();
        let question = &frame
            .text
            .iter()
            .find(|text| text.id == "panel_heading")
            .unwrap()
            .value;
        let first = spoken(&mut ui);
        assert!(first.iter().any(|text| text.contains(question)));
        assert!(
            ui.accessibility
                .targets
                .iter()
                .all(|target| target.id.starts_with("confirm/")
                    && !matches!(target.action, Action::Ignore))
        );
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert!(!spoken(&mut ui).iter().any(|text| text.contains(question)));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_disabled_widget_is_named_and_does_not_share_a_static_text_role() {
        let (mut ui, path) = temporary_ui("a11y-disabled-widget");
        ui.view = View::Settings;
        ui.settings.no_window_animation = true;
        ui.buttons.clear();
        let mut frame = Frame::default();
        ui.settings_button(
            &mut frame,
            "unavailable",
            "当前无法使用",
            [300., 300., 200., 40.],
            Action::Quit,
            false,
            false,
        );
        ui.accessibility_frame(&mut frame);
        let target = ui
            .accessibility
            .targets
            .iter()
            .find(|target| target.id == "unavailable")
            .unwrap();
        assert!(target.name.ends_with("，不可用"));
        assert!(matches!(target.action, Action::Ignore));
        assert!(ui.accessibility.disabled.contains("unavailable"));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_body_waits_for_the_real_voice_and_does_not_repeat_on_frame_refresh() {
        let (mut ui, path) = temporary_ui("a11y-voice-once");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        ui.audio
            .test_voice_playback("different-execution-voice", true);
        assert!(ui.audio.speaking());
        let body = ui.accessibility_body().unwrap();
        ui.accessibility.output.clear();
        ui.accessibility.output.take_recorded();
        for _ in 0..4 {
            ui.frame();
            ui.accessibility_announce();
        }
        assert!(!spoken(&mut ui).iter().any(|text| text.contains(&body)));
        ui.audio
            .test_voice_playback("different-execution-voice", false);
        ui.accessibility_tick();
        let first = spoken(&mut ui);
        assert_eq!(first.iter().filter(|text| text.contains(&body)).count(), 1);
        for _ in 0..4 {
            ui.frame();
            ui.accessibility_announce();
        }
        assert!(!spoken(&mut ui).iter().any(|text| text.contains(&body)));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_confirming_body_never_submits_the_next_sentence_through_control_announcements()
    {
        let (mut ui, path) = temporary_ui("a11y-advance-one-channel");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        ui.frame();
        spoken(&mut ui);
        ui.reveal_all = true;
        let before = ui.director.snapshot();
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_ne!(ui.director.snapshot(), before);
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.frame();
        if let Some(body) = ui.accessibility_body() {
            assert_eq!(
                spoken(&mut ui)
                    .iter()
                    .filter(|text| text.contains(&body))
                    .count(),
                1
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_scene_without_dialogue_keeps_focus_empty_until_explicit_navigation() {
        let (mut ui, path) = temporary_ui("a11y-cinematic-focus");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Start(false));
        ui.accessibility.focus = Some("history".into());
        ui.accessibility.line_changed = false;
        ui.frame();
        assert!(ui.accessibility_body().is_none());
        assert!(ui.accessibility.focus.is_none());
        assert!(!spoken(&mut ui).iter().any(|text| text == "历史"));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_touch_enters_a_region_without_selecting_the_touched_tree_row() {
        let (mut ui, path) = temporary_ui("a11y-region-touch");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        let initial = ui
            .accessibility
            .targets
            .iter()
            .find(|target| target.id == "timeline/tree")
            .unwrap()
            .name
            .clone();
        ui.accessibility_gesture(gesture::Action::Explore(50., 390.));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("timeline/tree"));
        ui.frame();
        assert_eq!(ui.accessibility.current().unwrap().name, initial);
        let before = ui.director.snapshot();
        ui.accessibility_gesture(gesture::Action::Down);
        ui.frame();
        let focus = ui.accessibility.current().unwrap().name.clone();
        ui.accessibility_gesture(gesture::Action::Explore(800., 20.));
        assert_eq!(
            Ui::accessibility_timeline_region(ui.accessibility.focus.as_deref().unwrap()),
            1
        );
        ui.accessibility_gesture(gesture::Action::Explore(50., 200.));
        ui.frame();
        assert_eq!(ui.accessibility.current().unwrap().name, focus);
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_art_style_confirm_and_arrows_share_the_same_field() {
        let (mut ui, path) = temporary_ui("a11y-art-style");
        // Exercise cancelling the asynchronous scan. A system folder picker
        // owns keyboard input until it returns; its isolation is tested in
        // native_input instead of cancelling it through the covered page.
        ui.artwork_directory(Some(&path));
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.frame();
        ui.accessibility_focus("settings/choice/art_style");
        assert!(
            ui.accessibility
                .current()
                .unwrap()
                .name
                .contains("游戏美术")
        );
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert!(ui.artwork.busy());
        ui.key_pressed(&Key::Named(NamedKey::ArrowLeft));
        assert!(!ui.artwork.busy());
        assert!(!ui.settings.original_art);
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.artwork.busy());
        ui.cancel_artwork_selection();
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_page_headings_survive_matching_words_in_other_controls() {
        let (mut ui, path) = temporary_ui("a11y-page-headings");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        for view in [View::Save, View::Load, View::Settings, View::Pause] {
            ui.perform(Action::Open(view));
            let frame = ui.frame();
            let heading = frame
                .text
                .iter()
                .find(|text| text.id == "panel_heading")
                .unwrap();
            ui.accessibility_test_complete_speech();
            let spoken: Vec<_> = ui
                .accessibility
                .output
                .take_recorded()
                .into_iter()
                .filter_map(|effect| {
                    if let clannad_remake::accessibility::speech::Effect::Speak(text) = effect {
                        Some(text)
                    } else {
                        None
                    }
                })
                .collect();
            assert!(
                spoken.iter().any(|text| text.contains(&heading.value)),
                "{view:?}: {:?}",
                spoken
            );
            assert!(
                !ui.accessibility
                    .targets
                    .iter()
                    .any(|target| target.id == "screen/text/panel_heading")
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_dialogue_hit_area_tracks_the_rendered_text() {
        let (mut ui, path) = temporary_ui("a11y-dialogue-layout");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        {
            let frame = ui.frame();
            let body = ui
                .accessibility
                .targets
                .iter()
                .find(|target| target.id == "play/body")
                .unwrap()
                .rect;
            let mut checked = 0;
            for text in frame
                .text
                .iter()
                .filter(|text| text.id.starts_with("dialogue") || text.id == "speaker")
            {
                assert!(contains(
                    body,
                    (
                        text.rect[0] + text.rect[2] * 0.5,
                        text.rect[1] + text.rect[3] * 0.5
                    )
                ));
                checked += 1;
            }
            assert!(checked > 0);
            let history = ui
                .accessibility
                .targets
                .iter()
                .find(|target| target.id == "history")
                .unwrap();
            assert!(!contains(
                body,
                (
                    history.rect[0] + history.rect[2] * 0.5,
                    history.rect[1] + history.rect[3] * 0.5
                )
            ));
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_includes_the_visible_desktop_footer() {
        let (mut ui, path) = temporary_ui("a11y-tablet-footer");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        let frame = ui.frame();
        let word = frame
            .text
            .iter()
            .find(|text| text.id == "tl-node-word")
            .unwrap();
        assert!(word.rect[1] >= 680. && word.rect[1] < 720.);
        let point = (
            word.rect[0] + word.rect[2] * 0.5,
            word.rect[1] + word.rect[3] * 0.5,
        );
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| contains(target.rect, point) && target.name.contains(&word.value))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_slider_caption_updates_one_percent_before_thumb_animation_finishes() {
        use settings_input::SliderTarget;
        let (mut ui, path) = temporary_ui("a11y-slider-animated-value");
        let target = SliderTarget::Audio(crate::audio::AudioBus::Master);
        let old = ui.slider_value(target);
        ui.change_setting(Ui::slider_change(target, -0.01));
        let mut frame = Frame::default();
        ui.settings_slider_presented(
            &mut frame,
            "volume",
            [310., 236., 370., 40.],
            target,
            true,
            old,
        );
        assert_eq!(
            frame
                .text
                .iter()
                .find(|text| text.id == "volume_value")
                .unwrap()
                .value,
            "99%"
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_toggles_report_the_rendered_state_from_direct_actions() {
        let (mut ui, path) = temporary_ui("a11y-timeline-toggle-report");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        for control in [
            timeline::Control::Shield,
            timeline::Control::Unfinished,
            timeline::Control::Favorites,
        ] {
            for _ in 0..2 {
                ui.accessibility.output.clear();
                ui.accessibility.output.take_recorded();
                ui.accessibility_note_input();
                let old = ui
                    .buttons
                    .iter()
                    .find_map(|button| {
                        matches!(&button.action, Action::Timeline(value) if value == &control)
                            .then(|| button.semantic.as_ref().unwrap().1.clone())
                    })
                    .unwrap();
                ui.perform(Action::Timeline(control.clone()));
                let current = ui
                    .buttons
                    .iter()
                    .find_map(|button| {
                        matches!(&button.action, Action::Timeline(value) if value == &control)
                            .then(|| button.semantic.as_ref().unwrap().1.clone())
                    })
                    .unwrap();
                assert_ne!(old, current);
                let spoken: Vec<_> = ui
                    .accessibility
                    .output
                    .take_recorded()
                    .into_iter()
                    .filter_map(|effect| {
                        if let clannad_remake::accessibility::speech::Effect::Speak(text) = effect {
                            Some(text)
                        } else {
                            None
                        }
                    })
                    .collect();
                assert_eq!(spoken, vec![current]);
            }
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_audio_sliders_use_the_displayed_field_captions() {
        let (mut ui, path) = temporary_ui("a11y-audio-captions");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(2));
        let frame = ui.frame();
        for (index, bus) in crate::audio::AudioBus::ALL.into_iter().enumerate() {
            let caption = frame
                .text
                .iter()
                .find(|text| text.id == format!("audio_label{index}"))
                .unwrap();
            let target = ui.accessibility.targets.iter().find(|target|
                matches!(target.action, Action::Slider(settings_input::SliderTarget::Audio(value)) if value == bus)
            ).unwrap();
            assert!(
                target.name.starts_with(&caption.value),
                "{} differs from {}",
                target.name,
                caption.value
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_settings_duck_slider_and_section_rows_follow_the_screen() {
        let (mut ui, path) = temporary_ui("a11y-settings-row-order");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(2));
        ui.frame();

        let toggle = ui
            .accessibility
            .targets
            .iter()
            .find(|target| target.id == "settings/choice/bgm_ducking")
            .expect("music ducking toggle focus");
        let duck = ui
            .accessibility
            .targets
            .iter()
            .find(|target| {
                matches!(
                    target.action,
                    Action::Slider(settings_input::SliderTarget::Duck)
                )
            })
            .expect("music ducking slider focus");
        assert!(duck.name.starts_with("配音时音乐音量"), "{}", duck.name);
        assert!(duck.name.contains("75%"), "{}", duck.name);
        assert!(duck.rect[0] > toggle.rect[0]);
        assert!(
            !duck.name.contains("开启") && !duck.name.contains("关闭"),
            "{}",
            duck.name
        );
        assert!(
            !ui.accessibility
                .targets
                .iter()
                .any(|target| { target.id.starts_with("screen/text/audio_label") })
        );

        let visible: Vec<_> = ui
            .accessibility
            .targets
            .iter()
            .filter(|target| target.rect[2] > 0. && target.rect[3] > 0.)
            .collect();
        for pair in visible.windows(2) {
            let a = pair[0].rect;
            let b = pair[1].rect;
            assert!(
                a[1] < b[1] - 18. || (a[1] - b[1]).abs() <= 18. && a[0] <= b[0],
                "settings focus order is not screen order: {:?} then {:?}",
                pair[0].id,
                pair[1].id
            );
        }
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_settings_field_headings_and_audition_captions_are_unambiguous() {
        let (mut ui, path) = temporary_ui("a11y-field-heading-ownership");
        ui.settings.no_window_animation = true;
        let mut frame = Frame::default();
        frame.text(
            "retained_label",
            "保留音量",
            [100., 100., 150., 30.],
            18.,
            INK,
        );
        frame.text("other_toggle", "开启", [300., 100., 70., 30.], 18., INK);
        assert_eq!(
            Ui::settings_control_heading(&frame, "retained"),
            Some("保留音量".into())
        );
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(2));
        let frame = ui.frame();
        for (index, caption) in ["试听音乐", "试听语音", "试听音乐与语音"]
            .iter()
            .enumerate()
        {
            let id = format!("audio_preview{index}");
            assert_eq!(
                frame.text.iter().find(|text| text.id == id).unwrap().value,
                *caption
            );
            assert_eq!(
                ui.accessibility
                    .targets
                    .iter()
                    .find(|target| target.id == id)
                    .unwrap()
                    .name,
                *caption
            );
        }
        ui.perform(Action::SettingsTab(4));
        let mut guide = Frame::default();
        ui.buttons.clear();
        ui.draw_switch_guide(&mut guide);
        ui.accessibility_frame(&mut guide);
        assert_visible_words_reachable(&ui, &guide);
        assert!(ui.accessibility.page_notice.contains("Switch 按键说明"));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_icon_names_do_not_absorb_unrelated_text_inside_their_bounds() {
        let (mut ui, path) = temporary_ui("a11y-no-geometric-button-names");
        ui.view = View::Scenes;
        ui.buttons = vec![Button::new([100., 100., 200., 80.], Action::Back)];
        let mut frame = Frame::default();
        frame.text(
            "independent_note",
            "独立说明文字",
            [110., 110., 150., 25.],
            18.,
            INK,
        );
        ui.accessibility_frame(&mut frame);
        assert_eq!(
            ui.accessibility
                .targets
                .iter()
                .find(|target| target.id == "back")
                .unwrap()
                .name,
            "返回"
        );
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|target| target.id == "screen/text/independent_note"
                    && target.name == "独立说明文字")
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn timeline_tab_changes_regions_and_arrows_stay_inside_details() {
        let (mut ui, path) = temporary_ui("a11y-timeline-regions");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        let before = ui.director.snapshot();
        ui.accessibility_focus("timeline/tree");
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        ui.accessibility_focus("timeline/tree");
        ui.key_pressed(&Key::Named(NamedKey::Tab));
        assert_eq!(
            Ui::accessibility_timeline_region(ui.accessibility.focus.as_deref().unwrap()),
            1
        );
        ui.key_pressed(&Key::Named(NamedKey::Tab));
        assert!(
            ui.accessibility
                .focus
                .as_deref()
                .is_some_and(|id| Ui::accessibility_timeline_region(id) == 2)
        );
        for _ in 0..40 {
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
            let id = ui.accessibility.focus.as_deref().unwrap();
            assert_eq!(Ui::accessibility_timeline_region(id), 2);
        }
        ui.key_pressed(&Key::Named(NamedKey::Tab));
        assert_eq!(
            Ui::accessibility_timeline_region(ui.accessibility.focus.as_deref().unwrap()),
            0
        );
        ui.accessibility.shift = true;
        ui.key_pressed(&Key::Named(NamedKey::Tab));
        ui.accessibility.shift = false;
        assert_eq!(
            Ui::accessibility_timeline_region(ui.accessibility.focus.as_deref().unwrap()),
            2
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_title_enter_only_places_focus_before_activation() {
        let (mut ui, path) = temporary_ui("a11y-title-enter");
        ui.settings.no_window_animation = true;
        ui.title.elapsed_ms = 0;
        ui.frame();
        let before = ui.director.snapshot();
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::Title);
        assert_eq!(ui.director.snapshot(), before);
        assert!(ui.accessibility.focus.is_some());
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.title.pending.is_some() || ui.view != View::Title);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_status_names_follow_auto_skip_and_selected_settings_values() {
        let (mut ui, path) = temporary_ui("a11y-status-names");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.frame();
        ui.automatic = true;
        assert_eq!(
            ui.accessibility_state_name("auto", &Action::Auto, "自动阅读".into()),
            "自动阅读，已开启"
        );
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::SettingsTab(0));
        ui.frame();
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|t| t.name.contains("显示与画面"))
        );
        assert!(
            ui.accessibility
                .targets
                .iter()
                .any(|t| t.name.contains("已选中"))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_hold_skip_and_release_report_state_when_focus_is_on_a_tool() {
        use clannad_remake::accessibility::Effect;
        let (mut ui, path) = temporary_ui("a11y-held-state");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.accessibility_focus("history");
        ui.automatic = true;
        ui.accessibility_tick();
        ui.set_skip_held(true);
        ui.accessibility_test_complete_speech();
        let started = ui.accessibility.output.take_recorded();
        let spoken = started
            .into_iter()
            .filter_map(|effect| {
                if let Effect::Speak(text) = effect {
                    Some(text)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(
            spoken
                .iter()
                .any(|text| text == "自动阅读已关闭，快进已开启")
        );
        assert!(!ui.automatic);
        ui.set_skip_held(false);
        ui.accessibility_test_complete_speech();
        assert!(
            ui.accessibility
                .output
                .take_recorded()
                .iter()
                .any(|effect| matches!(effect, Effect::Speak(text) if text == "快进已关闭"))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_story_navigation_never_advances_and_history_text_only_reads() {
        let (mut ui, path) = temporary_ui("a11y-story-history");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        ui.frame();
        assert_eq!(ui.accessibility.focus.as_deref(), Some("play/body"));
        let before = ui.director.snapshot();
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("history"));
        assert_eq!(ui.director.snapshot(), before);
        assert!(!ui.accessibility_auto_ready());
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::History);
        ui.frame();
        assert!(matches!(
            ui.accessibility.current().map(|t| &t.action),
            Some(Action::HistoryRead(_))
        ));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::History);
        assert_eq!(ui.director.snapshot(), before);
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert!(ui.accessibility.current().is_some_and(|t| {
            matches!(t.action, Action::HistoryJump(_) | Action::HistoryVoice(_))
                || (matches!(t.action, Action::Ignore)
                    && t.id.ends_with("/voice")
                    && ui.accessibility.disabled.contains(&t.id)
                    && t.name.contains("不可用"))
        }));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_speech_orders_primary_language_before_secondary() {
        use crate::fonts::TextMode as M;
        assert_eq!(
            text::speech_languages(M::BilingualChinese),
            [FontTarget::Game, FontTarget::Japanese]
        );
        assert_eq!(
            text::speech_languages(M::BilingualJapanese),
            [FontTarget::Japanese, FontTarget::Game]
        );
        let (mut ui, path) = temporary_ui("a11y-language");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.menu.tick(2000, false);
        let chinese = ui.accessibility_body().unwrap();
        ui.settings.text_mode = M::BilingualChinese;
        assert!(ui.accessibility_body().unwrap().starts_with(&chinese));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_history_focus_survives_resize_without_loading_or_replaying() {
        let (mut ui, path) = temporary_ui("a11y-focus");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::History));
        ui.frame();
        let id = ui.accessibility.focus.clone();
        ui.cursor = (800., 200.);
        ui.frame();
        assert_eq!(ui.accessibility.focus, id);
        assert_eq!(ui.view, View::History);
        std::fs::remove_dir_all(path).ok();
    }
}

impl Ui {
    pub(crate) fn accessibility_input_blocked(&self) -> bool {
        self.native_window_active()
            || (cfg!(feature = "accessibility")
                && (self.accessibility.suspended || self.accessibility.native_screen))
    }

    pub(crate) fn accessibility_context(&mut self, active: bool, resources_ready: bool) {
        self.accessibility_suspend(!active || !resources_ready);
    }

    pub(super) fn accessibility_control_replaced(&mut self, old: &str, id: String) {
        self.accessibility
            .pending_controls
            .retain(|pending| pending != old);
        self.accessibility_control_changed(id);
    }

    pub(super) fn accessibility_control_changed(&mut self, id: String) {
        if cfg!(feature = "accessibility") && !self.accessibility.pending_controls.contains(&id) {
            self.accessibility.pending_controls.push(id);
            self.accessibility_feedback(0);
        }
    }

    pub(super) fn accessibility_pointer_action(&mut self, action: &Action) {
        let id = if matches!(action, Action::Advance) {
            self.accessibility
                .targets
                .iter()
                .find(|target| target.id == "play/body")
                .map(|target| target.id.clone())
        } else {
            self.accessibility_hit(self.cursor.0, self.cursor.1)
        };
        if cfg!(feature = "accessibility")
            && let Some(id) = id
        {
            self.accessibility_set_focus(id.clone(), true, false);
            self.accessibility_feedback(if self.accessibility.disabled.contains(&id) {
                1
            } else {
                0
            });
        }
    }

    fn accessibility_hit(&self, x: f32, y: f32) -> Option<String> {
        self.accessibility
            .targets
            .iter()
            .filter(|target| {
                target.rect[2] > 0. && target.rect[3] > 0. && contains(target.rect, (x, y))
            })
            .filter(|target| {
                // Virtual history targets remain in keyboard order while
                // outside the viewport. Touch exploration only hits the list.
                !(self.view == View::History
                    && target
                        .id
                        .strip_prefix("history/")
                        .and_then(|tail| tail.split('/').next())
                        .is_some_and(|index| index.parse::<usize>().is_ok()))
                    || self.accessibility_history_contains(x, y)
            })
            .min_by(|a, b| (a.rect[2] * a.rect[3]).total_cmp(&(b.rect[2] * b.rect[3])))
            .map(|target| target.id.clone())
    }

    fn accessibility_set_focus(&mut self, id: String, repeat: bool, announce: bool) {
        if self.view == View::Timeline
            && (self.accessibility.focus.as_ref().is_none_or(|old| {
                Self::accessibility_timeline_region(old) != Self::accessibility_timeline_region(&id)
            }))
        {
            self.accessibility.region_notice = true;
        }
        let changed = self.accessibility.focus.as_ref() != Some(&id);
        if !changed && !repeat {
            return;
        }
        if !self
            .accessibility
            .targets
            .iter()
            .any(|target| target.id == id)
        {
            return;
        }
        self.accessibility.pending_focus = None;
        if self.view == View::Play && id != "play/body" {
            self.accessibility.play_tools_requested = true;
        }
        if changed && id == "play/body" {
            self.accessibility.body_read = false;
        }
        if self.inputs.edit.is_some() {
            let tool = (0..2).find(|&index| {
                self.binding_tool_action(index)
                    .and_then(|action| action_semantic(&Action::Binding(action)))
                    .is_some_and(|(tool_id, _)| tool_id == id)
            });
            self.inputs.edit.as_mut().unwrap().focused_tool = tool;
        }
        self.accessibility.focus = Some(id);
        if changed && announce {
            self.accessibility_feedback(2);
        }
        if announce {
            self.accessibility_announce();
        } else {
            self.accessibility.focus_notice = true;
        }
    }

    fn accessibility_timeline_region_name(region: u8) -> &'static str {
        match region {
            0 => "左侧，剧情目录",
            1 => "中间，场景图",
            _ => "右侧，场景详情",
        }
    }

    pub(super) fn controller_swap_pending(&self) -> bool {
        false
    }
    pub(super) fn accessibility_capturing(&self) -> bool {
        false
    }
    pub fn accessibility_finish_setup(&mut self, speech: Output, origin: Instant, focused: bool) {
        self.accessibility.output = speech;
        self.accessibility.origin = origin;
        // The final verification notice stays in this channel when the setup
        // object is destroyed. Resume rebuilding the real game's focus scope.
        self.accessibility.external_suspended = !focused;
        self.accessibility.suspended = !focused;
        self.accessibility.scope.clear();
        self.accessibility.targets.clear();
        self.accessibility.focus = None;
        self.accessibility.body_read = false;
        self.accessibility.retain_next_scope_notice = true;
    }

    pub(crate) fn take_accessibility_signal(&mut self) -> Option<Signal> {
        self.accessibility.pending_signal.take()
    }
    pub(crate) fn accessibility_note_input(&mut self) {
        if cfg!(feature = "accessibility") {
            self.accessibility.activation_feedback = false;
            let now = self.accessibility.now();
            self.accessibility.output.speech.note_input(now);
        }
    }
    pub(crate) fn accessibility_native_screen(&mut self, active: bool) {
        if self.accessibility.native_screen == active {
            return;
        }
        self.accessibility.native_screen = active;
        self.accessibility.native_key = None;
        self.accessibility.native_hint.clear();
        self.accessibility.output.clear();
        self.accessibility.content_clock = None;
        if !active {
            self.accessibility.body_read = false;
            self.accessibility.notice_pending = true;
        }
    }
    pub(crate) fn accessibility_native_screen_active(&self) -> bool {
        self.accessibility.native_screen
    }
    pub(crate) fn accessibility_native_frame(
        &mut self,
        key: String,
        title: String,
        text: String,
        hint: String,
    ) {
        if !cfg!(feature = "accessibility") || self.accessibility.suspended {
            return;
        }
        let now = self.accessibility.now();
        self.accessibility.output.tick(now);
        let opening = self.accessibility.native_key.is_none();
        let changed_hint = self.accessibility.native_hint != hint;
        let next = (key, text);
        if self.accessibility.native_key.as_ref() != Some(&next) || changed_hint {
            let kind = if self
                .accessibility
                .native_key
                .as_ref()
                .is_some_and(|old| old.0 == next.0)
            {
                0
            } else {
                2
            };
            self.accessibility_feedback(kind);
            let content = [
                if opening { title } else { String::new() },
                next.1.clone(),
                if changed_hint {
                    hint.clone()
                } else {
                    String::new()
                },
            ]
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("，");
            self.accessibility.answer(content);
            self.accessibility.native_key = Some(next);
            self.accessibility.native_hint = hint;
        }
    }
    pub fn take_accessibility_vibration(&mut self) -> Option<u32> {
        self.accessibility.vibration.take()
    }
    pub(crate) fn accessibility_setup_feedback(&mut self, kind: u8, gamepad: bool) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        self.accessibility_note_input();
        let _ = gamepad;
        self.audio.apply_settings(&self.settings.audio);
        #[cfg(not(test))]
        self.audio.open_feedback_device();
        self.accessibility_emit_feedback(kind);
        if !gamepad {
            self.accessibility.vibration = None;
        }
    }
    pub(super) fn accessibility_feedback(&mut self, kind: u8) {
        if self.accessibility.suspended {
            return;
        }
        self.accessibility_emit_feedback(kind);
    }
    pub(super) fn accessibility_emit_feedback(&mut self, kind: u8) {
        use clannad_remake::accessibility::feedback::Feedback;
        let feedback = Feedback::from_kind(kind);
        if !cfg!(feature = "accessibility")
            || (feedback.activation()
                && std::mem::replace(&mut self.accessibility.activation_feedback, true))
        {
            return;
        }
        self.audio.accessibility_feedback(feedback.sound_kind());
        #[cfg(target_os = "horizon")]
        {
            self.accessibility.vibration = Some(
                feedback
                    .milliseconds(clannad_remake::accessibility::feedback::HapticDevice::Mobile),
            );
        }
    }
    pub fn accessibility_touch(
        &mut self,
        id: u64,
        phase: gesture::Phase,
        x: f32,
        y: f32,
    ) -> Signal {
        let now = self.accessibility.now();
        if matches!(phase, gesture::Phase::Start) {
            self.accessibility.explored = None;
            self.accessibility.touch_target = None;
            self.accessibility_note_input();
        }
        let actions = self.accessibility.gestures.update(id, phase, x, y, now);
        let mut signal = Signal::None;
        for action in actions {
            signal = self.accessibility_gesture(action);
        }
        signal
    }
    pub(super) fn accessibility_focus(&mut self, id: &str) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        if id.starts_with("archive/slot/") {
            self.accessibility.pending_focus = Some(id.into());
            self.frame();
        } else {
            self.accessibility.pending_focus = None;
            self.accessibility_refresh();
            self.accessibility_select(id.to_owned(), true);
        }
    }
    pub(super) fn accessibility_request_focus(&mut self, id: String) {
        if cfg!(feature = "accessibility") {
            self.accessibility.pending_focus = Some(id);
        }
    }
    pub(super) fn accessibility_slider_name(target: settings_input::SliderTarget) -> String {
        use settings_input::SliderTarget as S;
        match target {
            S::ArtComparison => "图片对比".into(),
            S::TextSpeed => "文字速度".into(),
            S::Opacity => "对话框不透明度".into(),
            S::Duck => "配音时音乐音量".into(),
            S::Audio(bus) => format!("{}音量", Self::accessibility_audio_name(bus)),
            S::Character(i) => format!("角色{}音量", i + 1),
            S::FontSize(_) => "字号".into(),
            S::FontColor(..) => "颜色分量".into(),
        }
    }
    fn accessibility_audio_name(bus: crate::audio::AudioBus) -> &'static str {
        use crate::audio::AudioBus as B;
        match bus {
            B::Master => "总",
            B::Music => "音乐",
            B::Voice => "语音",
            B::Effects => "音效",
            B::System => "系统音效",
            B::Movie => "影片",
        }
    }
    pub(super) fn accessibility_setting_name(change: &settings::SettingChange) -> String {
        use settings::SettingChange as S;
        match change {
            S::ArtComparison(_) => "图片对比",
            S::InstantText => "瞬间显示文字",
            S::CleanReading => "纯净阅读模式",
            S::ShowDate => "显示日期",
            S::SkipUnread => "快进未读",
            S::MarkChoices => "标记已选选项",
            S::WheelAdvance => "滚轮推进",
            S::ClickSkipTransitions => "点击跳过转场",
            S::ReduceCpu => "降低处理器使用",
            S::HdArt => "高清画面",
            #[cfg(target_os = "android")]
            S::ImportHdArt => "导入高清素材",
            #[cfg(target_os = "android")]
            S::ReaderHandoff => "系统读屏触摸浏览交接",
            S::OriginalArt(_) => "原版画面",
            S::Fullscreen(_) => "全屏",
            S::NoWindowAnimation => "关闭窗口动画",
            S::AudioEnabled(bus) => return format!("{}开关", Self::accessibility_audio_name(*bus)),
            S::BgmDucking => "配音时降低音乐",
            S::MuteUnfocused => "失焦静音",
            S::ContinueVoice => "换句后继续配音",
            S::WaitForVoice => "朗读正文前等待配音",
            S::CharacterEnabled(i) => return format!("角色{}语音", i + 1),
            S::AutoSpeed(_) => "自动阅读速度",
            S::TransitionSpeed(_) => "演出速度",
            S::TextSpeed(_) => "文字速度",
            S::WindowOpacity(_) => "对话框不透明度",
            S::DuckVolume(_) => "配音时音乐音量",
            S::AudioVolume(bus, _) => {
                return format!("{}音量", Self::accessibility_audio_name(*bus));
            }
            S::CharacterVolume(i, _) => return format!("角色{}音量", i + 1),
            S::FontSize(..) => "字号",
            S::FontColor(..) => "颜色",
        }
        .into()
    }
    pub(super) fn accessibility_notify(&mut self, text: &str) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        if self.accessibility.suspended {
            self.accessibility.pending_notification = Some(text.to_owned());
        } else if !self.accessibility.refreshing {
            // Only the first result of an actual input interrupts. Async job
            // completion and other later status notifications wait in order.
            let now = self.accessibility.now();
            self.accessibility.output.respond(text, now);
        }
    }
    pub(super) fn accessibility_new_line(&mut self) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        let a = &mut self.accessibility;
        a.output.cancel_normal();
        a.body_read = false;
        a.line_changed = true;
        a.play_tools_requested = false;
    }
    fn accessibility_body(&self) -> Option<String> {
        if self.view != View::Play
            || self.hidden
            || !self.director.is_message()
            || self.director.state.effects.message_clear
            || self.menu.closing()
            || self.director.state.window.opacity(self.director.now_ms) <= 0.
            || !self.director.choice_options().is_empty()
        {
            return None;
        }
        let node = self.engine.node();
        Some(
            text::speech_languages(self.settings.text_mode)
                .iter()
                .filter_map(|target| {
                    let japanese = *target == FontTarget::Japanese;
                    let text =
                        self.resolve_node_names(node, text::source_text(node, *target), japanese);
                    if text.trim().is_empty() {
                        return None;
                    }
                    let name = self.resolve_node_names(
                        node,
                        if japanese {
                            node.speaker_japanese()
                        } else {
                            &node.speaker
                        },
                        japanese,
                    );
                    Some(if name.is_empty() {
                        text
                    } else {
                        format!("{name}，{text}")
                    })
                })
                .collect::<Vec<_>>()
                .join("，"),
        )
    }
    pub(super) fn accessibility_tick(&mut self) {
        if self.accessibility.native_screen {
            return;
        }
        if !cfg!(feature = "accessibility")
            || self.accessibility.suspended
            || self.accessibility.refreshing
        {
            return;
        }
        let now = self.accessibility.now();
        self.accessibility_report_play_state();
        #[cfg(target_os = "android")]
        for touch in crate::android_bridge::take_accessible_touch() {
            self.accessibility_target_touch(touch);
        }
        let actions = self.accessibility.gestures.tick(now);
        for action in actions {
            let signal = self.accessibility_gesture(action);
            if !matches!(signal, Signal::None) {
                self.accessibility.pending_signal = Some(signal);
            }
        }
        self.accessibility.output.tick(now);
        if self.accessibility.output.take_failure() {
            self.toast = Some((
                "无障碍朗读通道不可用，请检查读屏或系统语音服务。自动阅读不会永久等待。".into(),
                Instant::now(),
            ));
        }
        if self.view == View::Play && !self.hidden && !self.is_fast_forwarding() {
            for (key, text) in content::events(self) {
                if self.accessibility.content_seen.insert(key.clone()) {
                    let epoch = self.accessibility.content_epoch;
                    self.accessibility.output.subtitle(epoch, key, text, now);
                }
            }
            self.accessibility.content_clock = Some(self.director.now_ms);
        }
        if self.accessibility.focus.as_deref() == Some("play/body")
            && !self.accessibility.body_read
            && !self.skipping
            && !self.skip_held
            && let Some(text) = self.accessibility_body()
        {
            let voice = if self.director.state.effects.message_voice_bound {
                self.director.state.effects.message_voice.as_deref()
            } else {
                self.engine.node().voice.as_deref()
            };
            let waiting = self.audio.speaking()
                || voice.is_some_and(|id| {
                    self.deferred_voice.as_deref() == Some(id) || self.audio.speaking_clip(id)
                });
            if (!self.settings.accessibility_wait_for_voice || !waiting)
                && !(self.automatic && self.accessibility.output.speech.busy())
            {
                self.accessibility.body_read = true;
                self.accessibility.answer(text);
            }
        }
    }
    pub(super) fn accessibility_auto_ready(&self) -> bool {
        !cfg!(feature = "accessibility")
            || (!self.accessibility.native_screen
                && !self.accessibility.suspended
                && self.accessibility.focus.as_deref() == Some("play/body")
                && self.accessibility.body_read
                && !self.accessibility.output.speech.busy())
    }
    pub(super) fn accessibility_resume_auto(&mut self) {
        if cfg!(feature = "accessibility") && self.accessibility_body().is_some() {
            self.accessibility.pending_focus = Some("play/body".into());
            self.accessibility.body_read = false;
        }
    }
    pub(super) fn accessibility_keep_reading_controls(&mut self) {
        if cfg!(feature = "accessibility")
            && self.view == View::Play
            && self.settings.clean_reading
            && self.accessibility.current().is_some_and(|target| {
                matches!(
                    target.action,
                    Action::Open(_) | Action::Replay | Action::Auto | Action::Skip
                )
            })
        {
            self.reading.reveal_toolbar();
        }
    }
    pub(super) fn accessibility_report_play_state(&mut self) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        let state = (self.automatic, self.is_fast_forwarding());
        let previous = std::mem::replace(&mut self.accessibility.reported_play_state, state);
        if self.view != View::Play {
            return;
        }
        if previous != state {
            // Shortcuts and hold/release share the same transition as buttons.
            // The per-input guard prevents a second activation pulse.
            self.accessibility_feedback(if self.skip_held { 3 } else { 0 });
        }
        let mut changes = Vec::new();
        if previous.0 != state.0 {
            changes.push(if state.0 {
                "自动阅读已开启"
            } else {
                "自动阅读已关闭"
            });
        }
        if previous.1 != state.1 {
            changes.push(if state.1 {
                "快进已开启"
            } else {
                "快进已关闭"
            });
        }
        if !changes.is_empty() {
            self.accessibility.answer(changes.join("，"));
        }
    }
    #[cfg(test)]
    pub(super) fn accessibility_test_complete_speech(&mut self) {
        let mut now = self.accessibility.now();
        for _ in 0..100 {
            if !self.accessibility.output.speech.busy() {
                return;
            }
            now += 600_000;
            self.accessibility.output.tick(now);
        }
        assert!(
            !self.accessibility.output.speech.busy(),
            "test speech queue did not finish"
        );
    }
    #[cfg(test)]
    pub(super) fn accessibility_test_focus_action(&mut self, matches: impl Fn(&Action) -> bool) {
        self.frame();
        let count = self.accessibility.targets.len();
        for _ in 0..=count {
            if self
                .accessibility
                .current()
                .is_some_and(|target| matches(&target.action))
            {
                return;
            }
            self.key_pressed(&Key::Named(NamedKey::Tab));
        }
        panic!("requested control is absent from keyboard focus navigation");
    }
    pub(super) fn accessibility_before_action(&mut self, action: &Action) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        if matches!(
            action,
            Action::Jump(_)
                | Action::Rollback
                | Action::Load(_)
                | Action::HistoryJump(_)
                | Action::Start(_)
                | Action::StartAfterStory
                | Action::Skip
                | Action::ToggleDialogue
                | Action::Open(_)
                | Action::Back
                | Action::CloseHistory
        ) {
            let a = &mut self.accessibility;
            a.pending_focus = None;
            a.output.clear();
            if !matches!(
                action,
                Action::Open(_) | Action::Back | Action::CloseHistory
            ) {
                a.play_tools_requested = false;
                a.content_seen.clear();
                a.content_clock = None;
                a.content_epoch = a.content_epoch.wrapping_add(1);
            }
        }
    }
    pub fn accessibility_suspend(&mut self, suspended: bool) {
        self.accessibility.external_suspended = suspended;
        self.accessibility_update_suspension();
    }
    pub(super) fn accessibility_update_suspension(&mut self) {
        let suspended = self.accessibility.external_suspended || self.native_window_active();
        if !cfg!(feature = "accessibility") {
            return;
        }
        if self.accessibility.suspended == suspended {
            return;
        }
        let a = &mut self.accessibility;
        a.suspended = suspended;
        a.output.clear();
        a.content_clock = None;
        a.body_read = false;
        a.vibration = None;
        a.pending_signal = None;
        a.pending_controls.clear();
        a.touch_target = None;
        let releases = a.gestures.cancel();
        // Cancellation is cleanup, not new input: the suspended input gate
        // deliberately rejects gestures, including the recognizer's release.
        if releases.contains(&gesture::Action::SkipHoldEnd) {
            self.set_skip_held(false);
        }
        if !suspended {
            // Only replay a notification still displayed by the game. Coalesce
            // older background results, and keep it behind the restored focus.
            let notification = self
                .accessibility
                .pending_notification
                .take()
                .filter(|text| {
                    self.toast.as_ref().is_some_and(|(visible, since)| {
                        visible == text && since.elapsed() < toast::LIFETIME
                    })
                });
            self.accessibility_refresh();
            self.accessibility_announce();
            if let Some(text) = notification {
                let now = self.accessibility.now();
                self.accessibility.output.automatic(text, now);
            }
        }
    }
    pub(super) fn accessibility_frame(&mut self, frame: &mut Frame) {
        if self.accessibility.native_screen {
            return;
        }
        if !cfg!(feature = "accessibility") {
            return;
        }
        self.accessibility_update_suspension();
        if menu::is_menu(self.view) && !self.menu.pointer_ready() {
            let a = &mut self.accessibility;
            if let Some(focus) = a.focus.take() {
                a.saved.insert(a.scope.clone(), focus);
            }
            a.targets.clear();
            return;
        }
        let mut targets = vec![];
        let gallery_picker = self.view == View::CgGallery
            && self.buttons.iter().any(|button| {
                matches!(button.action, Action::Gallery(cg_gallery::Control::Dismiss))
            });
        let history_language_picker = self.view == View::History
            && self
                .buttons
                .iter()
                .any(|button| matches!(button.action, Action::HistoryLanguage(_)));
        // Use the renderer's foreground boundary: popup labels must not absorb
        // text from the covered album, even when their rectangles overlap.
        let foreground_start = frame.accessible_modal_start.unwrap_or_else(|| {
            if gallery_picker || history_language_picker {
                frame.overlay_start.map_or(0, |(_, text)| text)
            } else {
                0
            }
        });
        self.accessibility.disabled.clear();
        let previous_notice = std::mem::take(&mut self.accessibility.page_notice);
        let modal = frame.accessible_modal_start.is_some();
        if !modal && let Some(name) = self.accessibility_body() {
            targets.push(Target {
                id: "play/body".into(),
                name,
                rect: self.accessibility.body_rect.unwrap_or([0.; 4]),
                action: Action::Advance,
            });
        } else if !modal && self.view == View::Play && self.hidden {
            targets.push(Target {
                id: "play/show".into(),
                name: "显示对话框".into(),
                rect: [0., 0., 1280., 720.],
                action: Action::ToggleDialogue,
            });
        }
        for b in &self.buttons {
            if !b.focusable {
                continue;
            }
            if b.rect[2] <= 0. || b.rect[3] <= 0. {
                continue;
            }
            if b.rect[2] > 1200. && b.rect[3] > 650. {
                continue;
            }
            if self.view == View::Timeline
                && let Some(target) = self.timeline.accessible_graph_target(b)
            {
                if !targets.iter().any(|old| old.id == target.id) {
                    targets.push(target);
                }
                continue;
            }
            let semantic = b.semantic.clone().or_else(|| {
                if let Action::Gallery(control) = &b.action {
                    self.accessibility_gallery_control(control)
                } else {
                    action_semantic(&b.action)
                }
            });
            if let Some((mut id, name)) = semantic {
                if matches!(
                    b.action,
                    Action::Binding(
                        BindingAction::Cancel | BindingAction::Remove | BindingAction::Confirm
                    )
                ) {
                    // Some native layouts name these by tool position, while
                    // others use unnamed buttons. Keep the action identity
                    // canonical and retain the caption actually drawn there.
                    if let Some((action_id, _)) = action_semantic(&b.action) {
                        id = action_id;
                    }
                }
                if self.view == View::Settings
                    && let Some(group) =
                        self.accessibility.choice_groups.iter().find(|group| {
                            id == group.id || id.starts_with(&format!("{}/", group.id))
                        })
                {
                    let group_id = format!("settings/choice/{}", group.id);
                    if !targets.iter().any(|t| t.id == group_id) {
                        if let Some((caption, _)) = group.choices.get(group.selected) {
                            let unavailable = group
                                .choices
                                .iter()
                                .all(|(_, action)| matches!(action, Action::Ignore));
                            if unavailable {
                                self.accessibility.disabled.insert(group_id.clone());
                            }
                            targets.push(Target {
                                id: group_id,
                                name: format!(
                                    "{}，{}{}{}",
                                    group.heading,
                                    caption,
                                    if unavailable { "，不可用" } else { "" },
                                    if group.id == "art_style" {
                                        layout::foreground_text(frame, 0)
                                            .find(|text| text.id == "original_art_status")
                                            .map(|text| format!("，{}", text.value))
                                            .unwrap_or_default()
                                    } else {
                                        String::new()
                                    }
                                ),
                                rect: group.rect,
                                action: group.activate.clone(),
                            });
                        }
                    }
                    continue;
                }
                let name = clannad_remake::accessibility::speech::clean(&name);
                let name = if name.chars().any(char::is_alphanumeric) {
                    name
                } else if let Some((_, name)) = action_semantic(&b.action) {
                    name
                } else {
                    continue;
                };
                let name = if b.enabled {
                    self.accessibility_state_name(&id, &b.action, name)
                } else {
                    self.accessibility.disabled.insert(id.clone());
                    format!("{name}，不可用")
                };
                if targets.iter().all(|t| t.id != id) && !name.trim().is_empty() {
                    targets.push(Target {
                        id: id.clone(),
                        name: name.clone(),
                        rect: b.rect,
                        action: b.action.clone(),
                    });
                }
            }
        }
        #[cfg(target_os = "android")]
        if !modal {
            self.accessibility_subscreen_targets(&mut targets);
        }
        if !modal
            && self.view == View::Play
            && !targets.iter().any(|target| target.id == "play/date")
        {
            for text in layout::foreground_text(frame, 0)
                .filter(|text| text.id == "chapter" && text.color[3] > 0)
            {
                targets.push(Target {
                    id: "play/date".into(),
                    name: text.value.clone(),
                    rect: text.rect,
                    action: Action::Ignore,
                });
            }
        }
        if self.view == View::History && !modal {
            let mut rows = self.accessibility_history_targets();
            targets.retain(|target| !rows.iter().any(|row| row.id == target.id));
            rows.append(&mut targets);
            targets = rows;
        }
        if self.view == View::MusicRoom && !modal {
            let mut tracks = self.accessibility_music_targets();
            tracks.append(&mut targets);
            targets = tracks;
        }
        if self.view == View::CgGallery && !modal {
            let mut groups = self.accessibility_gallery_targets();
            targets.retain(|t| !groups.iter().any(|g| g.id == t.id));
            groups.append(&mut targets);
            targets = groups;
            if gallery_picker {
                targets.retain(|t| {
                    matches!(
                        t.action,
                        Action::Gallery(
                            cg_gallery::Control::Choose(..) | cg_gallery::Control::Person(_)
                        )
                    )
                });
            }
        }
        if self.view == View::Achievements && !modal {
            let mut rows = self.accessibility_achievement_targets();
            targets.retain(|t| {
                !matches!(
                    t.action,
                    Action::Achievement(achievements::Control::Pick(_))
                )
            });
            rows.append(&mut targets);
            targets = rows;
        }
        if !modal && self.view == View::Timeline && !self.timeline.accessible_details_open() {
            targets.push(Target {
                id: "timeline/details/empty".into(),
                name: "当前没有打开的场景详情，请先选择场景并确认查看详情".into(),
                rect: [0.; 4],
                action: Action::Ignore,
            });
        }
        if self.view == View::Timeline && !modal {
            let mut status = Target {
                id: "timeline/graph/status".into(),
                name: String::new(),
                rect: [0.; 4],
                action: Action::Ignore,
            };
            for text in layout::foreground_text(frame, 0).filter(|text| {
                text.color[3] > 0
                    && matches!(text.id.as_str(), "tl-count" | "tl-node-word" | "tl-visited")
            }) {
                if status.name.is_empty() {
                    status.rect = text.rect;
                }
                layout::merge_text(&mut status, text);
            }
            if !status.name.is_empty() {
                targets.push(status);
            }
        }
        if !modal && self.view == View::Settings && self.settings_tab == 3 {
            for (i, character) in crate::audio::VOICE_CHARACTERS.iter().enumerate() {
                if !targets
                    .iter()
                    .any(|t| matches!(t.action,Action::SelectVoice(index) if index==i))
                {
                    targets.push(Target {
                        id: format!("voice/select/{i}"),
                        name: self.accessibility_state_name(
                            &format!("voice/select/{i}"),
                            &Action::SelectVoice(i),
                            character.name.into(),
                        ),
                        rect: [0.; 4],
                        action: Action::SelectVoice(i),
                    });
                }
            }
        }
        // An active choice owns focus. The underlying message must not be confirmed.
        if self.view == View::Play && !self.director.choice_options().is_empty() {
            targets.retain(|t| matches!(t.action, Action::Choice(_)));
        }
        let mut scope = self.accessibility_scope();
        if !scope.ends_with("/confirm") && targets.iter().any(|t| t.id.starts_with("confirm/")) {
            scope.push_str("/confirm");
        }
        if modal
            && self.art_editor.is_none()
            && !self.updates.open()
            && !scope.ends_with("/confirm")
            && !gallery_picker
            && !history_language_picker
            && self.font_color_picker.is_none()
        {
            // The draw-owned boundary is the authority, including dialogs
            // that have no confirmation action or page-specific ID family.
            let id = layout::foreground_text(frame, foreground_start)
                .next()
                .map_or("empty", |text| text.id.as_str());
            scope.push_str(&format!("/modal/{id}"));
        }
        if scope.ends_with("/confirm") {
            targets.retain(|t| t.id.starts_with("confirm/"));
            targets.sort_by_key(|t| t.id != "confirm/false");
        }
        if !scope.ends_with("/confirm") {
            let mut status = Target {
                id: "screen/status".into(),
                name: String::new(),
                rect: [0.; 4],
                action: Action::Ignore,
            };
            for text in layout::foreground_text(frame, foreground_start)
                .filter(|text| text.color[3] > 0 && frame.accessible_status.contains(&text.id))
            {
                if status.name.is_empty() {
                    status.rect = text.rect;
                }
                layout::merge_text(&mut status, text);
            }
            if !status.name.is_empty() {
                targets.push(status);
            }
        }
        // Reuse each widget's visible label and value as one hit area. A label
        // that has already supplied the widget name must not become another stop.
        for text in
            layout::foreground_text(frame, foreground_start).filter(|text| text.color[3] > 0)
        {
            if let Some(target) = targets
                .iter_mut()
                .find(|target| layout::owns_text(target, text))
            {
                layout::merge_text(target, text);
            }
        }
        if self.view != View::Play {
            // These are the original strings supplied to the renderer, before
            // shaping. Include page headings, instructions, status and previews
            // that do not already belong to a named control.
            let mut content = Vec::new();
            let spoken_names: Vec<_> = targets
                .iter()
                .map(|target| clannad_remake::accessibility::speech::clean(&target.name))
                .collect();
            for text in layout::foreground_text(frame, foreground_start) {
                if self.font_color_picker.is_some() && !text.id.starts_with("color_") {
                    continue;
                }
                let timeline_list_text = self.view == View::Timeline
                    && matches!(
                        text.id.as_str(),
                        "tl-results" | "tl-results-count" | "tl-empty-results" | "tl-shield-note"
                    );
                if scope.ends_with("/confirm")
                    && !modal
                    && !text.id.starts_with("confirm")
                    && !(self.controller_swap_pending()
                        && matches!(text.id.as_str(), "pc_pad_hint" | "pc_capture_tip"))
                {
                    continue;
                }
                let [x, y, w, h] = text.rect;
                let [left, top, width, height] = [0., 0., 1280., 720.];
                if text.color[3] == 0
                    || w <= 0.
                    || h <= 0.
                    || x + w <= left
                    || y + h <= top
                    || x >= left + width
                    || y >= top + height
                    || text.clip.is_some_and(|[cx, cy, cw, ch]| {
                        x + w <= cx || x >= cx + cw || y + h <= cy || y >= cy + ch
                    })
                {
                    continue;
                }
                if self.view == View::Timeline && text.id.starts_with("timeline/tree/") {
                    // A tree's visible rows belong to the native composite;
                    // its own navigation exposes every expanded hierarchy item.
                    continue;
                }
                if self.view == View::Settings && text.id == "original_art_status" {
                    continue;
                }
                if self.view == View::Settings
                    && self.accessibility.choice_groups.iter().any(|g| {
                        text.id.strip_prefix(&g.id).is_some_and(|tail| {
                            !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit())
                        })
                    })
                {
                    continue;
                }
                let name = clannad_remake::accessibility::speech::clean(&text.value);
                let id = if timeline_list_text {
                    format!("timeline/list/text/{}", text.id)
                } else if self.view == View::Timeline
                    && self.timeline.accessibility_detail_text(text.rect)
                {
                    format!("timeline/details/text/{}", text.id)
                } else if scope.ends_with("/confirm") {
                    format!("confirm/text/{}", text.id)
                } else {
                    format!("screen/text/{}", text.id)
                };
                let center = (x + w * 0.5, y + h * 0.5);
                let covered = targets.iter().zip(&spoken_names).any(|(target, spoken)| {
                    if target.id == "screen/status" {
                        return frame.accessible_status.contains(&text.id);
                    }
                    if layout::owns_text(target, text) {
                        return true;
                    }
                    if !spoken.contains(&name) {
                        return false;
                    }
                    let same_widget = target.id == text.id;
                    same_widget || contains(target.rect, center) || scope.ends_with("/confirm")
                });
                if name.is_empty()
                    || !name.chars().any(char::is_alphanumeric)
                    || targets.iter().any(|target| {
                        target.id.strip_prefix("timeline/details/text/") == Some(text.id.as_str())
                    })
                    || covered
                    || content.iter().any(|target: &Target| target.id == id)
                {
                    continue;
                }
                content.push(Target {
                    id,
                    name,
                    rect: text.rect,
                    action: Action::Ignore,
                });
            }
            content.sort_by(|a, b| {
                a.rect[1]
                    .total_cmp(&b.rect[1])
                    .then(a.rect[0].total_cmp(&b.rect[0]))
            });
            if scope.ends_with("/confirm") {
                targets.extend(content);
            } else {
                content.extend(targets);
                targets = content;
            }
            let modal = scope.ends_with("/confirm");
            let heading_level = |id: &str| {
                layout::foreground_text(frame, 0)
                    .find(|text| text.id == id)
                    .and_then(|text| text.accessible_heading)
                    .or_else(|| layout::heading_level(self.view, id))
            };
            let is_page_title = |id: &str| heading_level(id) == Some(0);
            let is_notice = |id: &str| {
                if self.inputs.edit.is_some()
                    && matches!(id, "keyboard_detail" | "keyboard_detail_key")
                {
                    return true;
                }
                if modal {
                    frame.accessible_modal_start.is_some()
                        || id == "panel_heading"
                        || id == "reset_heading"
                        || id.starts_with("confirm")
                        || (self.controller_swap_pending()
                            && matches!(id, "pc_pad_hint" | "pc_capture_tip"))
                } else {
                    heading_level(id).is_some()
                }
            };
            let mut notice_text: Vec<_> = layout::foreground_text(frame, foreground_start)
                .filter(|text| {
                    text.color[3] > 0
                        && (self.font_color_picker.is_none() || text.id.starts_with("color_"))
                        && is_notice(&text.id)
                        && !(modal
                            && text.id == "panel_heading"
                            && layout::foreground_text(frame, 0).any(|item| {
                                item.id == "reset_heading" || item.id == "confirm_archive"
                            }))
                        && !targets.iter().any(|target| {
                            (!matches!(target.action, Action::Ignore)
                                || self.accessibility.disabled.contains(&target.id))
                                && (layout::owns_text(target, text)
                                    || target.name
                                        == clannad_remake::accessibility::speech::clean(&text.value))
                        })
                })
                .collect();
            notice_text.sort_by(|a, b| {
                is_page_title(&b.id).cmp(&is_page_title(&a.id)).then(
                    a.rect[1]
                        .total_cmp(&b.rect[1])
                        .then(a.rect[0].total_cmp(&b.rect[0])),
                )
            });
            let mut notices = Vec::new();
            for text in notice_text {
                let name = clannad_remake::accessibility::speech::clean(&text.value);
                if !notices.contains(&name) {
                    notices.push(name);
                }
            }
            targets.retain(|target| {
                if modal {
                    !matches!(target.action, Action::Ignore)
                        || self.accessibility.disabled.contains(&target.id)
                } else {
                    !is_notice(target.id.rsplit('/').next().unwrap_or_default())
                }
            });
            self.accessibility.page_notice = notices.join("，");
            if previous_notice != self.accessibility.page_notice
                && !self.accessibility.page_notice.is_empty()
            {
                self.accessibility.notice_pending = true;
            }
            if (self.view != View::History || history_language_picker)
                && self.view != View::Timeline
            {
                let list_top = self
                    .buttons
                    .iter()
                    .filter(|button| {
                        matches!(
                            button.action,
                            Action::Gallery(cg_gallery::Control::Group(_))
                                | Action::Music(music_room::Control::Track(_))
                                | Action::Achievement(achievements::Control::Pick(_))
                                | Action::SelectVoice(_)
                        )
                    })
                    .map(|button| button.rect[1])
                    .min_by(f32::total_cmp);
                layout::screen_order(&mut targets, list_top);
            }
            if self.view == View::Timeline {
                // Order every region by the same visible rows as other pages.
                // In particular, detail buttons must not retain draw-call order
                // (read/close are painted before the voice and favorite buttons).
                layout::screen_order(&mut targets, None);
                targets.sort_by_key(|target| Self::accessibility_timeline_region(&target.id));
            }
        }
        let mut binding_capture_focus = None;
        if self.view == View::Settings && self.settings_tab == 4 {
            // Retain the screen order above, including footer controls. Moving
            // entire ID families after unrelated controls can put the footer
            // before the binding rows that are visibly above it.
            if let Some(edit) = &self.inputs.edit {
                let capture_focus = edit.focused_tool.and_then(|index| {
                    let action = self.binding_tool_action(index)?;
                    action_semantic(&Action::Binding(action)).map(|(id, _)| id)
                });
                targets.retain(|t| {
                    matches!(
                        t.action,
                        Action::Binding(
                            BindingAction::Input(_)
                                | BindingAction::Cancel
                                | BindingAction::Remove
                                | BindingAction::Confirm
                        )
                    ) || t.id.contains("keyboard_detail")
                });
                binding_capture_focus = capture_focus;
            }
        }
        let update_focus = self.accessibility_updates_control();
        let a = &mut self.accessibility;
        let old_index = a
            .targets
            .iter()
            .position(|target| Some(&target.id) == a.focus.as_ref());
        let old_name = a.current().map(|target| target.name.clone());
        let changed = scope != a.scope;
        if changed {
            // Keep an explicit request for a newly drawn control, such as the
            // first guide paragraph. Reused IDs still belong to the old scope;
            // confirmations always enter on their safe default action.
            let new_scope_request = a.pending_focus.as_ref().is_some_and(|id| {
                !scope.ends_with("/confirm")
                    && targets.iter().any(|target| &target.id == id)
                    && !a.targets.iter().any(|target| &target.id == id)
            });
            if !new_scope_request {
                a.pending_focus = None;
            }

            let natural_end =
                a.scope.starts_with("Play") && matches!(self.view, View::Title | View::End);
            if let Some(id) = a.focus.take() {
                a.saved.insert(a.scope.clone(), id);
            }
            a.scope = scope;
            a.notice_pending = true;
            a.regions.clear();
            a.live_status.clear();
            a.live_announced.clear();
            a.region_notice = self.view == View::Timeline;
            a.focus = a.saved.get(&a.scope).cloned();
            if let Some(control) = update_focus {
                a.focus = Some(control.id());
            }
            if a.focus.is_none()
                && let Some(control) = self
                    .art_editor
                    .as_ref()
                    .and_then(art_editor::Editor::default_control)
            {
                a.focus = targets.iter().find(|target| {
                    matches!(target.action, Action::Customize(candidate) if candidate == control)
                }).map(|target| target.id.clone());
            }
            if self.view == View::Title {
                a.focus = Some(format!("title/{}", self.title.selection));
            }
            if self.view == View::Timeline && a.focus.is_none() {
                a.focus = self.timeline.accessible_list_focus();
            }
            if a.scope.ends_with("/confirm") {
                // Select the safe action explicitly: visual ordering may put
                // the affirmative button first, especially in settings.
                let default = if self.panel.hd_quality.is_some() && self.settings.hd_art {
                    "confirm/true"
                } else {
                    "confirm/false"
                };
                a.focus = targets
                    .iter()
                    .find(|target| target.id == default)
                    .map(|target| target.id.clone());
            }
            if a.retain_next_scope_notice {
                a.retain_next_scope_notice = false;
            } else if natural_end {
                a.output.cancel_normal();
            } else {
                a.output.clear();
            }
            a.body_read = false;
            if self.view == View::History && a.focus.is_none() {
                a.focus = targets
                    .iter()
                    .rev()
                    .find(|t| matches!(t.action, Action::HistoryRead(_)))
                    .map(|t| t.id.clone());
            }
        }
        if a.line_changed && self.view == View::Play && targets.iter().any(|t| t.id == "play/body")
        {
            a.focus = Some("play/body".into());
            a.line_changed = false;
        }
        let previous = a.focus.clone();
        a.targets = targets;
        if let Some(id) = binding_capture_focus {
            a.focus = Some(id);
        }
        if let Some(id) = &a.pending_focus {
            if a.targets.iter().any(|target| &target.id == id) {
                a.focus = a.pending_focus.take();
            } else {
                a.focus = None;
            }
        }
        if a.current().is_none() {
            a.focus = if a.pending_focus.is_some()
                || (self.view == View::Play
                    && a.line_changed
                    && !a
                        .targets
                        .iter()
                        .any(|t| matches!(t.action, Action::Choice(_))))
            {
                None
            } else {
                let regional = if self.view == View::Timeline {
                    previous.as_ref().and_then(|id| {
                        let region = Self::accessibility_timeline_region(id);
                        a.targets
                            .iter()
                            .find(|target| {
                                Self::accessibility_timeline_region(&target.id) == region
                            })
                            .map(|target| target.id.clone())
                            .or_else(|| {
                                self.timeline
                                    .accessible_list_focus()
                                    .filter(|id| a.targets.iter().any(|target| &target.id == id))
                            })
                    })
                } else {
                    None
                };
                regional.or_else(|| {
                    let index = if changed { 0 } else { old_index.unwrap_or(0) };
                    a.targets
                        .get(index.min(a.targets.len().saturating_sub(1)))
                        .map(|t| t.id.clone())
                })
            };
        }
        if self.view == View::Play
            && !a.play_tools_requested
            && !a.targets.iter().any(|target| {
                target.id == "play/body"
                    || target.id == "play/show"
                    || matches!(target.action, Action::Choice(_))
            })
        {
            a.focus = None;
            a.line_changed = true;
        }
        let name_changed = a.current().is_some_and(|target| {
            target.id != "play/body"
                && target.id != "screen/status"
                && !matches!(target.action, Action::Auto | Action::Skip)
                && old_name.as_ref() != Some(&target.name)
        });
        let focus_notice = std::mem::take(&mut a.focus_notice);
        let focus_announced = changed
            || focus_notice
            || previous != a.focus
            || (a.notice_pending && !a.page_notice.is_empty())
            || name_changed;
        if focus_announced {
            self.accessibility_announce();
        }
        if !self.accessibility.refreshing && !self.accessibility.suspended {
            let playback_announced = focus_announced && self.accessibility.current().is_some_and(|target| {
                matches!(target.action,Action::Music(music_room::Control::Track(index)) if index == self.accessibility_music_current())
            });
            for id in std::mem::take(&mut self.accessibility.pending_controls) {
                // Focus changes already announce this same rendered value.
                // Other input routes report it without moving the focus.
                if focus_announced && self.accessibility.focus.as_ref() == Some(&id) {
                    continue;
                }
                if playback_announced && id == "music/transport/Toggle" {
                    continue;
                }
                if let Some(name) = self
                    .accessibility
                    .targets
                    .iter()
                    .find(|target| target.id == id)
                    .map(|target| target.name.clone())
                {
                    self.accessibility.answer(name);
                }
            }
            let a = &mut self.accessibility;
            a.live_status = a
                .targets
                .iter()
                .find(|target| target.id == "screen/status")
                .map(|target| target.name.clone())
                .unwrap_or_default();
            if a.live_status.is_empty() {
                a.live_announced.clear();
            } else if focus_announced
                && a.current()
                    .is_some_and(|target| target.name.contains(&a.live_status))
            {
                a.live_announced = a.live_status.clone();
            } else if a.live_status != a.live_announced && !a.output.speech.busy() {
                // Read the newest draw-owned status after the current response.
                // Intermediate counters do not build a queue behind navigation.
                a.live_announced = a.live_status.clone();
                let now = a.now();
                a.output.automatic(a.live_status.clone(), now);
            }
        }
        if let Some(target) = self.accessibility.current() {
            let [x, y, w, h] = target.rect;
            let c = [0.9, 0.65, 0.12, 1.];
            for rect in [
                [x, y, w, 2.],
                [x, y + h - 2., w, 2.],
                [x, y, 2., h],
                [x + w - 2., y, 2., h],
            ] {
                frame.rect(rect, c);
            }
        }
        self.accessibility_tick();
    }
    fn accessibility_scope(&self) -> String {
        let mut scope = format!("{:?}", self.view);
        if self.view == View::LegacyImport {
            scope.push('/');
            scope.push_str(self.legacy_import.accessibility_scope());
        }
        if let Some(editor) = &self.art_editor {
            scope.push_str(&editor.accessibility_scope());
        }
        if let Some(update) = self.accessibility_updates_scope() {
            scope.push_str(&update);
        }
        if self.view == View::History
            && self
                .buttons
                .iter()
                .any(|button| matches!(button.action, Action::HistoryLanguage(_)))
        {
            scope.push_str("/languages");
        }
        if let Some(kind) = self.font_color_picker {
            scope.push_str(&format!("/font-color/{kind:?}"));
        }
        if self.view == View::Settings {
            scope.push_str(&format!("/{}", self.settings_tab));
            if self.panel.hd_quality.is_some() {
                scope.push_str("/hd-quality");
            }
            if self.controller_swap_pending() {
                scope.push_str("/controller-conflict");
            }
            if let Some(edit) = &self.inputs.edit {
                scope.push_str(&format!(
                    "/binding/{:?}/{}/{}",
                    edit.group,
                    edit.slot,
                    edit.conflict.is_some()
                ));
            }
        }
        if self.buttons.iter().any(|b| {
            b.semantic
                .as_ref()
                .is_some_and(|(id, _)| id.starts_with("confirm/"))
        }) {
            scope.push_str("/confirm");
        }
        if self.view == View::Play && !self.director.choice_options().is_empty() {
            scope.push_str("/choices");
        }
        if self
            .buttons
            .iter()
            .any(|b| matches!(b.action, Action::Gallery(cg_gallery::Control::Dismiss)))
        {
            scope.push_str("/picker");
        }
        scope
    }
    fn accessibility_announce(&mut self) {
        if self.accessibility.refreshing || self.accessibility.suspended {
            return;
        }
        let Some(mut target) = self.accessibility.current().cloned() else {
            return;
        };
        if target.id == "screen/status" {
            self.accessibility.live_announced = target.name.clone();
        }
        if self.view == View::LegacyImport {
            self.accessibility_legacy_reveal(&target.id);
        }
        if self.accessibility.scope.ends_with("/confirm") {
            self.panel.focus = Some(self.menu.local_rect(false, target.rect));
        }
        if let Some(slot) = target
            .id
            .strip_prefix("archive/slot/")
            .and_then(|id| id.parse().ok())
        {
            self.accessibility_archive_selection(slot);
        }
        if let Action::Customize(control) = target.action {
            if let Some(editor) = &mut self.art_editor {
                editor.accessibility_focus(control);
            }
        }
        if let Action::Update(control) = target.action {
            self.accessibility_updates_focus(control);
        }
        if let Action::Choice(index) = target.action {
            self.accessibility_choice_focus(index);
        }
        if let Action::TitleSelect(index) = target.action {
            self.accessibility_title_focus(index);
        }
        let history_scrolled = if let Action::HistoryRead(index)
        | Action::HistoryJump(index)
        | Action::FavoriteLine(index) = target.action
        {
            self.accessibility_history_reveal(index)
        } else if target.id.starts_with("history/")
            && let Some(index) = target.id.split('/').nth(1).and_then(|s| s.parse().ok())
        {
            self.accessibility_history_reveal(index)
        } else {
            false
        };
        if history_scrolled {
            self.accessibility_refresh();
            if let Some(current) = self.accessibility.current() {
                target = current.clone();
            }
        }
        if let Action::Music(music_room::Control::Track(index)) = target.action {
            self.accessibility_music_reveal(index);
        }
        if let Action::Gallery(cg_gallery::Control::Group(index)) = target.action {
            self.accessibility_gallery_reveal(index);
        }
        if let Action::Achievement(achievements::Control::Pick(id)) = target.action {
            self.accessibility_achievement_reveal(id);
        }
        if let Action::SelectVoice(index) = target.action {
            self.settings_design.scroll_voice_to(index);
            self.accessibility_refresh();
            if let Some(current) = self.accessibility.current() {
                target = current.clone();
            }
        }
        if self.view == View::Timeline {
            if let Some(index) = target
                .id
                .strip_prefix("timeline/graph/")
                .and_then(|tail| tail.split('/').next())
                .and_then(|index| index.parse().ok())
            {
                self.timeline.accessible_graph_focus(index);
            }
            self.accessibility.regions.insert(
                Self::accessibility_timeline_region(&target.id),
                target.id.clone(),
            );
        }
        if target.id == "play/body" {
            self.accessibility_tick();
        } else {
            if self.view == View::Timeline && std::mem::take(&mut self.accessibility.region_notice)
            {
                let region = Self::accessibility_timeline_region(&target.id);
                target.name = format!(
                    "{}，{}",
                    Self::accessibility_timeline_region_name(region),
                    target.name
                );
            }
            if !self.accessibility.page_notice.is_empty()
                && std::mem::take(&mut self.accessibility.notice_pending)
            {
                target.name = format!("{}，{}", self.accessibility.page_notice, target.name);
            }
            self.accessibility.answer(target.name);
        }
    }
    pub(super) fn accessibility_select(&mut self, id: String, repeat: bool) {
        self.accessibility_set_focus(id, repeat, true);
    }
    pub(super) fn accessibility_move(&mut self, delta: i32) {
        if self.view == View::Play
            && self.settings.clean_reading
            && self.accessibility.focus.as_deref() == Some("play/body")
        {
            self.reading.reveal_toolbar();
            self.accessibility_refresh();
        }
        let a = &mut self.accessibility;
        a.pending_focus = None;
        if a.targets.is_empty() {
            return;
        }
        let at = a
            .targets
            .iter()
            .position(|target| Some(&target.id) == a.focus.as_ref());
        let at = match at {
            Some(at) => (at as i32 + delta).rem_euclid(a.targets.len() as i32) as usize,
            None if delta < 0 => a.targets.len() - 1,
            None => 0,
        };
        let next = a.targets[at].id.clone();
        if a.focus.as_ref() == Some(&next) {
            self.accessibility_feedback(1);
            self.accessibility_announce();
        } else {
            self.accessibility_select(next, false);
        }
    }
    fn accessibility_timeline_region(id: &str) -> u8 {
        if id.starts_with("timeline/details/") || id.starts_with("tl-detail-") {
            2
        } else if id == "timeline/tree"
            || id == "screen/text/tl-title"
            || id == "tl-results-back"
            || id.starts_with("timeline/result/")
            || id.starts_with("timeline/list/")
        {
            0
        } else if id.starts_with("timeline/search")
            || matches!(
                id,
                "tl-exit"
                    | "tl-back"
                    | "tl-unfinished"
                    | "tl-favorites"
                    | "tl-shield"
                    | "tl-show-directory"
                    | "tl-hide-directory"
            )
            || matches!(id, "timeline/back" | "timeline/shield")
        {
            0
        } else {
            1
        }
    }
    pub(super) fn accessibility_refresh(&mut self) {
        let refreshing = self.accessibility.refreshing;
        self.accessibility.refreshing = true;
        self.frame();
        self.accessibility.refreshing = refreshing;
    }
    pub fn accessibility_navigation_repeat(&self, key: &Key) -> bool {
        if !cfg!(feature = "accessibility")
            || self.inputs.edit.is_some()
            || self.accessibility_capturing()
        {
            return false;
        }
        matches!(
            key,
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::Tab)
        ) || (self.view == View::Timeline
            && matches!(
                key,
                Key::Named(
                    NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End
                )
            ))
            || (self.view == View::MusicRoom
                && matches!(key, Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight)))
    }
    pub(super) fn accessibility_move_in_timeline_region(&mut self, delta: i32) {
        let Some(current) = self.accessibility.current() else {
            return;
        };
        let region = Self::accessibility_timeline_region(&current.id);
        let items: Vec<_> = self
            .accessibility
            .targets
            .iter()
            .filter(|t| Self::accessibility_timeline_region(&t.id) == region)
            .map(|t| t.id.clone())
            .collect();
        if items.is_empty() {
            return;
        }
        let at = items
            .iter()
            .position(|id| Some(id) == self.accessibility.focus.as_ref())
            .unwrap_or(0);
        let next = (at as i32 + delta).clamp(0, items.len() as i32 - 1) as usize;
        if next == at {
            self.accessibility_feedback(1);
            self.accessibility_announce();
        } else {
            self.accessibility_select(items[next].clone(), false);
        }
    }
    pub(super) fn accessibility_timeline_state(&mut self, control: &timeline::Control) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        self.accessibility_refresh();
        if matches!(control, timeline::Control::DetailPage(_)) {
            if let Some(name) = self
                .accessibility
                .targets
                .iter()
                .find(|target| target.id == "timeline/details/text/tl-detail-page")
                .map(|target| target.name.clone())
            {
                self.accessibility_notify(&name);
            }
            return;
        }
        if let Some(name) = self.buttons.iter().find_map(|button| {
            if matches!(&button.action, Action::Timeline(value) if value == control) {
                button.semantic.as_ref().map(|(_, name)| name.clone())
            } else {
                None
            }
        }) {
            self.accessibility_notify(&name);
        }
    }
    fn accessibility_choice_key(&mut self, key: &Key) -> Option<Signal> {
        if self.view != View::Settings
            || !matches!(
                key,
                Key::Named(
                    NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                        | NamedKey::Home
                        | NamedKey::End
                        | NamedKey::Enter
                        | NamedKey::Space
                )
            )
        {
            return None;
        }
        let id = self
            .accessibility
            .current()?
            .id
            .strip_prefix("settings/choice/")?
            .to_owned();
        let group = self
            .accessibility
            .choice_groups
            .iter()
            .find(|group| group.id == id)?
            .clone();
        let next = match key {
            Key::Named(NamedKey::Home) => 0,
            Key::Named(NamedKey::End) => group.choices.len().saturating_sub(1),
            Key::Named(NamedKey::ArrowLeft) => group.selected.saturating_sub(1),
            Key::Named(NamedKey::ArrowRight) => {
                (group.selected + 1).min(group.choices.len().saturating_sub(1))
            }
            _ => (group.selected + 1) % group.choices.len().max(1),
        };
        let (caption, action) = group.choices.get(next)?.clone();
        if matches!(action, Action::Ignore) {
            self.accessibility_feedback(1);
            self.accessibility
                .answer(format!("{}，{}，不可用", group.heading, caption));
            return Some(Signal::None);
        }
        self.accessibility_feedback(0);
        let result = if next != group.selected
            || matches!(
                action,
                Action::Setting(settings::SettingChange::OriginalArt(false))
            ) {
            self.perform(action)
        } else {
            Signal::None
        };
        self.accessibility_refresh();
        self.accessibility_announce();
        Some(result)
    }
    pub(super) fn accessibility_key(&mut self, key: &Key) -> Option<Signal> {
        if self.accessibility_input_blocked() {
            return Some(Signal::None);
        }
        if self.view == View::Play
            && matches!(key, Key::Named(NamedKey::Space))
            && matches!(self.mapped_action("Space"), Some(Action::ToggleDialogue))
        {
            return None;
        }
        if cfg!(feature = "accessibility") && self.accessibility_legacy_editing() {
            if matches!(
                key,
                Key::Named(NamedKey::Tab | NamedKey::ArrowUp | NamedKey::ArrowDown)
            ) {
                self.accessibility_legacy_blur();
            } else {
                return None;
            }
        }
        if !cfg!(feature = "accessibility")
            || self.text_search_active()
            || self.inputs.edit.is_some()
            || self.accessibility_capturing()
        {
            return None;
        }
        if self.view == View::Title
            && matches!(
                key,
                Key::Named(
                    NamedKey::Enter
                        | NamedKey::Space
                        | NamedKey::Tab
                        | NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                )
            )
            && !self.title.ready()
        {
            self.title.finish();
            self.frame();
            return Some(Signal::None);
        }
        self.accessibility_refresh();
        if self.accessibility.targets.is_empty()
            && matches!(
                key,
                Key::Named(
                    NamedKey::Tab
                        | NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::Enter
                        | NamedKey::Space
                )
            )
        {
            self.accessibility_feedback(1);
            self.accessibility_notify(if self.view == View::Play {
                "剧情正在播放，当前没有可阅读的正文"
            } else {
                "当前没有可浏览的内容"
            });
            return Some(Signal::None);
        }
        if matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space))
            && self.accessibility.focus.is_none()
        {
            if self.accessibility.pending_focus.is_some() {
                return Some(Signal::None);
            }
            if self.view == View::Play && self.accessibility.line_changed {
                return Some(Signal::None);
            }
            self.accessibility.focus = self.accessibility.targets.first().map(|t| t.id.clone());
            self.accessibility_announce();
            return Some(Signal::None);
        }
        self.accessibility_note_input();
        if self.accessibility.scope.ends_with("/confirm")
            && matches!(key, Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight))
        {
            self.accessibility_move(if matches!(key, Key::Named(NamedKey::ArrowLeft)) {
                -1
            } else {
                1
            });
            return Some(Signal::None);
        }
        if matches!(self.view, View::Save | View::Load)
            && (matches!(key, Key::Named(NamedKey::Home | NamedKey::End))
                || self
                    .accessibility
                    .focus
                    .as_ref()
                    .or(self.accessibility.pending_focus.as_ref())
                    .is_some_and(|id| id.starts_with("archive/slot/")))
            && matches!(
                key,
                Key::Named(
                    NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                        | NamedKey::Home
                        | NamedKey::End
                )
            )
        {
            if let Some(signal) = self.accessibility_archive_key(key) {
                return Some(signal);
            }
        }
        if self.updates.open()
            && let Some(id) = self.accessibility.focus.clone()
        {
            let navigation = if matches!(key, Key::Named(NamedKey::Tab)) {
                Key::Named(if self.accessibility.shift {
                    NamedKey::ArrowUp
                } else {
                    NamedKey::ArrowDown
                })
            } else {
                key.clone()
            };
            if let Some(next) = self.accessibility_update_note_key(&id, &navigation) {
                self.accessibility_focus(&next);
                return Some(Signal::None);
            }
        }
        if self.view == View::LegacyImport
            && let Some(id) = self.accessibility.focus.clone()
        {
            let navigation = if matches!(key, Key::Named(NamedKey::Tab)) {
                Key::Named(if self.accessibility.shift {
                    NamedKey::ArrowUp
                } else {
                    NamedKey::ArrowDown
                })
            } else {
                key.clone()
            };
            if let Some(next) = self.accessibility_legacy_row_key(&id, &navigation) {
                self.accessibility_focus(&next);
                return Some(Signal::None);
            }
        }
        if self.view == View::Timeline
            && let Some(index) = self.accessibility.current().and_then(|target| {
                if let Action::Timeline(timeline::Control::Result(index)) = &target.action {
                    Some(*index)
                } else {
                    None
                }
            })
            && let Some(id) = self.accessibility_timeline_result_move(index, key)
        {
            self.accessibility_focus(&id);
            return Some(Signal::None);
        }
        if self.view == View::Timeline
            && self.accessibility.focus.as_deref() == Some("timeline/tree")
            && let Some(signal) = self.accessibility_timeline_key(key)
        {
            return Some(signal);
        }
        if self.view == View::Timeline
            && !self.accessibility.scope.ends_with("/confirm")
            && matches!(key, Key::Named(NamedKey::Tab))
        {
            let region = self
                .accessibility
                .current()
                .map(|t| Self::accessibility_timeline_region(&t.id));
            let mut regions: Vec<_> = self
                .accessibility
                .targets
                .iter()
                .map(|t| Self::accessibility_timeline_region(&t.id))
                .collect();
            regions.sort_unstable();
            regions.dedup();
            if !regions.is_empty() {
                let at = region.and_then(|r| regions.iter().position(|&item| item == r));
                let next = match (at, self.accessibility.shift) {
                    (Some(at), true) => (at + regions.len() - 1) % regions.len(),
                    (Some(at), false) => (at + 1) % regions.len(),
                    (None, true) => regions.len() - 1,
                    (None, false) => 0,
                };
                if let Some(id) = self
                    .accessibility
                    .regions
                    .get(&regions[next])
                    .filter(|id| {
                        self.accessibility
                            .targets
                            .iter()
                            .any(|target| &target.id == *id)
                    })
                    .cloned()
                {
                    self.accessibility_select(id, true);
                    return Some(Signal::None);
                }
                if regions[next] == 0
                    && let Some(id) = self.timeline.accessible_reveal_list_focus()
                {
                    self.accessibility_focus(&id);
                    return Some(Signal::None);
                }
                if let Some(target) = self
                    .accessibility
                    .targets
                    .iter()
                    .find(|t| Self::accessibility_timeline_region(&t.id) == regions[next])
                {
                    let id = target.id.clone();
                    self.accessibility_select(id, false);
                }
            }
            return Some(Signal::None);
        }
        if self.view == View::Timeline
            && matches!(
                key,
                Key::Named(
                    NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                )
            )
        {
            self.accessibility_move_in_timeline_region(
                if matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft)) {
                    -1
                } else {
                    1
                },
            );
            return Some(Signal::None);
        }
        if let Some(result) = self.accessibility_choice_key(key) {
            return Some(result);
        }
        match key {
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight)
                if self.view == View::MusicRoom =>
            {
                let direction = if matches!(key, Key::Named(NamedKey::ArrowLeft)) {
                    -1
                } else {
                    1
                };
                let action = self.accessibility.current().map(|t| t.action.clone());
                match action {
                    Some(Action::Music(music_room::Control::Seek(_))) => {
                        self.perform(Action::Music(music_room::Control::Seek(direction * 5000)));
                        self.accessibility_refresh();
                        self.accessibility_announce();
                    }
                    Some(Action::Music(music_room::Control::Volume(_))) => {
                        self.perform(Action::Music(music_room::Control::Volume(
                            direction as f32 * 0.01,
                        )));
                        self.accessibility_refresh();
                        self.accessibility_announce();
                    }
                    _ => self.accessibility_move(direction as i32),
                }
            }
            Key::Character(c)
                if self.accessibility.shift
                    && (c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("d")) =>
            {
                self.accessibility_copy(c.eq_ignore_ascii_case("d"));
            }
            Key::Named(
                NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End,
            ) if self
                .accessibility
                .current()
                .is_some_and(|t| matches!(t.action, Action::Slider(_))) =>
            {
                let Action::Slider(target) = self.accessibility.current()?.action else {
                    unreachable!()
                };
                let (min, max, step) = Self::slider_range(target);
                let old = self.slider_value(target);
                let value = match key {
                    Key::Named(NamedKey::Home) => min,
                    Key::Named(NamedKey::End) => max,
                    Key::Named(NamedKey::ArrowLeft) => old - step,
                    _ => old + step,
                }
                .clamp(min, max);
                let result = self.change_setting(Self::slider_change(target, value - old));
                self.accessibility_feedback(0);
                self.accessibility_refresh();
                self.accessibility_announce();
                return Some(result);
            }
            Key::Named(NamedKey::Tab) => {
                self.accessibility_move(if self.accessibility.shift { -1 } else { 1 });
            }
            Key::Named(NamedKey::ArrowUp) => self.accessibility_move(-1),
            Key::Named(NamedKey::ArrowDown) => self.accessibility_move(1),
            Key::Named(NamedKey::Enter | NamedKey::Space)
                if !self.accessibility.targets.is_empty() =>
            {
                let target = self.accessibility.current()?.clone();
                self.accessibility_feedback(if self.accessibility.disabled.contains(&target.id) {
                    1
                } else {
                    0
                });
                if matches!(target.action, Action::Ignore) {
                    self.accessibility_announce();
                    return Some(Signal::None);
                }
                let achievement_details = matches!(
                    target.action,
                    Action::Achievement(
                        achievements::Control::Pick(_) | achievements::Control::Reveal
                    )
                );
                let timeline_details = matches!(
                    target.action,
                    Action::Timeline(
                        timeline::Control::Result(_)
                            | timeline::Control::AccessibleDetails(_)
                            | timeline::Control::Passage(_)
                    )
                );
                let result = if let Action::PickArchive(slot) = target.action {
                    self.accessibility_archive_request(slot);
                    Signal::None
                } else {
                    self.perform(target.action)
                };
                if achievement_details || timeline_details {
                    self.accessibility_refresh();
                } else {
                    self.frame();
                }
                if achievement_details {
                    self.accessibility.focus = Some("achievement/details".into());
                    self.accessibility_announce();
                }
                if timeline_details {
                    self.accessibility_focus("timeline/details/text/tl-detail-meta");
                }
                return Some(result);
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) if self.view == View::Title => {
                self.title.finish(); // This press only finishes the introduction.
            }
            _ => return None,
        }
        Some(Signal::None)
    }
    pub(in crate::ui) fn accessibility_timeline_explore(&mut self, x: f32, y: f32) -> bool {
        let region = self.timeline.accessible_region_at(x, y);
        let saved = self
            .accessibility
            .regions
            .get(&region)
            .filter(|id| {
                self.accessibility
                    .targets
                    .iter()
                    .any(|target| &target.id == *id)
            })
            .cloned();
        let id = saved
            .or_else(|| {
                self.accessibility
                    .current()
                    .filter(|target| Self::accessibility_timeline_region(&target.id) == region)
                    .map(|target| target.id.clone())
            })
            .or_else(|| {
                if region == 0 {
                    self.timeline.accessible_list_focus().filter(|id| {
                        self.accessibility
                            .targets
                            .iter()
                            .any(|target| &target.id == id)
                    })
                } else {
                    None
                }
            })
            .or_else(|| {
                self.accessibility
                    .targets
                    .iter()
                    .find(|target| Self::accessibility_timeline_region(&target.id) == region)
                    .map(|target| target.id.clone())
            });
        if let Some(id) = id {
            if !self.accessibility_explore_changed(&id) {
                return true;
            }
            self.accessibility.region_notice = true;
            self.accessibility_select(id, true);
        } else {
            self.accessibility_feedback(1);
            self.accessibility_notify(&format!(
                "{}，当前没有可浏览的内容",
                Self::accessibility_timeline_region_name(region)
            ));
        }
        true
    }
    pub(super) fn accessibility_gesture(&mut self, action: gesture::Action) -> Signal {
        use gesture::Action as G;
        if self.accessibility.native_screen {
            return Signal::None;
        }
        if self.accessibility.suspended {
            return Signal::None;
        }
        // Every resolved gesture is one real user action, including controller
        // navigation of a binding capture. Its response must be immediate.
        self.accessibility_note_input();
        if self.view != View::Play && matches!(action, G::Skip | G::SkipHoldStart) {
            self.accessibility_feedback(1);
            self.accessibility_announce();
            return Signal::None;
        }
        if self.inputs.edit.is_some() {
            match action {
                G::Up | G::Down => {
                    self.accessibility_move(if action == G::Up { -1 } else { 1 });
                    return Signal::None;
                }
                G::Confirm => {
                    let target = self.accessibility.current().cloned();
                    if let Some(target) = target {
                        if matches!(target.action, Action::Binding(_)) {
                            self.accessibility_feedback(0);
                            let signal = self.perform(target.action);
                            self.frame();
                            return signal;
                        }
                        self.accessibility_announce();
                    }
                    return Signal::None;
                }
                G::Cancel => {
                    self.accessibility_feedback(1);
                    let signal = self.perform(Action::Binding(BindingAction::Cancel));
                    self.frame();
                    return signal;
                }
                _ => {}
            }
        }
        match action {
            G::Copy => self.accessibility_copy(false),
            G::AppendCopy => self.accessibility_copy(true),
            G::Up | G::Down | G::Confirm => {
                let key = Key::Named(match action {
                    G::Up => NamedKey::ArrowUp,
                    G::Down => NamedKey::ArrowDown,
                    _ => NamedKey::Enter,
                });
                return self.accessibility_key(&key).unwrap_or(Signal::None);
            }
            G::Cancel => {
                self.accessibility_feedback(1);
                self.escape();
            }
            G::Skip => {
                self.accessibility_feedback(0);
                return self.perform(Action::Skip);
            }
            G::SkipHoldStart => {
                self.accessibility_feedback(3);
                self.set_skip_held(true);
            }
            G::SkipHoldEnd => self.set_skip_held(false),
            G::Explore(x, y) => {
                if self.reveal_reading_controls_at(x, y) {
                    self.accessibility_refresh();
                }
                if let Some(id) = self.accessibility.touch_target.take() {
                    if !self.accessibility_explore_changed(&id) {
                        return Signal::None;
                    }
                    self.accessibility_select(id, true);
                    return Signal::None;
                }
                if self.view == View::Timeline && self.accessibility_timeline_explore(x, y) {
                    return Signal::None;
                }
                let target = self.accessibility_hit(x, y);
                if let Some(id) = target {
                    if !self.accessibility_explore_changed(&id) {
                        return Signal::None;
                    }
                    self.accessibility_select(id, true);
                } else {
                    self.accessibility_feedback(1);
                    if self.accessibility.current().is_some() {
                        self.accessibility_announce();
                    } else {
                        self.accessibility_notify("当前位置没有可浏览的内容");
                    }
                }
            }
            G::Left | G::Right => {
                let key = Key::Named(if action == G::Left {
                    NamedKey::ArrowLeft
                } else {
                    NamedKey::ArrowRight
                });
                return self.accessibility_key(&key).unwrap_or(Signal::None);
            }
        }
        Signal::None
    }
    fn accessibility_explore_changed(&mut self, id: &str) -> bool {
        if !self.accessibility.gestures.exploring() {
            return true;
        }
        if self.accessibility.explored.as_deref() == Some(id) {
            return false;
        }
        self.accessibility.explored = Some(id.to_owned());
        true
    }
    pub(super) fn accessibility_copy(&mut self, append: bool) {
        let text = self.accessibility.output.speech.last_content().to_owned();
        if text.is_empty() {
            self.accessibility_notify("没有可复制的朗读内容");
            return;
        }
        match self.accessibility.clipboard.copy(&text, append) {
            Ok(()) => self.accessibility_notify(if append {
                "已追加复制"
            } else {
                "已复制"
            }),
            Err(error) => self.accessibility_notify(&format!("复制失败，{error}")),
        }
    }
}

impl Ui {
    fn accessibility_state_name(&self, id: &str, action: &Action, name: String) -> String {
        match action {
            Action::SetHd(high) => format!(
                "{name}，{}",
                if self.settings.hd_art == *high { "已选中" } else { "未选中" }
            ),
            Action::SelectVoice(index) => format!(
                "{name}，{}",
                if self.settings_design.character == *index {
                    "已选中"
                } else {
                    "未选中"
                }
            ),
            Action::Binding(BindingAction::Edit(group, slot)) => {
                if *slot == self.settings.bindings.get(*group).len() {
                    format!("{}，添加绑定", group.title())
                } else {
                    format!("{}，第{}个绑定，{name}", group.title(), slot + 1)
                }
            }
            Action::Gallery(control) => self.accessibility_gallery_state_name(control, name),
            Action::SelectFont(target, family) => format!(
                "{name}，{}",
                if self.font_preferences.family(*target) == family {
                    "已选中"
                } else {
                    "未选中"
                }
            ),
            Action::SettingsTab(index) => format!(
                "{}，{}",
                name,
                if self.settings_tab == *index {
                    "已选中"
                } else {
                    "未选中"
                }
            ),
            Action::Auto => format!(
                "{}，{}",
                name,
                if self.automatic {
                    "已开启"
                } else {
                    "已关闭"
                }
            ),
            Action::Skip => format!(
                "{}，{}",
                name,
                if self.is_fast_forwarding() {
                    "已开启"
                } else {
                    "已关闭"
                }
            ),
            Action::ToggleDialogue => format!(
                "{}，{}",
                name,
                if self.hidden {
                    "已隐藏"
                } else {
                    "已显示"
                }
            ),
            _ => {
                let _ = id;
                name
            }
        }
    }
}

impl Ui {
    pub(super) fn accessibility_restore_position(&mut self) {
        let a = &mut self.accessibility;
        a.output.clear();
        a.content_seen.clear();
        a.content_clock = None;
        a.content_epoch = a.content_epoch.wrapping_add(1);
        a.body_read = false;
        a.line_changed = true;
        a.focus = None;
        a.play_tools_requested = false;
        a.saved.remove("Play");
    }
}
