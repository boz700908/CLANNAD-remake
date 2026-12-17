//! Shared confirmation layout and story-aware selection of the portrait beside it.
use super::archive::Archive;
use super::hd_import::{Control as HdControl, Prompt, Status as HdStatus};
use super::settings_design::{PORTRAITS, color, rounded_all_corners as rounded};
use super::settings_input::ResetScope;
use super::{Action, Button, Frame, Rect, Signal, Ui, View, contains};
use crate::audio::{VOICE_CHARACTERS, actor_group, voice_actor};
mod paper;
use clannad_remake::{
    assets::{self, Art},
    story::{Engine, Node},
};
use paper::{Paper, label_at};
use std::{
    collections::{HashMap, hash_map::RandomState},
    hash::BuildHasher,
    iter,
};
use winit::keyboard::{Key, NamedKey};

const QUIT_PORTRAITS: [&str; 5] = ["CGNG10", "CGNG12Z", "CGNG13Z", "CGNG14Z", "CGNG17Z"];
const LINE_HEIGHT: f32 = 27.;

#[derive(Default)]
pub(super) struct State {
    portrait: Option<Portrait>,
    last_quit: Option<usize>,
    overlay_start: Option<std::time::Instant>,
    portrait_bounds: HashMap<usize, Option<Rect>>,
}

#[derive(Clone, Copy)]
struct Portrait {
    art: &'static Art,
    bounds: Rect,
}

impl State {
    pub(super) fn begin_overlay(&mut self) {
        self.overlay_start = Some(std::time::Instant::now());
    }

    fn check(&mut self, art: &'static Art) -> Option<Portrait> {
        let bounds = (*self
            .portrait_bounds
            .entry(art.texture)
            .or_insert_with(|| visible_portrait_bounds(art)))?;
        Some(Portrait { art, bounds })
    }

    fn quit_portrait(&mut self, now: std::time::Instant) -> Option<Portrait> {
        let mut choices: Vec<_> = QUIT_PORTRAITS
            .into_iter()
            .filter_map(assets::art)
            .filter_map(|art| self.check(art))
            .collect();
        if choices.len() > 1 {
            choices.retain(|p| Some(p.art.texture) != self.last_quit);
        }
        if choices.is_empty() {
            return None;
        }
        let portrait = choices[RandomState::new().hash_one(now) as usize % choices.len()];
        self.last_quit = Some(portrait.art.texture);
        Some(portrait)
    }

    fn scene_alternative(
        &mut self,
        original: &'static Art,
        background: &str,
        engine: &Engine,
        archive: &Archive,
    ) -> Option<Portrait> {
        let prefix = original.resource.get(..4)?;
        let current = engine.node();
        let source = current.source.as_ref()?;
        let ranges = archive.scene_ranges(current);
        let scene = archive.scene_entry(current);
        let previous = engine.history_nodes().rev().find_map(|node| {
            archive
                .scene_entry(node)
                .filter(|entry| Some(*entry) != scene)
        });
        let following = iter::successors(Some(current), |node| {
            if !node.choices.is_empty() {
                return None;
            }
            engine.node_by_id(node.next.as_deref()?)
        })
        .take(96)
        .find_map(|node| {
            archive
                .scene_entry(node)
                .filter(|entry| Some(*entry) != scene)
        });
        let route_neighbors = [previous, following];
        let nodes = &engine.story.nodes;
        let current_index = nodes.iter().position(|node| node.id == current.id)?;
        let mut candidates = HashMap::new();
        for (index, node) in nodes.iter().enumerate() {
            let same_background = background.starts_with("BG") && node.background == background;
            let script_position = node.source.as_ref().filter(|pos| pos.scene == source.scene);
            let rank = match (script_position, &ranges) {
                (Some(pos), Some((scene, _))) if scene.contains(&pos.line) => {
                    u8::from(!same_background)
                }
                _ if same_background => 2,
                (Some(pos), Some((_, neighbors))) if neighbors.contains(&pos.line) => 3,
                _ if archive
                    .scene_entry(node)
                    .is_some_and(|entry| route_neighbors.contains(&Some(entry))) =>
                {
                    3
                }
                _ => continue,
            };
            let distance = script_position.map_or(u32::MAX, |pos| pos.line.abs_diff(source.line));
            for sprite in node
                .portraits
                .iter()
                .filter(|sprite| sprite.starts_with(prefix))
            {
                let weight = (rank, distance, index.abs_diff(current_index));
                candidates
                    .entry(sprite.as_str())
                    .and_modify(|old: &mut (u8, u32, usize)| *old = (*old).min(weight))
                    .or_insert(weight);
            }
        }
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_unstable_by_key(|&(resource, weight)| (weight, resource));
        candidates
            .into_iter()
            .filter_map(|(resource, _)| assets::portrait_art(resource, background))
            .find_map(|art| self.check(art))
    }

