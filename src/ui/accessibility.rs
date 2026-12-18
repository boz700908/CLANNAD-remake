//! Semantic focus for the game-owned accessibility interface. Geometry is only
//! used for exploration and highlighting; identity and order come from controls.
use super::*;
use clannad_remake::accessibility::{Output, gesture};
use std::collections::HashMap;
use winit::keyboard::{Key, NamedKey};
mod content;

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
        Action::HdHelp => ("hd/help".into(), "高清素材帮助".into()),
        Action::HdChoose(supplement) => {
            (format!("hd/choose/{supplement}"), "选择高清素材包".into())
        }
        Action::HdRemove => ("hd/remove".into(), "移除高清素材".into()),
        Action::Hd(control) => {
            use hd_import::Control as H;
            match control {
                H::Open => ("hd/open".into(), "管理高清素材".into()),
                H::Pick => ("hd/pick".into(), "选择高清素材包".into()),
                H::Cancel => ("hd/cancel".into(), "取消导入".into()),
                H::Page(delta) => (
                    format!("hd/page/{delta}"),
                    if *delta < 0 {
                        "上一页章节"
                    } else {
                        "下一页章节"
                    }
                    .into(),
                ),
            }
        }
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
        Action::Controller(control) => {
            use gamepad::Control as C;
            match control {
                C::Surface(pad) => (
                    format!("controller/surface/{pad}"),
                    if *pad { "手柄设置" } else { "键鼠设置" }.into(),
                ),
                C::Follow => ("controller/follow".into(), "自动跟随输入设备".into()),
                C::Capture(action) => (
                    format!("controller/bind/{action:?}"),
                    format!("修改{}按键", action.title()),
                ),
                C::Cancel => ("confirm/false".into(), "取消绑定".into()),
                C::Swap => ("confirm/true".into(), "确认交换按键".into()),
                C::Icons => ("controller/icons".into(), "手柄按键图标".into()),
                C::Pick(button) => (
                    format!("controller/button/{button:?}"),
                    button
                        .label(clannad_remake::gamepad::Family::Generic)
                        .into(),
                ),
            }
        }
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
    line_changed: bool,
    suspended: bool,
    pub gestures: gesture::Gestures,
    clipboard: clannad_remake::accessibility::clipboard::Clipboard,
    vibration: Option<u32>,
    content_epoch: u64,
    content_seen: std::collections::HashSet<String>,
    content_clock: Option<u64>,
    refreshing: bool,
    retain_next_scope_notice: bool,
    pub choice_groups: Vec<ChoiceGroup>,
    reported_play_state: (bool, bool),
}
impl Default for State {
    fn default() -> Self {
        Self {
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
            line_changed: true,
            suspended: false,
            gestures: Default::default(),
            clipboard: Default::default(),
            content_epoch: 0,
            content_seen: Default::default(),
            content_clock: None,
            refreshing: false,
            vibration: None,
            retain_next_scope_notice: false,
            choice_groups: Vec::new(),
            reported_play_state: (false, false),
        }
    }
}
impl State {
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
            self.output.respond(text, self.now());
        }
    }
}