    fn settings_portrait(&mut self, original: &'static Art) -> Option<Portrait> {
        let prefix = original.resource.get(..4)?;
        self.check(original).or_else(|| {
            assets::CHAPTER_ART
                .iter()
                .filter(|art| {
                    art.resource.starts_with(prefix)
                        && art.resource != original.resource
                        && !art.resource.contains('_')
                })
                .find_map(|art| self.check(art))
        })
    }
}

struct Dialog {
    question: String,
    detail: String,
    accept: &'static str,
    yes: Action,
    no: Action,
    portrait: Option<Portrait>,
    danger: bool,
}

struct Layout {
    card: Rect,
    cancel: Rect,
    accept: Rect,
}

impl Dialog {
    fn layout(&self, supplement: Option<&Prompt>) -> Layout {
        // Match the 1280 × 720 preview. A short question needs no reserved body row.
        let width = if self.question.chars().count() <= 8
            && self.detail.lines().count() <= 1
            && supplement.is_none()
        {
            414.
        } else if self.portrait.is_some() {
            458.
        } else {
            490.
        };
        let lines = self.detail.lines().count();
        let body = if lines == 0 {
            0.
        } else {
            10. + lines as f32 * LINE_HEIGHT
        };
        let list = supplement.map_or(0., |p| {
            // Keep the controls stationary on the last, partially filled page.
            let rows = p.sections.len().min(Prompt::PAGE_SIZE).div_ceil(2);
            67. + rows as f32 * LINE_HEIGHT + if p.page_count() > 1 { 38. } else { 0. }
        });
        let height = 168. + body + list;
        let center = if self.portrait.is_some() { 486. } else { 640. };
        let top = (720. - height) / 2.;
        let button_width = if self.accept.chars().count() >= 6 {
            165.
        } else {
            148.
        };
        let y = top + height - 65.;
        Layout {
            card: [center - width / 2., top, width, height],
            cancel: [center - button_width - 10., y, button_width, 40.],
            accept: [center + 10., y, button_width, 40.],
        }
    }
}

fn character_portrait(index: usize, background: &str) -> Option<&'static Art> {
    let (resource, _) = PORTRAITS.get(index)?;
    assets::portrait_art(resource, background)
}

fn sprite_character(resource: &str) -> Option<usize> {
    let prefix = resource.get(..4)?;
    PORTRAITS
        .iter()
        .position(|(portrait, _)| portrait.starts_with(prefix))
}

fn speaking_character(node: &Node) -> Option<usize> {
    if let Some(index) = node.voice.as_deref().map(|id| actor_group(voice_actor(id)))
        && index < PORTRAITS.len()
    {
        return Some(index);
    }
    if let Some(index) = VOICE_CHARACTERS.iter().position(|c| c.name == node.speaker) {
        return Some(index);
    }
    // The compiled dialogue uses both full names and short names.
    match node.speaker.as_str() {
        "渚" | "古河" | "＄渚" | "＄名前＿渚" => Some(0),
        "杏" => Some(1),
        "琴美" => Some(2),
        "智代" => Some(3),
        "风子" | "風子" => Some(4),
        "宫泽" | "宮沢" | "有纪宁" => Some(5),
        "椋" => Some(6),
        "春原" => Some(7),
        "美佐枝" => Some(8),
        "秋生" | "古河·父" | "古河・父" | "＄名前＿秋生" => Some(9),
        "早苗" => Some(10),
        "公子" => Some(11),
        "芽衣" => Some(12),
        "幸村" => Some(13),
        "芳野" => Some(14),
        "胜平" | "勝平" => Some(15),
        "直幸" | "父亲" | "親父" => Some(16),
        "牡丹" | "ボタン" => Some(17),
        _ => None,
    }
}

fn cg_character(resource: &str) -> Option<usize> {
    // These are authored focal characters for the actual shots. The file family
    // alone is insufficient: FGKY02 depicts Ryou, while FGKY01 depicts Kyou.
    match resource {
        "FGNG01A" | "FGNG01B" | "FGNG01C" | "FGNG01D" | "FGNG01E" | "FGNG02A" | "FGNG02B"
        | "FGNG02C" | "FGNG02D" | "FGNG02E" | "FGNG02F" | "FGNG03" => Some(0),
        "FGKY01A" | "FGKY01B" | "FGKY01C" => Some(1),
        "FGKT01A" | "FGKT01B" | "FGKT01C" | "FGKT02A" | "FGKT02B" | "FGKT02C" | "FGKT02D"
        | "FGKT02E" | "FGKT02F" => Some(2),
        "FGFU01A" | "FGFU01B" => Some(4),
        "FGKY02D" | "FGKY02E" | "FGKY02F" | "FGKY02J" | "FGKY02K" | "FGKY02L" => Some(6),
        _ => None,
    }
}

impl Ui {
    fn story_confirmation_portrait(&self) -> Option<&'static Art> {
        let state = &self.director.state;
        let outgoing = state
            .transition
            .as_ref()
            .filter(|t| t.progress(self.director.now_ms) < 0.5);
        let (background, portraits) = outgoing.map_or(
            (state.resource.as_str(), state.portraits.as_slice()),
            |transition| {
                (
                    transition.from.as_str(),
                    transition.from_portraits.as_slice(),
                )
            },
        );
        let drawn = |resource: &str| assets::portrait_art(resource, background);
        if outgoing.is_none()
            && let Some(change) = &state.portrait_change
            && self.director.now_ms.saturating_sub(change.started_ms) >= change.duration_ms / 2
            && let Some(portrait) = drawn(&change.resource)
        {
            return Some(portrait);
        }
        let mut standalone = portraits.iter().filter_map(|id| drawn(id));
        if let Some(first) = standalone.next() {
            if standalone.next().is_none() {
                return Some(first);
            }
            let recent = self
                .engine
                .history_nodes()
                .rev()
                .zip(self.direction_history.iter().rev())
                .take_while(|(_, past)| {
                    past.state.resource == background && past.state.portraits == portraits
                })
                .map(|(node, _)| node);
            return iter::once(self.engine.node())
                .chain(recent)
                .find_map(|node| {
                    let actor = speaking_character(node)?;
                    portraits
                        .iter()
                        .rev()
                        .find(|id| sprite_character(id) == Some(actor))
                        .and_then(|id| drawn(id))
                });
        }
        cg_character(background).and_then(|index| character_portrait(index, background))
    }

    pub(super) fn open_navigation_confirmation(&mut self) {
        self.confirmation.portrait = match self.view {
            View::QuitConfirm => self.confirmation.quit_portrait(self.last_tick),
            View::TitleConfirm => self.story_confirmation_portrait().and_then(|art| {
                let state = &self.director.state;
                let background = state
                    .transition
                    .as_ref()
                    .filter(|t| t.progress(self.director.now_ms) < 0.5)
                    .map_or(state.resource.as_str(), |t| t.from.as_str());
                self.confirmation.check(art).or_else(|| {
                    self.confirmation.scene_alternative(
                        art,
                        background,
                        &self.engine,
                        &self.archive,
                    )
                })
            }),
            _ => return,
        };
        self.panel.focus = Some(self.navigation_confirmation().layout(None).cancel);
    }

    pub(super) fn confirmation_replaces_stage_portraits(&self) -> bool {
        self.view == View::TitleConfirm && self.confirmation.portrait.is_some()
    }

    fn navigation_confirmation(&self) -> Dialog {
        let quit = self.view == View::QuitConfirm;
        let (question, accept, yes) = if quit {
            ("确定退出游戏吗？", "退出游戏", Action::Quit)
        } else {
            ("返回标题画面？", "返回标题", Action::Open(View::Title))
        };
        Dialog {
            question: question.into(),
            detail: if quit || self.review_mode || self.director.state.message.is_none() {
                ""
            } else {
                "当前阅读位置将自动保存。"
            }
            .into(),
            accept,
            yes,
            no: Action::Back,
            portrait: self.confirmation.portrait,
            danger: quit,
        }
    }

    pub(super) fn navigation_confirmation_key(&mut self, key: &Key) -> Option<Signal> {
        let dialog = self.navigation_confirmation();
        let Layout { cancel, accept, .. } = dialog.layout(None);
        self.menu.keyboard = true;
        let confirming = self.panel.focus == Some(accept);
        let action = match key {
            Key::Named(NamedKey::Escape) => dialog.no,
            Key::Named(NamedKey::Enter | NamedKey::Space) if self.menu.pointer_ready() => {
                if confirming {
                    dialog.yes
                } else {
                    dialog.no
                }
            }
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Tab) => {
                self.panel.focus = Some(match key {
                    Key::Named(NamedKey::ArrowLeft) => cancel,
                    Key::Named(NamedKey::ArrowRight) => accept,
                    _ if confirming => cancel,
                    _ => accept,
                });
                return Some(Signal::None);
            }
            _ if crate::bindings::keyboard(key)
                .and_then(|input| self.settings.bindings.owner(&input))
                .is_some_and(|(group, _)| group == crate::bindings::Shortcut::Fullscreen) =>
            {
                return None;
            }
            _ => return Some(Signal::None),
        };
        Some(self.perform(action))
    }

    fn reset_dialog(&self, scope: ResetScope) -> Dialog {
        let (question, detail, accept, portrait) = match scope {
            ResetScope::Character(i) => (
                format!("恢复{}的语音设置？", VOICE_CHARACTERS[i].name),
                "将开启配音，并将相对音量恢复为 100%。",
                "恢复语音设置",
                self.confirmation.portrait,
            ),
            ResetScope::Bindings => (
                "恢复默认键位？".into(),
                "键盘和鼠标将恢复默认分配。",
                "恢复键位",
                None,
            ),
            ResetScope::All => (
                "恢复所有设置？".into(),
                "所有环境设置、文字样式和窗口模式将恢复默认。\n存档和已读记录会保留。",
                "恢复全部设置",
                None,
            ),
            ResetScope::Page(i) => {
                let (name, detail) = match i {
                    0 => ("显示", "窗口模式、动画、不透明度和帧率限制将恢复默认。"),
                    1 => ("阅读", "文字速度、自动阅读、快进等选项将恢复默认。"),
                    2 => (
                        "声音",
                        "各路音量、语音时的音乐音量及后台静音等选项\n将恢复默认。",
                    ),
                    3 => (
                        "角色语音",
                        "将开启所有角色的配音，并将各角色的相对音量\n恢复为 100%。",
                    ),
                    5 => (
                        "文本与字体",
                        "将恢复中文、日文和界面的默认文字样式，\n并切回仅中文模式。",
                    ),
                    _ => ("系统", "键盘和鼠标将恢复默认分配。"),
                };
                (
                    format!("恢复「{name}」默认设置？"),
                    detail,
                    "恢复本页默认",
                    None,
                )
            }
        };
        Dialog {
            question,
            detail: detail.into(),
            accept,
            yes: Action::ConfirmReset,
            no: Action::CancelReset,
            danger: matches!(scope, ResetScope::All),
            portrait,
        }
    }

    pub(super) fn open_reset_confirmation(&mut self, scope: ResetScope) {
        self.confirmation.portrait = match scope {
            ResetScope::Character(index) => {
                let background = &self.director.state.resource;
                character_portrait(index, background).and_then(|art| {
                    self.confirmation
                        .check(art)
                        .or_else(|| {
                            (self.previous != View::Title)
                                .then(|| {
                                    self.confirmation.scene_alternative(
                                        art,
                                        background,
                                        &self.engine,
                                        &self.archive,
                                    )
                                })
                                .flatten()
                        })
                        .or_else(|| self.confirmation.settings_portrait(art))
                })
            }
            _ => None,
        };
        self.confirmation.begin_overlay();
        self.panel.reset = Some(scope);
        self.panel.focus = Some(self.reset_dialog(scope).layout(None).cancel);
    }

    pub(super) fn draw_navigation_confirmation(&mut self, frame: &mut Frame) {
        self.draw_confirmation(frame, self.navigation_confirmation());
    }

    pub(super) fn draw_reset_confirmation(&mut self, frame: &mut Frame, scope: ResetScope) {
        self.draw_overlay_confirmation(frame, self.reset_dialog(scope));
    }

    pub(super) fn draw_hd_confirmation(&mut self, frame: &mut Frame) {
        let Some(prompt) = &self.hd_import.prompt else {
            return;
        };
        let dialog = Dialog {
            question: prompt.title.into(),
            detail: prompt.detail.clone(),
            accept: prompt.status.select(),
            yes: Action::Hd(HdControl::Pick),
            no: Action::Hd(HdControl::Cancel),
            portrait: None,
            danger: false,
        };
        self.draw_overlay_confirmation(frame, dialog);
    }

    fn draw_overlay_confirmation(&mut self, frame: &mut Frame, dialog: Dialog) {
        self.buttons.clear();
        self.panel.sliders.clear();
        frame.begin_overlay();
        let first_quad = frame.quads.len();
        let first_text = frame.text.len();
        frame.rect([0., 0., 1280., 720.], color([11, 33, 46], 0.48));
        self.draw_confirmation(frame, dialog);
        // Navigation panels already use the menu transition. Settings stay in place
        // while the overlay fades in, so input always uses its final coordinates.
        if !self.settings.no_window_animation
            && let Some(start) = self.confirmation.overlay_start
        {
            let t = (start.elapsed().as_secs_f32() / 0.22).min(1.);
            let opacity = 1. - (1. - t).powi(3);
            for quad in &mut frame.quads[first_quad..] {
                quad.tint[3] *= opacity;
                quad.bottom_tint[3] *= opacity;
            }
            for text in &mut frame.text[first_text..] {
                text.color[3] = (text.color[3] as f32 * opacity) as u8;
            }
        }
    }

    fn draw_confirmation(&mut self, frame: &mut Frame, dialog: Dialog) {
        let paper = Paper::new(self.menu_scene_is_dark());
        if let Some(portrait) = dialog.portrait {
            draw_portrait(frame, portrait.art, portrait.bounds, paper.dark);
        }
        let sections = self
            .hd_import
            .prompt
            .as_ref()
            .filter(|p| !p.sections.is_empty());
        let layout = dialog.layout(sections);
        let [x, y, width, _] = layout.card;
        paper.draw(frame, &layout);
        let heading_id = if self.hd_import.prompt.is_some() {
            "hd_import_heading"
        } else if self.panel.reset.is_some() {
            "reset_heading"
        } else {
            "panel_heading"
        };
        let size = if dialog.question.chars().count() > 9 {
            25.
        } else {
            27.
        };
        label_at(
            frame,
            heading_id,
            &dialog.question,
            [x + 40., y + 26., width - 80., 42.],
            size,
            paper.ink,
            true,
        );
        if !dialog.detail.is_empty() {
            let height = dialog.detail.lines().count() as f32 * LINE_HEIGHT;
            label_at(
                frame,
                "confirm_detail",
                &dialog.detail,
                [x + 24., y + 74., width - 48., height],
                17.,
                paper.muted,
                false,
            );
        }

        let cursor = self.menu.local_point(false, self.cursor);
        let hover = (!self.menu.keyboard).then_some(cursor);
        let manage = self
            .hd_import
            .prompt
            .as_ref()
            .is_some_and(|p| p.status == HdStatus::Ready);
        let default = if manage { layout.accept } else { layout.cancel };
        let focus = *self.panel.focus.get_or_insert(default);
        let selected = if hover.is_some_and(|pt| contains(layout.accept, pt)) {
            layout.accept
        } else if hover.is_some_and(|pt| contains(layout.cancel, pt)) {
            layout.cancel
        } else {
            focus
        };
        if let Some(prompt) = sections {
            draw_sections(
                frame,
                &paper,
                &layout,
                prompt,
                focus,
                hover,
                &mut self.buttons,
            );
        }
        // A complete pack only needs a secondary repair action. Default to Done.
        let buttons = if manage {
            [
                (layout.cancel, dialog.accept, dialog.yes, false),
                (layout.accept, "完成", dialog.no, true),
            ]
        } else {
            [
                (layout.cancel, "取消", dialog.no, false),
                (layout.accept, dialog.accept, dialog.yes, true),
            ]
        };
        for (rect, label, action, accept) in buttons {
            paper.button(
                frame,
                rect,
                label,
                accept,
                accept && dialog.danger,
                rect == selected,
            );
            let spoken = if !accept {
                format!("{}，{}，{label}", dialog.question, dialog.detail)
            } else {
                label.into()
            };
            self.buttons.push(Button::named(
                format!("confirm/{accept}"),
                spoken,
                rect,
                action,
            ));
        }
    }
}