#[cfg(all(test, feature = "accessibility"))]
mod tests {
    use super::super::tests::temporary_ui;
    use super::*;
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
            let point = (
                heading.rect[0] + heading.rect[2] * 0.5,
                heading.rect[1] + heading.rect[3] * 0.5,
            );
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .any(|target| contains(target.rect, point)
                        && target
                            .name
                            .contains(&clannad_remake::accessibility::speech::clean(
                                &heading.value
                            ))),
                "{view:?}: {}",
                heading.value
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
        assert!(spoken.iter().any(|text| text == "快进已开启"));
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
        assert!(
            ui.accessibility.current().is_some_and(|t| matches!(
                t.action,
                Action::HistoryJump(_) | Action::HistoryVoice(_)
            ))
        );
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
    #[test]
    fn accessibility_settings_page_text_and_choice_value_match_screen_and_change_one_option() {
        let (mut ui, path) = temporary_ui("a11y-settings-screen");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        for tab in [0, 5, 1, 2, 3, 4] {
            ui.perform(Action::SettingsTab(tab));
            let frame = ui.frame();
            for text in frame.text.iter().filter(|t| {
                t.color[3] > 0
                    && (t.id == "panel_heading"
                        || t.id.ends_with("_heading")
                        || t.id.ends_with("_note"))
            }) {
                let spoken = clannad_remake::accessibility::speech::clean(&text.value);
                assert!(
                    ui.accessibility
                        .targets
                        .iter()
                        .any(|t| t.name.contains(&spoken)),
                    "missing {}: {}",
                    text.id,
                    text.value
                );
            }
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .any(|t| matches!(t.action, Action::SettingsTab(i) if i == tab)
                        && t.name.ends_with("已选中"))
            );
        }
        ui.perform(Action::SettingsTab(1));
        ui.frame();
        ui.accessibility_focus("settings/choice/auto_speed");
        ui.key_pressed(&Key::Named(NamedKey::Home));
        assert_eq!(ui.settings.auto_speed, 1);
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert_eq!(ui.settings.auto_speed, 0);
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert_eq!(ui.settings.auto_speed, 2);
        assert_eq!(
            ui.accessibility.focus.as_deref(),
            Some("settings/choice/auto_speed")
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_restore_cancels_stale_captions_and_waits_for_body_before_focusing() {
        let (mut ui, path) = temporary_ui("a11y-restore-focus");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.accessibility
            .output
            .subtitle(1, "stale".into(), "旧位置字幕".into(), 0);
        ui.accessibility.content_seen.insert("stale".into());
        ui.accessibility_restore_position();
        assert!(!ui.accessibility.output.speech.busy());
        assert!(ui.accessibility.content_seen.is_empty());
        ui.menu.tick(2000, false);
        ui.frame();
        if ui.accessibility_body().is_none() {
            assert!(ui.accessibility.focus.is_none());
            ui.key_pressed(&Key::Named(NamedKey::Enter));
            assert!(ui.accessibility.focus.is_none());
        }
        let cues = ui.director.tick(2000);
        ui.apply_cues(cues);
        ui.frame();
        assert_eq!(ui.accessibility.focus.as_deref(), Some("play/body"));
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_setup_handoff_retains_final_notice_and_next_page_speech() {
        let (mut ui, path) = temporary_ui("a11y-setup-handoff");
        ui.settings.no_window_animation = true;
        ui.title.finish();
        let mut output = Output::silent();
        output.automatic("原版资源核验通过，正在进入游戏。", 0);
        ui.accessibility_finish_setup(output, Instant::now(), true);
        ui.frame();
        let effects = ui.accessibility.output.take_recorded();
        assert!(effects.iter().any(|e| matches!(e, clannad_remake::accessibility::Effect::Speak(s) if s.contains("核验通过"))));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, clannad_remake::accessibility::Effect::Stop))
        );
        ui.accessibility.output.tick(100000);
        assert!(
            ui.accessibility
                .output
                .take_recorded()
                .iter()
                .any(|e| matches!(e, clannad_remake::accessibility::Effect::Speak(_)))
        );
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn accessibility_timeline_arrows_keep_their_region_and_details_use_screen_text() {
        let (mut ui, path) = temporary_ui("a11y-timeline-regions");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        ui.accessibility_focus("timeline/tree");
        let before = ui.director.snapshot();
        ui.key_pressed(&Key::Named(NamedKey::Home));
        ui.key_pressed(&Key::Named(NamedKey::ArrowUp));
        assert_eq!(ui.accessibility.focus.as_deref(), Some("timeline/tree"));
        ui.perform(Action::Timeline(timeline::Control::AccessibleDetails(0)));
        let frame = ui.frame();
        for text in frame
            .text
            .iter()
            .filter(|t| t.id.starts_with("tl-detail-") && t.color[3] > 0)
        {
            let spoken = clannad_remake::accessibility::speech::clean(&text.value);
            assert!(
                ui.accessibility
                    .targets
                    .iter()
                    .any(|t| t.name.contains(&spoken)),
                "missing {}",
                text.id
            );
        }
        ui.accessibility_focus("timeline/details/text/tl-detail-meta");
        for _ in 0..30 {
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        }
        assert!(
            ui.accessibility
                .focus
                .as_deref()
                .is_some_and(|id| Ui::accessibility_timeline_region(id) == 2)
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    #[ignore = "requires CLANNAD_ORIGINAL_GAME_DIR; reads original text without playing audio"]
    fn accessibility_recreated_ui_keeps_verified_text_in_story_and_navigation() {
        let root = PathBuf::from(
            std::env::var_os("CLANNAD_ORIGINAL_GAME_DIR").expect("original game directory"),
        );
        let db = clannad_remake::local_content::load(&root, || false).unwrap();
        let (mut first, first_path) = temporary_ui("a11y-verified-first");
        first.bind_original(db).unwrap();
        let (mut second, second_path) = temporary_ui("a11y-verified-recreated");
        assert!(
            second
                .engine
                .story
                .nodes
                .iter()
                .all(|node| !node.text.starts_with("@db:"))
        );
        second.settings.no_window_animation = true;
        second.perform(Action::Jump("hill.question".into()));
        let cues = second.director.tick(2000);
        second.apply_cues(cues);
        second.menu.tick(2000, false);
        let frame = second.frame();
        let body = second
            .accessibility
            .targets
            .iter()
            .find(|t| t.id == "play/body")
            .unwrap();
        assert!(!body.name.contains("@db:"));
        assert!(body.name.contains(&second.engine.node().text));
        assert!(
            frame
                .text
                .iter()
                .any(|t| !t.value.contains("@db:") && body.name.contains(&t.value))
        );
        std::fs::remove_dir_all(first_path).ok();
        std::fs::remove_dir_all(second_path).ok();
    }
}

impl Ui {
    fn accessibility_state_name(&self, id: &str, action: &Action, name: String) -> String {
        match action {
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
    pub(super) fn accessibility_note_input(&mut self) {
        if cfg!(feature = "accessibility") {
            let now = self.accessibility.now();
            self.accessibility.output.speech.note_input(now);
        }
    }
    pub fn take_accessibility_vibration(&mut self) -> Option<u32> {
        self.accessibility.vibration.take()
    }
    pub(super) fn accessibility_feedback(&mut self, kind: u8) {
        self.audio.accessibility_feedback(kind);
        if self.controller.presentation.gamepad {
            self.accessibility.vibration = Some(if kind == 1 { 150 } else { 60 });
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
            self.accessibility.output.speech.note_input(now);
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
            if self
                .accessibility
                .targets
                .iter()
                .any(|target| target.id == id)
            {
                self.accessibility.focus = Some(id.into());
                self.accessibility_announce();
            }
        }
    }
    pub(super) fn accessibility_slider_name(target: settings_input::SliderTarget) -> String {
        use settings_input::SliderTarget as S;
        match target {
            S::TextSpeed => "文字速度".into(),
            S::Opacity => "对话框不透明度".into(),
            S::Duck => "配音时音乐音量".into(),
            S::Audio(bus) => format!("{}音量", Self::accessibility_audio_name(bus)),
            S::Character(i) => format!("角色{}音量", i + 1),
            S::FontSize(_) => "字号".into(),
            S::FontColor(..) => "颜色分量".into(),
            S::GamepadDeadzone => "手柄摇杆死区".into(),
            S::GamepadScroll => "手柄滚动速度".into(),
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
            S::InstantText => "瞬间显示文字",
            S::ShowDate => "显示日期",
            S::SkipUnread => "快进未读",
            S::MarkChoices => "标记已选选项",
            S::WheelAdvance => "滚轮推进",
            S::ClickSkipTransitions => "点击跳过转场",
            S::ReduceCpu => "降低处理器使用",
            S::HdArt => "高清画面",
            S::OriginalArt(_) => "原版画面",
            S::Fullscreen(_) => "全屏",
            S::NoWindowAnimation => "关闭窗口动画",
            S::AudioEnabled(bus) => return format!("{}开关", Self::accessibility_audio_name(*bus)),
            S::BgmDucking => "配音时降低音乐",
            S::MuteUnfocused => "失焦静音",
            S::ContinueVoice => "换句后继续配音",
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
            S::GamepadDeadzone(_) => "手柄摇杆死区",
            S::GamepadScroll(_) => "手柄滚动速度",
            S::FontSize(..) => "字号",
            S::FontColor(..) => "颜色",
        }
        .into()
    }
    pub(super) fn accessibility_notify(&mut self, text: &str) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        self.accessibility.answer(text.to_owned());
    }
    pub(super) fn accessibility_new_line(&mut self) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        let a = &mut self.accessibility;
        a.output.cancel_normal();
        a.body_read = false;
        a.line_changed = true;
    }
    pub(super) fn accessibility_restore_position(&mut self) {
        let a = &mut self.accessibility;
        a.output.clear();
        a.content_seen.clear();
        a.content_clock = None;
        a.content_epoch = a.content_epoch.wrapping_add(1);
        a.body_read = false;
        a.line_changed = true;
        a.focus = None;
        a.saved.remove("Play");
    }
    pub(super) fn accessibility_binding_capture(&mut self) {
        if !cfg!(feature = "accessibility") || self.inputs.edit.is_none() {
            return;
        }
        let frame = self.frame();
        let mut message = frame
            .text
            .iter()
            .filter(|t| t.id == "keyboard_detail_key" || t.id == "keyboard_detail")
            .map(|t| t.value.clone())
            .collect::<Vec<_>>();
        if let Some(index) = self.inputs.edit.as_ref().and_then(|edit| edit.focused_tool) {
            if let Some(tool) = frame
                .text
                .iter()
                .find(|t| t.id == format!("binding_tool{index}"))
            {
                message.push(tool.value.clone());
            }
            self.accessibility.focus = Some(format!("binding/tool/{index}"));
        }
        self.accessibility_notify(&message.join("。"));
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
        if !cfg!(feature = "accessibility")
            || self.accessibility.suspended
            || self.accessibility.refreshing
        {
            return;
        }
        let now = self.accessibility.now();
        self.accessibility_report_play_state();
        let actions = self.accessibility.gestures.tick(now);
        for action in actions {
            self.accessibility_gesture(action);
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
            let waiting = voice.is_some_and(|id| self.audio.speaking_clip(id));
            if !waiting {
                self.accessibility.body_read = true;
                self.accessibility.answer(text);
            }
        }
    }
    pub(super) fn accessibility_auto_ready(&self) -> bool {
        !cfg!(feature = "accessibility")
            || (self.accessibility.focus.as_deref() == Some("play/body")
                && self.accessibility.body_read
                && !self.accessibility.output.speech.busy())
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
        if previous.0 != state.0 {
            self.accessibility_notify(if state.0 {
                "自动阅读已开启"
            } else {
                "自动阅读已关闭"
            });
        }
        if previous.1 != state.1 {
            self.accessibility_notify(if state.1 {
                "快进已开启"
            } else {
                "快进已关闭"
            });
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
                | Action::Calendar(_)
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
                a.content_seen.clear();
                a.content_clock = None;
                a.content_epoch = a.content_epoch.wrapping_add(1);
            }
        }
    }
    pub fn accessibility_suspend(&mut self, suspended: bool) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        if self.accessibility.suspended == suspended {
            return;
        }
        let a = &mut self.accessibility;
        a.suspended = suspended;
        if !a.retain_next_scope_notice {
            a.output.clear();
        }
        a.content_clock = None;
        a.body_read = false;
        let releases = a.gestures.cancel();
        for action in releases {
            self.accessibility_gesture(action);
        }
        if !suspended {
            self.accessibility_announce();
        }
    }
    pub fn accessibility_finish_setup(&mut self, speech: Output, origin: Instant, focused: bool) {
        self.accessibility.output = speech;
        self.accessibility.origin = origin;
        // The final verification notice stays in this channel when the setup
        // object is destroyed. Resume rebuilding the real game's focus scope.
        self.accessibility.suspended = !focused;
        self.accessibility.scope.clear();
        self.accessibility.targets.clear();
        self.accessibility.focus = None;
        self.accessibility.body_read = false;
        self.accessibility.retain_next_scope_notice = true;
    }
    pub(super) fn accessibility_frame(&mut self, frame: &mut Frame) {
        if !cfg!(feature = "accessibility") {
            return;
        }
        if self.hd_import.help {
            self.accessibility.targets = vec![Target {
                id: "hd/help/close".into(),
                name:
                    "高清素材帮助。支持直接读取 ZIP，选择素材前先恢复原生窗口焦点。返回关闭帮助。"
                        .into(),
                rect: [0., 0., 1280., 720.],
                action: Action::Back,
            }];
            if self.accessibility.scope != "hd/help" {
                if let Some(id) = self.accessibility.focus.take() {
                    self.accessibility
                        .saved
                        .insert(self.accessibility.scope.clone(), id);
                }
                self.accessibility.scope = "hd/help".into();
                self.accessibility.focus = Some("hd/help/close".into());
                self.accessibility_announce();
            }
            return;
        }
        let mut targets = vec![];
        if let Some(name) = self.accessibility_body() {
            targets.push(Target {
                id: "play/body".into(),
                name,
                rect: self.accessibility.body_rect.unwrap_or([0.; 4]),
                action: Action::Advance,
            });
        } else if self.view == View::Play && self.hidden {
            targets.push(Target {
                id: "play/show".into(),
                name: "显示对话框".into(),
                rect: [0., 0., 1280., 720.],
                action: Action::ToggleDialogue,
            });
        }
        for b in &self.buttons {
            if b.rect[2] > 1200. && b.rect[3] > 650. {
                continue;
            }
            let semantic = b.semantic.clone().or_else(|| {
                if let Action::Gallery(control) = &b.action {
                    self.accessibility_gallery_control(control)
                } else {
                    action_semantic(&b.action).map(|(id, fallback)| {
                        let [x, y, w, h] = b.rect;
                        let labels = frame
                            .text
                            .iter()
                            .filter(|t| {
                                let cx = t.rect[0] + t.rect[2] * 0.5;
                                let cy = t.rect[1] + t.rect[3] * 0.5;
                                t.color[3] > 0
                                    && cx >= x
                                    && cx <= x + w
                                    && cy >= y
                                    && cy <= y + h
                                    && t.value.chars().any(char::is_alphanumeric)
                            })
                            .map(|t| t.value.as_str())
                            .collect::<Vec<_>>();
                        (
                            id,
                            if labels.is_empty() {
                                fallback
                            } else {
                                labels.join("，")
                            },
                        )
                    })
                }
            });
            if let Some((id, name)) = semantic {
                if self.view == View::Settings
                    && let Some(group) =
                        self.accessibility.choice_groups.iter().find(|group| {
                            id == group.id || id.starts_with(&format!("{}/", group.id))
                        })
                {
                    let group_id = format!("settings/choice/{}", group.id);
                    if !targets.iter().any(|t| t.id == group_id) {
                        if let Some((caption, _)) = group.choices.get(group.selected) {
                            targets.push(Target {
                                id: group_id,
                                name: format!("{}，{}", group.heading, caption),
                                rect: group.rect,
                                action: group.activate.clone(),
                            });
                        }
                    }
                    continue;
                }
                let name = self.accessibility_state_name(&id, &b.action, name);
                if targets.iter().all(|t| t.id != id) {
                    targets.push(Target {
                        id: id.clone(),
                        name: name.clone(),
                        rect: b.rect,
                        action: b.action.clone(),
                    });
                }
            }
        }
        if self.view == View::History {
            let mut rows = self.accessibility_history_targets();
            rows.append(&mut targets);
            targets = rows;
        }
        if self.view == View::MusicRoom {
            let mut tracks = self.accessibility_music_targets();
            tracks.append(&mut targets);
            targets = tracks;
        }
        if self.view == View::CgGallery {
            let mut groups = self.accessibility_gallery_targets();
            targets.retain(|t| !groups.iter().any(|g| g.id == t.id));
            groups.append(&mut targets);
            targets = groups;
        }
        if self.view == View::Achievements {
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
        if self.view == View::Timeline {
            // Explicit semantic regions, independent of the renderer's draw order.
            targets.sort_by_key(|t| {
                if t.id == "timeline/tree" {
                    1
                } else if t.id.starts_with("timeline/details/") || t.id.starts_with("tl-detail-") {
                    2
                } else {
                    0
                }
            });
        }
        if self.view == View::Settings && self.settings_tab == 3 && self.panel.reset.is_none() {
            for (i, character) in crate::audio::VOICE_CHARACTERS.iter().enumerate() {
                if !targets
                    .iter()
                    .any(|t| matches!(t.action,Action::SelectVoice(index) if index==i))
                {
                    targets.push(Target {
                        id: format!("voice/select/{i}"),
                        name: character.name.into(),
                        rect: [
                            490. + (i % 4) as f32 * 166.,
                            281. + (i / 4) as f32 * 38.,
                            162.,
                            36.,
                        ],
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
        if scope.ends_with("/confirm") {
            targets.retain(|t| t.id.starts_with("confirm/"));
            targets.sort_by_key(|t| t.id != "confirm/false");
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
            for text in &frame.text {
                let timeline_list_text = self.view == View::Timeline
                    && matches!(
                        text.id.as_str(),
                        "tl-results" | "tl-results-count" | "tl-empty-results" | "tl-shield-note"
                    );
                if scope.ends_with("/confirm") && !text.id.starts_with("confirm") {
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
                let timeline_y = y;
                if self.view == View::Timeline
                    && timeline_y >= 64.
                    && timeline_y < self.timeline.bottom()
                    && !timeline_list_text
                {
                    // Scene labels are represented by the unified tree, whose
                    // focus owns graph navigation. The detail strip is separate.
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
                    if !spoken.contains(&name) {
                        return false;
                    }
                    let same_widget = target.id == text.id;
                    let settings_label = self.view == View::Settings
                        && center.0 < target.rect[0]
                        && (center.1 - target.rect[1] - target.rect[3] * 0.5).abs() < 25.
                        && spoken.starts_with(&name);
                    let settings_value = self.view == View::Settings
                        && text.id.strip_suffix("_value") == Some(target.id.as_str());
                    same_widget
                        || contains(target.rect, center)
                        || settings_label
                        || settings_value
                        || scope.ends_with("/confirm")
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
            if self.view == View::Timeline {
                targets.sort_by(|a, b| {
                    let region = Self::accessibility_timeline_region(&a.id);
                    region
                        .cmp(&Self::accessibility_timeline_region(&b.id))
                        .then_with(|| {
                            let a_text = matches!(a.action, Action::Ignore);
                            let b_text = matches!(b.action, Action::Ignore);
                            if region == 2 && a_text != b_text {
                                b_text.cmp(&a_text)
                            } else if region < 2 || a_text && b_text {
                                a.rect[1]
                                    .total_cmp(&b.rect[1])
                                    .then(a.rect[0].total_cmp(&b.rect[0]))
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                });
            }
        }
        if self.view == View::Settings && self.settings_tab == 4 && !self.controller.system_pad {
            // Traverse the operation list and its bindings in screen order;
            // the keyboard illustration follows the editable operation list.
            targets.sort_by_key(|t| {
                if t.id.starts_with("binding/diagram/") {
                    2
                } else if t.id.starts_with("binding/row/")
                    || t.id.starts_with("binding/edit/")
                    || t.id.starts_with("binding/add/")
                {
                    1
                } else {
                    0
                }
            });
            if let Some(edit) = &self.inputs.edit {
                let capture_focus = edit.focused_tool.map(|i| format!("binding/tool/{i}"));
                targets.retain(|t| {
                    t.id.starts_with("binding/tool/")
                        || t.id.starts_with("binding/diagram/")
                        || t.id.contains("keyboard_detail")
                });
                if capture_focus.is_some() {
                    self.accessibility.focus = capture_focus;
                }
            }
        }
        let a = &mut self.accessibility;
        let changed = scope != a.scope;
        if changed {
            a.pending_focus = None;
            let natural_end =
                a.scope.starts_with("Play") && matches!(self.view, View::Title | View::End);
            if let Some(id) = a.focus.take() {
                a.saved.insert(a.scope.clone(), id);
            }
            a.scope = scope;
            a.focus = a.saved.get(&a.scope).cloned();
            if self.view == View::Title {
                a.focus = Some(format!("title/{}", self.title.selection));
            }
            if a.scope.ends_with("/confirm") {
                a.focus = None;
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
                regional.or_else(|| a.targets.first().map(|t| t.id.clone()))
            };
        }
        if changed || previous != a.focus {
            self.accessibility_announce();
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
        if self.view == View::Settings {
            scope.push_str(&format!("/{}", self.settings_tab));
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

        scope
    }
    fn accessibility_announce(&mut self) {
        let Some(target) = self.accessibility.current().cloned() else {
            return;
        };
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
        if let Action::Choice(index) = target.action {
            self.accessibility_choice_focus(index);
        }
        if let Action::TitleSelect(index) = target.action {
            self.accessibility_title_focus(index);
        }
        if let Action::HistoryRead(index)
        | Action::HistoryJump(index)
        | Action::FavoriteLine(index) = target.action
        {
            self.accessibility_history_reveal(index);
        } else if target.id.starts_with("history/")
            && let Some(index) = target.id.split('/').nth(1).and_then(|s| s.parse().ok())
        {
            self.accessibility_history_reveal(index);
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
        }
        if self.view == View::Settings {
            self.panel.focus = Some(self.menu.local_rect(false, target.rect));
            self.menu.keyboard = true;
            if let Action::SettingsShortcut(index) = target.action {
                self.settings_design.shortcut = index;
            } else if let Action::Binding(bindings::BindingAction::Edit(group, _)) = target.action {
                self.settings_design.shortcut = group as usize;
            }
        }
        if target.id == "play/body" {
            self.accessibility.body_read = false;
            self.accessibility_tick();
        } else {
            self.accessibility.answer(target.name);
        }
    }
    fn accessibility_move(&mut self, delta: i32) {
        let a = &mut self.accessibility;
        a.pending_focus = None;
        if a.targets.is_empty() {
            return;
        }
        let current = a
            .targets
            .iter()
            .position(|t| Some(&t.id) == a.focus.as_ref());
        let at = current.map_or_else(
            || if delta < 0 { a.targets.len() - 1 } else { 0 },
            |at| (at as i32 + delta).rem_euclid(a.targets.len() as i32) as usize,
        );
        let next = a.targets[at].id.clone();
        if a.focus.as_ref() != Some(&next) {
            a.focus = Some(next);
            let now = a.now();
            a.output.speech.note_input(now);
            self.accessibility_feedback(2);
            self.accessibility_announce();
        }
    }
    fn accessibility_timeline_region(id: &str) -> u8 {
        if id.starts_with("timeline/details/") || id.starts_with("tl-detail-") {
            2
        } else if id == "timeline/tree"
            || id == "tl-results-back"
            || id.starts_with("timeline/result/")
            || id.starts_with("timeline/list/")
        {
            1
        } else {
            0
        }
    }
    fn accessibility_refresh(&mut self) {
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
    fn accessibility_move_in_timeline_region(&mut self, delta: i32) {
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
        self.accessibility.focus = Some(items[next].clone());
        self.accessibility_announce();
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
    pub(super) fn accessibility_key(&mut self, key: &Key) -> Option<Signal> {
        if self.view == View::Play
            && matches!(key, Key::Named(NamedKey::Space))
            && matches!(self.mapped_action("Space"), Some(Action::ToggleDialogue))
        {
            // Preserve the game's hide shortcut. Enter confirms game-owned
            // focus, as do the touch and gamepad confirmation actions.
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
        let now = self.accessibility.now();
        self.accessibility.output.speech.note_input(now);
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
                    NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::Home | NamedKey::End
                )
            )
        {
            return self.accessibility_archive_key(key);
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
                if regions[next] == 1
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
                    self.accessibility.focus = Some(target.id.clone());
                    self.accessibility_announce();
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
        if self.view == View::Settings
            && matches!(
                key,
                Key::Named(
                    NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End
                )
            )
            && let Some(id) = self
                .accessibility
                .focus
                .as_deref()
                .and_then(|id| id.strip_prefix("settings/choice/"))
            && let Some(group) = self
                .accessibility
                .choice_groups
                .iter()
                .find(|g| g.id == id)
                .cloned()
        {
            let enabled: Vec<_> = group
                .choices
                .iter()
                .enumerate()
                .filter(|(_, (_, action))| !matches!(action, Action::Ignore))
                .collect();
            if !enabled.is_empty() {
                let at = enabled
                    .iter()
                    .position(|(i, _)| *i == group.selected)
                    .unwrap_or(0);
                let next = match key {
                    Key::Named(NamedKey::Home) => 0,
                    Key::Named(NamedKey::End) => enabled.len() - 1,
                    Key::Named(NamedKey::ArrowLeft) => at.saturating_sub(1),
                    _ => (at + 1).min(enabled.len() - 1),
                };
                let result = if next != at {
                    self.perform(enabled[next].1.1.clone())
                } else {
                    Signal::None
                };
                self.frame();
                self.accessibility_announce();
                return Some(result);
            }
            return Some(Signal::None);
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
                        self.frame();
                        self.accessibility_announce();
                    }
                    Some(Action::Music(music_room::Control::Volume(_))) => {
                        self.perform(Action::Music(music_room::Control::Volume(
                            direction as f32 * 0.01,
                        )));
                        self.frame();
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
                self.frame();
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
                self.accessibility_feedback(0);
                if matches!(target.action, Action::Ignore) {
                    self.accessibility.answer(target.name);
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
                    Action::Timeline(timeline::Control::Result(_))
                );
                let timeline_state = matches!(
                    target.action,
                    Action::Timeline(
                        timeline::Control::Unfinished
                            | timeline::Control::Favorites
                            | timeline::Control::Shield
                            | timeline::Control::DetailPage(_)
                    )
                );
                let result = if let Action::PickArchive(slot) = target.action {
                    self.accessibility_archive_request(slot);
                    Signal::None
                } else {
                    self.perform(target.action)
                };
                self.frame();
                if achievement_details {
                    self.accessibility.focus = Some("achievement/details".into());
                    self.accessibility_announce();
                }
                if timeline_details {
                    self.accessibility_focus("timeline/details/text/tl-detail-meta");
                }
                if !timeline_state
                    && let Some(current) = self
                        .accessibility
                        .current()
                        .filter(|t| t.id == target.id && t.name != target.name)
                        .cloned()
                {
                    self.accessibility.answer(current.name);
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
    pub(super) fn accessibility_gesture(&mut self, action: gesture::Action) -> Signal {
        use gesture::Action as G;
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
            G::Skip => return self.perform(Action::Skip),
            G::SkipHoldStart => self.set_skip_held(true),
            G::SkipHoldEnd => self.set_skip_held(false),
            G::Explore(x, y) => {
                if self.view == View::Timeline && self.accessibility_timeline_explore(x, y) {
                    self.accessibility.focus = Some("timeline/tree".into());
                    return Signal::None;
                }
                let target = self
                    .accessibility
                    .targets
                    .iter()
                    .rev()
                    .find(|t| contains(t.rect, (x, y)))
                    .map(|t| t.id.clone());
                if target.is_some() && target != self.accessibility.focus {
                    self.accessibility.focus = target;
                    self.accessibility_announce();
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