fn draw_sections(
    f: &mut Frame,
    paper: &Paper,
    layout: &Layout,
    prompt: &Prompt,
    focus: Rect,
    hover: Option<(f32, f32)>,
    buttons: &mut Vec<Button>,
) {
    let [x, y, width, _] = layout.card;
    let left = x + 26.;
    let col = (width - 52.) * 0.5;
    let start = y + 111.;
    let rows = prompt.sections.len().min(Prompt::PAGE_SIZE).div_ceil(2);
    let end = start + rows as f32 * LINE_HEIGHT + 7.;
    for line_y in [start - 8., end] {
        paper.rule(f, [left, line_y, width - 52., 1.]);
    }
    for (i, section) in prompt.visible_sections().iter().enumerate() {
        let rect = [
            left + (i % 2) as f32 * col,
            start + (i / 2) as f32 * LINE_HEIGHT,
            col - 4.,
            LINE_HEIGHT,
        ];
        let units: f32 = section
            .chars()
            .map(|c| if c.is_ascii() { 0.62 } else { 1. })
            .sum();
        let size = (rect[2] / units.max(1.)).min(16.);
        label_at(
            f,
            format!("confirm_chapter_{i}"),
            section,
            rect,
            size,
            paper.muted,
            false,
        );
    }
    label_at(
        f,
        "confirm_supplement_hint",
        "可多选 2× 或 4× ZIP，已有高清图不会降级。",
        [left, end + 8., width - 52., 27.],
        17.,
        paper.muted,
        false,
    );
    if prompt.page_count() <= 1 {
        return;
    }
    let mid = x + width / 2.;
    let top = end + 37.;
    label_at(
        f,
        "confirm_page",
        format!("{} / {}", prompt.page + 1, prompt.page_count()),
        [mid - 40., top + 3., 80., 25.],
        16.,
        paper.accent,
        false,
    );
    for (id, delta, dx, enabled) in [
        ("hd_previous", -1, -84., prompt.page > 0),
        ("hd_next", 1, 40., prompt.page + 1 < prompt.page_count()),
    ] {
        let rect = [mid + dx, top, 44., 32.];
        let active = enabled && (rect == focus || hover.is_some_and(|p| contains(rect, p)));
        if active {
            rounded(f, rect, color(paper.accent, 0.18), 16., 0.);
        }
        let label = if delta < 0 { "〈" } else { "〉" };
        label_at(
            f,
            id,
            label,
            [rect[0], top + 2., 44., 28.],
            18.,
            paper.accent,
            true,
        );
        if enabled {
            buttons.push(Button::new(rect, Action::Hd(HdControl::Page(delta))));
        } else {
            f.text.last_mut().unwrap().color[3] = 85;
        }
    }
}

// The bottom of a bust may be cropped. Exposed cuts along the head or sides
// become visible when the dialog places the sprite away from the stage edge.
fn visible_portrait_bounds(art: &Art) -> Option<Rect> {
    let pixels = match assets::decode_image(art.bytes?) {
        Ok(image) => image.into_rgba8(),
        Err(error) => {
            eprintln!("artwork {}: {error:#}", art.path);
            return None;
        }
    };
    let (width, height) = pixels.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    let (mut solid_left, mut solid_top, mut solid_right) = (width, height, 0);
    for (x, y, px) in pixels.enumerate_pixels() {
        if px[3] > 12 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        if px[3] >= 128 {
            solid_left = solid_left.min(x);
            solid_top = solid_top.min(y);
            solid_right = solid_right.max(x + 1);
        }
    }
    if solid_right <= solid_left || bottom <= top {
        return None;
    }

    // Near the canvas edge, a short run is meaningful. In transparent padding,
    // require a much longer straight run to distinguish an old cut from a contour.
    let scale = (width / art.size[0] as u32).max(1);
    let top_limit = if solid_top < 4 * scale {
        8 * scale
    } else {
        (right - left).div_ceil(8).max(24 * scale)
    };
    if has_straight_edge(
        (left..right).map(|x| pixels.get_pixel(x, solid_top)[3]),
        top_limit,
    ) {
        return None;
    }
    for x in [solid_left, solid_right - 1] {
        let side_limit = if x < 4 * scale || x + 4 * scale >= width {
            8 * scale
        } else {
            (bottom - top).div_ceil(8).max(24 * scale)
        };
        if has_straight_edge((top..bottom).map(|y| pixels.get_pixel(x, y)[3]), side_limit) {
            return None;
        }
    }
    // The crop and UV code uses logical PNG units for both 1x and 2x payloads.
    Some([left, top, right - left, bottom - top].map(|n| n as f32 / scale as f32))
}

fn has_straight_edge(alpha: impl Iterator<Item = u8>, limit: u32) -> bool {
    let mut run = 0;
    for value in alpha {
        run = if value >= 128 { run + 1 } else { 0 };
        if run >= limit {
            return true;
        }
    }
    false
}

fn draw_portrait(frame: &mut Frame, art: &Art, [x, y, w, h]: Rect, dark: bool) {
    let scale = (440. / w).min(620. / h);
    let (width, height) = (w * scale, h * scale);
    frame.image(
        [992. - width / 2., 720. - height, width, height],
        art.texture,
        1.,
    );
    let quad = frame.quads.last_mut().unwrap();
    quad.fixed_in_menu = true;
    quad.uv = [
        x / art.size[0],
        y / art.size[1],
        w / art.size[0],
        h / art.size[1],
    ];
    if dark {
        quad.tint = [0.60, 0.63, 0.68, 1.];
        quad.bottom_tint = quad.tint;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::CONFIRM_TEXTURE;
    use crate::ui::tests::temporary_ui;

    #[test]
    fn compact_dialog_keeps_cancel_selected_and_matches_both_hit_targets() {
        let (mut ui, path) = temporary_ui("compact-confirm");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::QuitConfirm));
        ui.menu.tick(1000, false);
        let layout = ui.navigation_confirmation().layout(None);
        assert_eq!(layout.card[2..], [414., 168.]);
        assert_eq!(ui.panel.focus, Some(layout.cancel));
        let frame = ui.frame();
        assert!(frame.quads.iter().any(|q| q.texture == CONFIRM_TEXTURE));
        for (id, rect) in [
            ("confirm_cancel", layout.cancel),
            ("confirm_accept", layout.accept),
        ] {
            let label = frame.text.iter().find(|t| t.id == id).unwrap();
            assert!(label.style.centered);
            assert!(ui.buttons.iter().any(|b| b.rect == rect));
            assert_eq!(rect[0] + rect[2] * 0.5, label.rect[0] + label.rect[2] * 0.5);
        }
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        assert_eq!(ui.panel.focus, Some(layout.accept));
        ui.key_pressed(&Key::Named(NamedKey::Escape));
        assert_eq!(ui.view, View::Title);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn supplement_keeps_actions_in_place_and_only_exposes_available_pages() {
        let (mut ui, path) = temporary_ui("compact-supplement");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.menu.tick(1000, false);
        ui.hd_import.prompt = Some(Prompt {
            status: HdStatus::Partial,
            title: "补充高清素材",
            detail: "缺少 28 张高清图，涉及以下章节或场景".into(),
            sections: (1..=7)
                .map(|i| format!("After Story · 第 {i} 章"))
                .collect(),
            page: 0,
        });
        let first = ui.frame();
        let accept = |f: &Frame| {
            f.text
                .iter()
                .find(|t| t.id == "confirm_accept")
                .unwrap()
                .rect
        };
        let rows = |f: &Frame| {
            f.text
                .iter()
                .filter(|t| t.id.starts_with("confirm_chapter_"))
                .count()
        };
        assert_eq!(rows(&first), 6);
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Hd(HdControl::Page(1))))
        );
        ui.key_pressed(&Key::Named(NamedKey::PageDown));
        let last = ui.frame();
        assert_eq!(rows(&last), 1);
        assert_eq!(accept(&first), accept(&last));
        assert!(last.text.iter().any(|t| t.value == "After Story · 第 7 章"));
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Hd(HdControl::Page(-1))))
        );
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Hd(HdControl::Page(1))))
        );
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.hd_import.prompt.is_none());
        assert_eq!(ui.view, View::Settings);
        let _ = std::fs::remove_dir_all(path);
    }
}
