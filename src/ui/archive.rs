//! Manual grid, open-ended list, and read-only branch history share a preview cache.
mod controls;
mod reader;
use super::*;
use crate::render::{Quad, TextStyle};
use chrono::{DateTime, Local};
use clannad_remake::story::Node;
use controls::{BranchPage, Prompt};
use glyphon::Weight;
use reader::{Event as ReadEvent, Pending, Reader, Request};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, NamedKey};

const PAGES: usize = 10;
const SLOTS_PER_PAGE: usize = 8;
const COLUMNS: usize = 4;
const LIST_PAGE: usize = PAGES - 1;
const LIST_FIRST: usize = LIST_PAGE * SLOTS_PER_PAGE + 1;
const LIST_TRACK: Rect = [1160., 144., 20., 433.];
const ROW_STEP: f32 = 55.;
const LIST_PREVIEW: Rect = [70., 1., 88., 48.];
const PAGE_RAIL: Rect = [762., 80., 418., 50.];

fn page_button(page: usize) -> Rect {
    let [x, y, w, h] = PAGE_RAIL;
    let width = w / PAGES as f32;
    [x + page as f32 * width, y, width, h]
}

#[derive(Deserialize)]
struct Section {
    title: String,
    date: String,
    entry_message: String,
}

#[derive(Clone)]
struct Card {
    picture: Vec<Quad>,
    date: String,
    title: String,
    line: String,
    saved_at: String,
}

#[derive(Default)]
enum Slot {
    #[default]
    Empty,
    Loading,
    Unavailable,
    Saved(Card),
}

#[derive(Default)]
pub(super) struct Archive {
    sections: HashMap<String, BTreeMap<u32, Section>>,
    page: usize,
    slots: [Slot; SLOTS_PER_PAGE],
    reader: Reader,
    pending: Option<Pending>,
    opening: bool,
    occupied: BTreeSet<usize>,
    branch_paths: Option<std::io::Result<Vec<PathBuf>>>,
    // Bounded to one visit to the album so external changes are picked up on reopen.
    recent: std::collections::VecDeque<(PathBuf, Card)>,
    requested_page: Option<usize>,
    requested_auto: bool,
    list: Vec<usize>,
    list_used: usize,
    scroll: usize,
    drag: Option<f32>,
    marker: settings_design::ValueMotion,
    page_hover: [f32; PAGES],
    footer_hover: Vec<(Rect, f32)>,
    quick: bool,
    resume: bool,
    branches: Option<BranchPage>,
    prompt: Option<Prompt>,
    selection: Option<usize>,
    navigation_step: isize,
    last_click: Option<(usize, Instant, (f32, f32))>,
}

impl Archive {
    pub(super) fn new(engine: &Engine) -> anyhow::Result<Self> {
        #[derive(Deserialize)]
        struct Catalog {
            scenes: Vec<Section>,
        }
        let catalog: Catalog =
            serde_json::from_str(include_str!("../../assets/story/timeline-scenes.json"))?;
        let mut archive = Self::default();
        for mut section in catalog.scenes {
            section.title = clannad_remake::local_content::title(&section.title);
            if let Some(source) = engine
                .node_by_id(&section.entry_message)
                .and_then(|n| n.source.as_ref())
            {
                archive
                    .sections
                    .entry(source.scene.clone())
                    .or_default()
                    .insert(source.line, section);
            }
        }
        Ok(archive)
    }

    fn section(&self, node: &Node) -> Option<&Section> {
        let source = node.source.as_ref()?;
        let sections = self.sections.get(&source.scene)?;
        sections
            .range(..=source.line)
            .next_back()
            .or_else(|| sections.first_key_value())
            .map(|(_, s)| s)
    }

    /// Source line ranges for the current section and its two neighboring sections.
    pub(super) fn scene_ranges(
        &self,
        node: &Node,
    ) -> Option<(std::ops::Range<u32>, std::ops::Range<u32>)> {
        let source = node.source.as_ref()?;
        let sections = self.sections.get(&source.scene)?;
        let (&start, _) = sections
            .range(..=source.line)
            .next_back()
            .or_else(|| sections.first_key_value())?;
        let previous = sections.range(..start).next_back().map(|(&line, _)| line);
        let mut following =
            sections.range((std::ops::Bound::Excluded(start), std::ops::Bound::Unbounded));
        let end = following.next().map_or(u32::MAX, |(&line, _)| line);
        let next_end = following.next().map_or(u32::MAX, |(&line, _)| line);
        Some((
            previous.map_or(0, |_| start)..end,
            previous.unwrap_or(0)..next_end,
        ))
    }

    pub(super) fn scene_title(&self, node: &Node) -> Option<&str> {
        self.section(node).map(|section| section.title.as_str())
    }

    pub(super) fn scene_entry(&self, node: &Node) -> Option<&str> {
        self.section(node)
            .map(|section| section.entry_message.as_str())
    }

    pub(super) fn cancel_double_click(&mut self) {
        self.last_click = None;
    }

    // Preserve 73–80, but do not materialize thousands of blanks for a sparse import.
    fn index_list(&mut self, mut occupied: BTreeSet<usize>, saving: bool) {
        let mut ids = occupied.split_off(&LIST_FIRST);
        self.list_used = ids.len();
        let base_end = PAGES * SLOTS_PER_PAGE;
        if saving && ids.last().is_some_and(|&last| last >= base_end) {
            let next = (base_end + 1..).find(|id| !ids.contains(id)).unwrap();
            ids.insert(next);
        }
        ids.extend(LIST_FIRST..=base_end);
        self.list = ids.into_iter().collect();
        self.scroll = self.scroll.min(self.max_scroll());
    }

    pub(super) fn confirming(&self) -> bool {
        self.prompt.is_some()
    }

    fn remember(&mut self, path: PathBuf, card: &Card) {
        if self.recent.len() >= 3 * SLOTS_PER_PAGE {
            self.recent.pop_front();
        }
        self.recent.push_back((path, card.clone()));
    }

    fn is_list(&self) -> bool {
        self.page == LIST_PAGE || self.branches.is_some()
    }

    fn rows(&self) -> usize {
        if self.branches.is_some() {
            6
        } else {
            SLOTS_PER_PAGE
        }
    }

    fn max_scroll(&self) -> usize {
        self.list.len().saturating_sub(self.rows())
    }

    fn visible_slots(&self) -> [usize; SLOTS_PER_PAGE] {
        if self.is_list() {
            std::array::from_fn(|i| {
                if i < self.rows() {
                    self.list.get(self.scroll + i).copied().unwrap_or(0)
                } else {
                    0
                }
            })
        } else {
            std::array::from_fn(|i| self.page * SLOTS_PER_PAGE + 1 + i)
        }
    }

    // A grab on the scrollbar already moves the list through pointer_moved.
    #[cfg(any(target_os = "android", test))]
    pub(super) fn can_swipe(&self) -> bool {
        self.drag.is_none() && self.thumb().is_some()
    }

    fn thumb(&self) -> Option<Rect> {
        if self.confirming() || !self.is_list() || self.max_scroll() == 0 {
            return None;
        }
        let [x, y, w, h] = LIST_TRACK;
        let height = (h * self.rows() as f32 / self.list.len() as f32).max(28.);
        let top = y + (h - height) * self.scroll as f32 / self.max_scroll() as f32;
        Some([x, top, w, height])
    }

    pub(super) fn tick_pages(&mut self, delta: u64, pointer: Option<(f32, f32)>, animated: bool) {
        self.marker.tick_duration(delta, animated, 260);
        let blend = if animated {
            1. - (-(delta as f32) / 48.).exp()
        } else {
            1.
        };
        let pointer = pointer.filter(|_| !self.confirming() && self.drag.is_none());
        let update = |rect, hover: &mut f32| {
            let over = pointer.is_some_and(|point| contains(rect, point));
            let target = if over { 1. } else { 0. };
            *hover += (target - *hover) * blend;
            over || *hover > 0.005
        };
        for (page, hover) in self.page_hover.iter_mut().enumerate() {
            update(page_button(page), hover);
        }
        self.footer_hover
            .retain_mut(|(rect, hover)| update(*rect, hover));
    }

    fn activate_on_second_click(&mut self, slot: usize, now: Instant, pos: (f32, f32)) -> bool {
        self.selection = Some(slot);
        if self
            .last_click
            .take()
            .is_some_and(|(previous, time, point)| {
                previous == slot
                    && now.duration_since(time) <= Duration::from_millis(500)
                    && (pos.0 - point.0).hypot(pos.1 - point.1) <= 6.
            })
        {
            true
        } else {
            self.last_click = Some((slot, now, pos));
            false
        }
    }
}

// Keep each caption on one line and avoid cutting a combining character in half.
fn caption(value: &str, width: f32, size: f32) -> String {
    let mut text = String::new();
    let mut advance = 0.;
    for cluster in value.trim().graphemes(true) {
        let step = size * if cluster.is_ascii() { 0.60 } else { 1. };
        if cluster.contains(['\n', '\r']) || advance + step > width - size {
            text.push('…');
            return text;
        }
        text.push_str(cluster);
        advance += step;
    }
    text
}

fn card_rect(index: usize) -> Rect {
    [
        100. + (index % COLUMNS) as f32 * 274.,
        144. + (index / COLUMNS) as f32 * 224.,
        258.,
        209.,
    ]
}

fn row_rect(index: usize) -> Rect {
    [100., LIST_TRACK[1] + index as f32 * ROW_STEP, 1053., 50.]
}

fn preview_rect(slot: usize, branch: bool) -> Rect {
    if branch {
        [68., 1., 116., 65.]
    } else if slot >= LIST_FIRST {
        LIST_PREVIEW
    } else {
        [1., 1., card_rect(0)[2] - 2., 107.]
    }
}

fn draw_list_row(
    f: &mut Frame,
    slot: usize,
    entry: &Slot,
    [x, y, w, h]: Rect,
    saving: bool,
    ink: [u8; 4],
    muted: [u8; 4],
) {
    let branch = h > 50.;
    let inset = (h - 50.) / 2.;
    let y = y + inset;
    let text_left = x + if branch { 202. } else { 174. };
    f.styled_text(
        format!("slot_{slot}_number"),
        format!("{slot:02}"),
        [x + 2., y + 12., 64., 27.],
        16.,
        muted,
        TextStyle {
            centered: true,
            weight: Weight::MEDIUM,
            ..Default::default()
        },
    );
    if let Slot::Saved(card) = entry {
        f.styled_text(
            format!("slot_{slot}_name"),
            &card.title,
            [text_left, y + 1., 606., 26.],
            18.,
            ink,
            TextStyle {
                weight: Weight::SEMIBOLD,
                ..Default::default()
            },
        );
        f.game_text(
            format!("slot_{slot}_body"),
            &card.line,
            [text_left, y + 25., 606., 24.],
            15.,
            muted,
        );
        for (key, value, dy, size, color) in [
            ("date", &card.date, 3., 16., ink),
            ("time", &card.saved_at, 25., 14., muted),
        ] {
            f.styled_text(
                format!("slot_{slot}_{key}"),
                value,
                [x + w - 260., y + dy, 243., 23.],
                size,
                color,
                TextStyle {
                    right_aligned: true,
                    ..Default::default()
                },
            );
        }
    } else {
        let label = match (entry, saving) {
            (Slot::Loading, _) => "读取中…",
            (Slot::Unavailable, _) => "存档不可用",
            (_, true) => "＋  存到这里",
            _ => "空位",
        };
        f.text(
            format!("slot_{slot}_name"),
            label,
            [x + 83., y + 12., 300., 27.],
            16.,
            muted,
        );
    }
}

// Crop all stage layers through the same camera so portraits stay in their original positions.
pub(super) fn thumbnail_quad(mut q: Quad, [x, y, w, h]: Rect, focus: f32) -> Option<Quad> {
    q.standard_art = true;
    q.placement = crate::render::layout::Placement::Ui;
    let scale = (w / 1280.).max(h / 720.);
    let top = (720. - h / scale) * 0.25;
    let left = (1280. - w / scale) * focus;
    let [qx, qy, qw, qh] = q.rect;
    let x0 = qx.max(left);
    let y0 = qy.max(top);
    let x1 = (qx + qw).min(left + w / scale);
    let y1 = (qy + qh).min(top + h / scale);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let [u, v, uw, vh] = q.uv;
    q.uv = [
        u + uw * (x0 - qx) / qw,
        v + vh * (y0 - qy) / qh,
        uw * (x1 - x0) / qw,
        vh * (y1 - y0) / qh,
    ];
    q.rect = [
        x + (x0 - left) * scale,
        y + (y0 - top) * scale,
        (x1 - x0) * scale,
        (y1 - y0) * scale,
    ];
    Some(q)
}

pub(super) fn scene_picture(
    node: &Node,
    state: &clannad_remake::direction::State,
    now_ms: u64,
    rect: Rect,
    focus: f32,
) -> Vec<Quad> {
    let transition = state
        .transition
        .as_ref()
        .filter(|t| t.progress(now_ms) < 0.5);
    let mut frame = Frame::default();
    let (resource, portraits) = if let Some(t) = transition {
        (t.from.as_str(), t.from_portraits.as_slice())
    } else if state.resource != "CURRENT" {
        (state.resource.as_str(), state.portraits.as_slice())
    } else {
        (node.background.as_str(), node.portraits.as_slice())
    };
    if resource.is_empty() || resource == "CURRENT" {
        draw_scene(&mut frame, node.scene, 1.);
    } else {
        draw_stage(&mut frame, resource, portraits, 1.);
    }
    let calendar = transition.map_or_else(|| state.calendar.as_ref(), |t| t.from_calendar.as_ref());
    if let Some(art) = calendar.and_then(|c| clannad_remake::assets::art(&c.illustration)) {
        frame.rect([0., 0., 1280., 720.], [1.; 4]);
        frame.image(
            [25., 20., 682. * art.size[0] / art.size[1], 682.],
            art.texture,
            1.,
        );
    }
    frame
        .quads
        .into_iter()
        .filter_map(|q| thumbnail_quad(q, rect, focus))
        .collect()
}

impl Ui {
    fn archive_card(
        &self,
        snapshot: persistence::SavePreview,
        slot: usize,
        modified: Option<std::time::SystemTime>,
    ) -> Option<Card> {
        let node = self.engine.node_by_id(&snapshot.node_id)?;
        if snapshot.version != 1 || snapshot.story_id != self.engine.story.id {
            return None;
        }
        let primary = self.settings.text_mode.primary();
        let section = self.archive.section(node);
        let direction = match snapshot.direction {
            Some(saved) => {
                let saved = self.director.upgrade_snapshot(saved).ok()?;
                self.director.validate_snapshot(&saved, &node.id).ok()?;
                saved
            }
            None => {
                // Node-only saves are restored by seeking. Use the same state for their cards.
                let mut replay = self.director.clone();
                replay.seek(&node.id).ok()?;
                replay.snapshot()
            }
        };
        let state = &direction.state;
        // Store the thumbnail relative to its row so scrolling can reuse the same quads.
        let branch = self.archive.branches.is_some() && slot != 0;
        let preview = preview_rect(slot, branch);
        let (title_width, line_width) = if branch || slot >= LIST_FIRST {
            (440., 585.)
        } else {
            (card_rect(0)[2] - 26., card_rect(0)[2] - 26.)
        };
        let mut picture = scene_picture(node, state, direction.now_ms, preview, 0.5);
        // Only archive cards are always small. Timeline zoom and the history
        // cover also use scene_picture and keep their own resolution policy.
        for q in &mut picture {
            q.thumbnail = q.texture != 0;
        }
        let line = if branch {
            let mut replay = self.director.clone();
            replay.restore(direction.clone(), &node.id).ok()?;
            let options = replay.choice_options();
            if options.is_empty() || snapshot.review {
                return None;
            }
            options
                .iter()
                .map(|option| {
                    let label = if primary == FontTarget::Japanese {
                        self.engine
                            .japanese_choice(option.text_id)
                            .unwrap_or(&option.text)
                    } else {
                        &option.text
                    };
                    format!("{label}{}", option.level_suffix(&state.flags))
                })
                .collect::<Vec<_>>()
                .join("　／　")
        } else {
            let line = text::source_text(node, primary);
            text::resolve_names(line, primary == FontTarget::Japanese, &state.flags).to_string()
        };
        let date = if section.is_some_and(|s| s.date == "prologue") {
            "序章"
        } else if state.date.starts_with("After Story") {
            &state.date
        } else {
            state.date.split('·').next().unwrap_or("").trim()
        };
        Some(Card {
            picture,
            date: date.to_owned(),
            title: section.map_or_else(
                || format!("存档 {slot:02}"),
                |s| caption(&s.title, title_width, 20.),
            ),
            line: caption(&line, line_width, 15.),
            saved_at: modified
                .map(|time| {
                    DateTime::<Local>::from(time)
                        .format("保存于  %Y.%m.%d   %H:%M")
                        .to_string()
                })
                .unwrap_or_default(),
        })
    }

    pub(super) fn close_archive(&mut self) {
        self.archive.pending = None;
        self.archive.prompt = None;
        self.archive.opening = false;
    }

    pub(super) fn open_archive(&mut self) {
        let a = &mut self.archive;
        a.prompt = None;
        a.branches = None;
        a.selection = None;
        a.cancel_double_click();
        a.drag = None;
        a.quick = false;
        a.resume = false;
        a.page = 0;
        a.scroll = 0;
        a.list.clear();
        a.page_hover.fill(0.);
        a.footer_hover.clear();
        a.marker.snap(0.);
        a.occupied.clear();
        a.branch_paths = None;
        a.requested_page = None;
        a.requested_auto = false;
        a.recent.clear();
        a.slots = std::array::from_fn(|_| Slot::Loading);
        a.opening = true;
        a.pending = Some(a.reader.start(Request::Open {
            dir: self.save_dir.clone(),
            load: self.view == View::Load,
        }));
    }

    fn show_archive_page(&mut self, latest: Option<(usize, Slot)>) {
        let saving = self.view == View::Save;
        let a = &mut self.archive;
        a.opening = false;
        let target = if saving {
            (1..).find(|id| !a.occupied.contains(id)).unwrap()
        } else {
            latest.as_ref().map_or(1, |(id, _)| *id)
        };
        a.index_list(a.occupied.clone(), saving);
        a.scroll = a.list.binary_search(&target).map_or(0, |i| {
            i.saturating_sub(SLOTS_PER_PAGE / 2).min(a.max_scroll())
        });
        a.page = a
            .requested_page
            .take()
            .unwrap_or_else(|| ((target - 1) / SLOTS_PER_PAGE).min(LIST_PAGE));
        a.marker.snap(a.page as f32);
        if let Some((id, Slot::Saved(card))) = &latest {
            self.archive.remember(self.slot(*id), card);
        }
        self.refresh_archive(latest.into_iter().collect());
        if self.archive.requested_auto {
            self.archive_mode(true);
        }
    }

    pub(super) fn poll_archive(&mut self) {
        use std::sync::mpsc::TryRecvError;
        self.poll_archive_prompt();
        // Limit legacy replay/validation per frame even with a warm file cache.
        let start = Instant::now();
        while let Some(pending) = &self.archive.pending {
            match pending.events.try_recv() {
                Ok(ReadEvent::Index {
                    occupied,
                    quick,
                    resume,
                    branches,
                }) => {
                    self.archive.occupied = occupied;
                    self.archive.branch_paths = Some(branches);
                    self.archive.quick = quick;
                    self.archive.resume = resume;
                    if self.view == View::Save
                        || self.archive.requested_page.is_some()
                        || self.archive.requested_auto
                    {
                        self.show_archive_page(None);
                    }
                }
                Ok(ReadEvent::Latest(id, data)) => {
                    if let Some(card) = data.card(self, id) {
                        self.show_archive_page(Some((id, Slot::Saved(card))));
                    }
                }
                Ok(ReadEvent::Row(id, data)) => {
                    let mut unavailable_selection = false;
                    if let Some(i) = self.archive.visible_slots().iter().position(|&s| s == id)
                        && matches!(self.archive.slots[i], Slot::Loading)
                    {
                        self.archive.slots[i] =
                            if let Some(card) = data.and_then(|d| d.card(self, id)) {
                                if let Some(path) = self.archive_path(id) {
                                    self.archive.remember(path, &card);
                                }
                                Slot::Saved(card)
                            } else {
                                if self.archive.selection == Some(id) {
                                    unavailable_selection = true;
                                }
                                Slot::Unavailable
                            };
                    }
                    if unavailable_selection {
                        if self.archive.navigation_step != 0 {
                            self.move_archive_list(self.archive.navigation_step < 0);
                            if let Some(slot) = self.archive.selection {
                                self.accessibility_focus(&format!("archive/slot/{slot}"));
                            }
                        } else {
                            self.archive.selection = None;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.archive.pending = None;
                    if self.archive.opening && self.archive.branch_paths.is_none() {
                        self.archive.opening = false;
                        self.archive.slots = std::array::from_fn(|_| Slot::Unavailable);
                        self.notify("存档目录读取失败，请重新打开");
                    } else if self.archive.opening {
                        self.show_archive_page(None);
                    } else {
                        for slot in &mut self.archive.slots {
                            if matches!(slot, Slot::Loading) {
                                *slot = Slot::Unavailable;
                            }
                        }
                    }
                }
            }
            if start.elapsed() >= Duration::from_millis(2) {
                break;
            }
        }
    }

    fn refresh_archive(&mut self, mut cached: Vec<(usize, Slot)>) {
        let mut rows = Vec::new();
        self.archive.slots = self.archive.visible_slots().map(|id| {
            if id == 0 || (self.archive.branches.is_none() && !self.archive.occupied.contains(&id))
            {
                return Slot::Empty;
            }
            if let Some(pos) = cached.iter().position(|(old, _)| *old == id) {
                let entry = cached.swap_remove(pos).1;
                if !matches!(entry, Slot::Loading) {
                    return entry;
                }
            }
            if let Some(path) = self.archive_path(id) {
                if let Some((_, card)) = self.archive.recent.iter().find(|(p, _)| *p == path) {
                    return Slot::Saved(card.clone());
                }
                rows.push((id, path));
                Slot::Loading
            } else {
                Slot::Unavailable
            }
        });
        self.archive.pending =
            (!rows.is_empty()).then(|| self.archive.reader.start(Request::Page(rows)));
        self.buttons.clear();
        self.archive.selection = None;
        self.archive.cancel_double_click();
    }

    fn scroll_archive_to(&mut self, offset: usize) {
        if self.archive.confirming() || !self.archive.is_list() {
            return;
        }
        let offset = offset.min(self.archive.max_scroll());
        if offset != self.archive.scroll {
            let visible = self.archive.visible_slots();
            let cached = visible
                .into_iter()
                .zip(std::mem::take(&mut self.archive.slots))
                .collect();
            self.archive.scroll = offset;
            self.refresh_archive(cached);
        }
    }

    pub(super) fn scroll_archive(&mut self, rows: isize) {
        self.scroll_archive_to(self.archive.scroll.saturating_add_signed(rows));
    }

    pub(super) fn start_archive_drag(&mut self) -> bool {
        self.archive.drag = None;
        if !matches!(self.view, View::Save | View::Load) || !self.menu.pointer_ready() {
            return false;
        }
        let Some(thumb) = self.archive.thumb() else {
            return false;
        };
        let point = self.menu.local_point(false, self.cursor);
        if !contains(LIST_TRACK, point) {
            return false;
        }
        self.archive.cancel_double_click();
        self.archive.drag = Some(if contains(thumb, point) {
            point.1 - thumb[1]
        } else {
            thumb[3] / 2.
        });
        self.archive_drag(self.cursor);
        true
    }

    pub(super) fn archive_drag(&mut self, pointer: (f32, f32)) {
        if let (Some(grab), Some(thumb)) = (self.archive.drag, self.archive.thumb()) {
            let y = self.menu.local_point(false, pointer).1;
            let ratio = ((y - grab - LIST_TRACK[1]) / (LIST_TRACK[3] - thumb[3])).clamp(0., 1.);
            self.scroll_archive_to((ratio * self.archive.max_scroll() as f32).round() as usize);
        }
    }

    pub(super) fn end_archive_drag(&mut self) -> bool {
        self.archive.drag.take().is_some()
    }

    pub(super) fn set_archive_page(&mut self, page: usize) {
        if self.archive.opening && page < PAGES {
            self.archive.requested_page = Some(page);
            self.archive.requested_auto = false;
            if self.archive.branch_paths.is_some() {
                self.show_archive_page(None);
            }
            return;
        }
        if matches!(self.view, View::Save | View::Load)
            && self.archive.branches.is_none()
            && page < PAGES
            && page != self.archive.page
        {
            if self.settings.no_window_animation {
                self.archive.marker.snap(page as f32);
            } else {
                self.archive
                    .marker
                    .select(self.archive.page as f32, page as f32);
            }
            self.archive.page = page;
            self.archive.drag = None;
            self.refresh_archive(Vec::new());
        }
    }

    pub(super) fn update_archive_slot(&mut self, slot: usize) {
        if self.archive.opening {
            self.open_archive();
            return;
        }
        let visible = self.archive.visible_slots();
        let path = self.slot(slot);
        self.archive.recent.retain(|(p, _)| *p != path);
        let added = self.archive.occupied.insert(slot);
        if visible.contains(&slot) {
            let cached = visible
                .into_iter()
                .zip(std::mem::take(&mut self.archive.slots))
                .filter(|(id, _)| *id != slot)
                .collect();
            if self.archive.page == LIST_PAGE && added {
                self.archive.index_list(self.archive.occupied.clone(), true);
            }
            self.refresh_archive(cached);
            self.archive.selection = Some(slot);
            self.accessibility_focus(&format!("archive/slot/{slot}"));
        }
    }

    pub(super) fn pick_archive(&mut self, slot: usize) {
        if self.view != View::Load {
            return;
        }
        if slot == 0 {
            self.request_archive(0);
        } else if self
            .archive
            .visible_slots()
            .into_iter()
            .zip(&self.archive.slots)
            .any(|(id, entry)| id == slot && matches!(entry, Slot::Saved(_)))
            && self
                .archive
                .activate_on_second_click(slot, Instant::now(), self.cursor)
            && let Some(path) = self.archive_path(slot)
        {
            self.load_progress(path);
        }
        if self.archive.selection == Some(slot) {
            self.accessibility_focus(&format!("archive/slot/{slot}"));
        }
    }
    pub(super) fn accessibility_archive_selection(&mut self, slot: usize) {
        if matches!(self.view, View::Save | View::Load)
            && self.archive.visible_slots().contains(&slot)
            // Scrolling the thumb clears the native selection. A frame refresh
            // must not select a different row under the pointer during a drag.
            && self.archive.drag.is_none()
        {
            self.archive.selection = self
                .archive
                .visible_slots()
                .into_iter()
                .zip(&self.archive.slots)
                .find(|(id, _)| *id == slot)
                .and_then(|(_, entry)| {
                    (matches!(entry, Slot::Saved(_))
                        // Keep the native pending selection while its summary
                        // loads. It remains disabled until the reader finishes.
                        || (matches!(entry, Slot::Loading)
                            && self.archive.selection == Some(slot))
                        || (self.view == View::Save
                            && matches!(entry, Slot::Empty | Slot::Unavailable)))
                    .then_some(slot)
                });
        }
    }
    pub(super) fn accessibility_archive_request(&mut self, slot: usize) {
        self.archive.selection = Some(slot);
        self.request_archive(slot);
    }
    pub(super) fn accessibility_archive_key(&mut self, key: &Key) -> Option<Signal> {
        if matches!(key, Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight)) {
            self.accessibility_move(if matches!(key, Key::Named(NamedKey::ArrowLeft)) {
                -1
            } else {
                1
            });
            return Some(Signal::None);
        }
        if !self.archive.is_list() && matches!(key, Key::Named(NamedKey::Home | NamedKey::End)) {
            let slots: Vec<_> = self
                .accessibility
                .targets()
                .iter()
                .filter(|target| target.id.starts_with("archive/slot/"))
                .map(|target| target.id.clone())
                .collect();
            if let Some(id) = if matches!(key, Key::Named(NamedKey::Home)) {
                slots.first()
            } else {
                slots.last()
            } {
                self.accessibility_select(id.clone(), true);
            }
            return Some(Signal::None);
        }
        // Up/down follows the visible reading order, including the footer.
        // Only crossing the edge of a virtual list needs native row scrolling.
        if matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) {
            if !self.archive.is_list() {
                return None;
            }
            let backwards = matches!(key, Key::Named(NamedKey::ArrowUp));
            let visible = self.archive.visible_slots();
            let focused = self
                .accessibility
                .navigation_focus()
                .and_then(|id| id.strip_prefix("archive/slot/"))
                .and_then(|slot| slot.parse::<usize>().ok());
            let edge = if backwards {
                visible.first()
            } else {
                visible.last()
            };
            let more = if backwards {
                self.archive.scroll > 0
            } else {
                self.archive.scroll < self.archive.max_scroll()
            };
            if focused.as_ref() != edge || !more {
                return None;
            }
            self.move_archive_list(backwards);
            if let Some(slot) = self.archive.selection {
                self.accessibility_focus(&format!("archive/slot/{slot}"));
            }
            return Some(Signal::None);
        }
        let result = self.archive_key(key);
        if self.archive.is_list() && matches!(key, Key::Named(NamedKey::Home | NamedKey::End)) {
            self.move_archive_list(matches!(key, Key::Named(NamedKey::End)));
        }
        if let Some(slot) = self.archive.selection {
            self.accessibility_focus(&format!("archive/slot/{slot}"));
        } else {
            self.frame();
        }
        result
    }
    #[cfg(test)]
    pub(super) fn wait_for_archive_preview(&mut self) {
        let started = Instant::now();
        while self.archive.opening
            || self.archive.pending.is_some()
            || self.archive.prompt_loading()
        {
            self.poll_archive();
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "archive preview did not finish"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn move_archive_list(&mut self, backwards: bool) {
        let rows = self.archive.rows().min(self.archive.list.len());
        if rows == 0 {
            return;
        }
        let step = if backwards { -1 } else { 1 };
        self.archive.navigation_step = step;
        let mut next = match self
            .archive
            .selection
            .and_then(|id| self.archive.list.binary_search(&id).ok())
        {
            Some(index) => index.checked_add_signed(step),
            None => Some(self.archive.scroll + if backwards { rows - 1 } else { 0 }),
        };
        while let Some(index) = next.filter(|&i| i < self.archive.list.len()) {
            if index < self.archive.scroll {
                self.scroll_archive_to(index);
            } else if index >= self.archive.scroll + rows {
                self.scroll_archive_to(index + 1 - rows);
            }
            if self.view == View::Save
                || matches!(
                    self.archive.slots[index - self.archive.scroll],
                    Slot::Saved(_) | Slot::Loading
                )
            {
                self.archive.selection = Some(self.archive.list[index]);
                break;
            }
            next = index.checked_add_signed(step);
        }
    }

    pub(super) fn archive_key(&mut self, key: &Key) -> Option<Signal> {
        if self.archive.confirming() {
            return self.archive_prompt_key(key);
        }
        if self.archive.opening {
            if self.view == View::Load && matches!(key, Key::Named(NamedKey::Tab)) {
                self.archive_mode(!self.archive.requested_auto);
                return Some(Signal::None);
            }
            return None;
        }
        let list = self.archive.is_list();
        let rows = self.archive.rows() as isize;
        match key {
            Key::Named(NamedKey::Tab) if self.view == View::Load => {
                self.archive_mode(self.archive.branches.is_none());
            }
            Key::Named(NamedKey::Home) if list => self.scroll_archive_to(0),
            Key::Named(NamedKey::End) if list => self.scroll_archive_to(self.archive.max_scroll()),
            Key::Named(NamedKey::PageUp) if list && self.archive.scroll > 0 => {
                self.scroll_archive(-rows);
            }
            Key::Named(NamedKey::PageDown) if list => self.scroll_archive(rows),
            Key::Named(NamedKey::PageUp) => {
                self.set_archive_page(self.archive.page.saturating_sub(1));
            }
            Key::Named(NamedKey::PageDown) => {
                self.set_archive_page(self.archive.page + 1);
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(slot) = self.archive.selection {
                    self.request_archive(slot);
                }
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) if list => {
                self.move_archive_list(true)
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight | NamedKey::Tab) if list => {
                self.move_archive_list(false)
            }
            Key::Named(
                k @ (NamedKey::ArrowRight
                | NamedKey::ArrowLeft
                | NamedKey::ArrowDown
                | NamedKey::ArrowUp
                | NamedKey::Tab),
            ) => {
                let visible = self.archive.visible_slots();
                let available = |index: usize| {
                    self.view == View::Save || matches!(self.archive.slots[index], Slot::Saved(_))
                };
                let current = self.archive.selection.filter(|slot| visible.contains(slot));
                let offset: i32 = match k {
                    NamedKey::ArrowLeft => -1,
                    NamedKey::ArrowUp => -(COLUMNS as i32),
                    NamedKey::ArrowDown => COLUMNS as i32,
                    _ => 1,
                };
                let first = current.map_or(0, |slot| {
                    ((slot - visible[0]) as i32 + offset).rem_euclid(SLOTS_PER_PAGE as i32) as usize
                });
                let direction = if offset < 0 { SLOTS_PER_PAGE - 1 } else { 1 };
                self.archive.selection = (0..SLOTS_PER_PAGE)
                    .map(|n| (first + n * direction) % SLOTS_PER_PAGE)
                    .find(|&index| available(index))
                    .map(|index| visible[index]);
            }
            _ => return None,
        }
        self.archive.cancel_double_click();
        Some(Signal::None)
    }

    pub(super) fn draw_archive(&mut self, f: &mut Frame) {
        self.menu_surface(f, [70., 55., 1140., 610.]);
        let saving = self.view == View::Save;
        let branch = self.archive.branches.is_some();
        let list = self.archive.is_list();
        let p = self.menu.palette;
        let accent = self.menu_accent(0.95);
        let muted = if p.dark {
            [197, 213, 225, 255]
        } else {
            [69, 89, 105, 255]
        };
        let pointer = self.menu.local_point(false, self.cursor);

        self.archive_heading(f, muted);
        if !branch {
            let baseline = PAGE_RAIL[1] + PAGE_RAIL[3] - 1.;
            let page_ink = if p.dark {
                [179, 214, 232, 255]
            } else {
                [63, 101, 124, 255]
            };
            for page in 0..PAGES {
                let rect = page_button(page);
                let [x, y, w, h] = rect;
                let selected = page == self.archive.page;
                let hover = self.archive.page_hover[page];
                let ink = if selected { p.ink } else { muted };
                let ink = std::array::from_fn(|i| {
                    (ink[i] as f32 + (page_ink[i] as f32 - ink[i] as f32) * hover).round() as u8
                });
                f.styled_text(
                    format!("archive_page_{page}"),
                    (page + 1).to_string(),
                    [x, y + (h - 29.) / 2. - 2. * hover, w, 29.],
                    17.,
                    ink,
                    TextStyle {
                        centered: true,
                        weight: if selected {
                            Weight::BOLD
                        } else {
                            Weight::MEDIUM
                        },
                        ..Default::default()
                    },
                );
                self.buttons.push(Button::named(
                    format!("archive/page/{page}"),
                    format!(
                        "第{}页，{}",
                        page + 1,
                        if selected { "已选中" } else { "未选中" }
                    ),
                    rect,
                    Action::ArchivePage(page),
                ));
            }
            let width = PAGE_RAIL[2] / PAGES as f32;
            let center = PAGE_RAIL[0] + (self.archive.marker.value + 0.5) * width;
            let bookmark = settings_design::color([page_ink[0], page_ink[1], page_ink[2]], 1.);
            f.rect(
                [center - width * 0.37, baseline - 5., width * 0.74, 6.],
                bookmark,
            );
            f.quads.last_mut().unwrap().shape = 14.;
        }
        for (index, (slot, entry)) in self
            .archive
            .visible_slots()
            .into_iter()
            .zip(&self.archive.slots)
            .enumerate()
        {
            if slot == 0 {
                continue;
            }
            let text_start = f.text.len();
            let rect = if branch {
                [100., 144. + index as f32 * 73., 1053., 67.]
            } else if list {
                row_rect(index)
            } else {
                card_rect(index)
            };
            let [x, y, w, h] = rect;
            let filled = matches!(entry, Slot::Saved(_));
            let enabled =
                !self.archive.opening && !matches!(entry, Slot::Loading) && (saving || filled);
            let selected = self.archive.selection == Some(slot);
            let hover = enabled && contains(rect, pointer);
            let paper = if p.dark {
                [0.010, 0.027, 0.042, 0.96]
            } else {
                [0.966, 0.973, 0.953, 0.96]
            };
            f.rect(
                rect,
                [
                    paper[0],
                    paper[1],
                    paper[2],
                    if filled { 0.96 } else { 0.27 },
                ],
            );
            if let Slot::Saved(card) = entry {
                f.quads.extend(card.picture.iter().cloned().map(|mut q| {
                    q.rect[0] += x;
                    q.rect[1] += y;
                    q
                }));
            }
            if list {
                draw_list_row(f, slot, entry, rect, saving, p.ink, muted);
            } else if let Slot::Saved(card) = entry {
                f.vertical_gradient(
                    [x + 1., y + 45., w - 2., 63.],
                    [0., 0., 0., 0.],
                    [0.003, 0.009, 0.017, 0.70],
                );
                f.text(
                    format!("slot_{slot}_date"),
                    &card.date,
                    [x + 13., y + 68., w - 22., 38.],
                    24.,
                    [255; 4],
                );
                f.rect([x + 12., y + 1., 29., 29.], [0.84, 0.88, 0.84, 1.]);
                f.quads.last_mut().unwrap().shape = 9.;
                f.styled_text(
                    format!("slot_{slot}_name"),
                    &card.title,
                    [x + 13., y + 114., w - 26., 31.],
                    20.,
                    p.ink,
                    TextStyle {
                        weight: Weight::SEMIBOLD,
                        ..Default::default()
                    },
                );
                f.game_text(
                    format!("slot_{slot}_body"),
                    &card.line,
                    [x + 13., y + 147., w - 26., 25.],
                    15.,
                    p.ink,
                );
                f.rect([x + 13., y + 177., w - 26., 1.], self.menu_accent(0.45));
                f.text(
                    format!("slot_{slot}_time"),
                    &card.saved_at,
                    [x + 13., y + 183., w - 26., 23.],
                    13.,
                    muted,
                );
            } else {
                let label = match (entry, saving) {
                    (Slot::Loading, _) => "读取中…",
                    (Slot::Unavailable, _) => "存档不可用",
                    (_, true) => "存到这里",
                    _ => "空位",
                };
                for (key, value, dy, size) in [
                    (
                        "mark",
                        if saving && !matches!(entry, Slot::Loading) {
                            "＋"
                        } else {
                            "—"
                        },
                        75.,
                        21.,
                    ),
                    ("name", label, 107., 16.),
                ] {
                    f.styled_text(
                        format!("slot_{slot}_{key}"),
                        value,
                        [x, y + dy, w, 35.],
                        size,
                        muted,
                        TextStyle {
                            centered: true,
                            ..Default::default()
                        },
                    );
                }
            }
            if !list {
                f.text(
                    format!("slot_{slot}_number"),
                    format!("{slot:02}"),
                    [x + 16., y + 1., 32., 27.],
                    16.,
                    if filled { [46, 66, 80, 255] } else { muted },
                );
            }
            f.rect(
                rect,
                if hover || selected {
                    accent
                } else {
                    self.menu_accent(0.46)
                },
            );
            let border = f.quads.last_mut().unwrap();
            if filled || hover || selected {
                border.rounding = [1., if hover || selected { 2.4 } else { 1. }];
            } else {
                border.shape = 8.;
            }
            if selected {
                let top = if list { 1. } else { 109. };
                f.rect([x + 1., y + top, 3., h - top - 1.], accent);
            }
            if enabled || cfg!(feature = "accessibility") {
                let mut labels: Vec<_> = f.text[text_start..]
                    .iter()
                    .filter(|text| {
                        !text.id.ends_with("_number")
                            && text.value.chars().any(char::is_alphanumeric)
                    })
                    .collect();
                labels.sort_by(|a, b| {
                    a.rect[1]
                        .total_cmp(&b.rect[1])
                        .then(a.rect[0].total_cmp(&b.rect[0]))
                });
                let caption = labels
                    .iter()
                    .map(|text| text.value.as_str())
                    .collect::<Vec<_>>()
                    .join("，");
                let name = format!("存档{slot:02}，{caption}");
                let id = format!("archive/slot/{slot}");
                self.buttons.push(if enabled {
                    Button::named(
                        id,
                        name,
                        rect,
                        if saving {
                            Action::Save(slot)
                        } else {
                            Action::PickArchive(slot)
                        },
                    )
                } else {
                    Button::disabled(id, name, rect)
                });
            }
        }
        if let Some([x, y, w, h]) = self.archive.thumb() {
            let center = x + w / 2.;
            let active = self.archive.drag.is_some() || contains(LIST_TRACK, pointer);
            let width = if active { 8. } else { 5. };
            f.rect(
                [center - 2., LIST_TRACK[1], 4., LIST_TRACK[3]],
                self.menu_accent(0.18),
            );
            f.rect(
                [center - width / 2., y, width, h],
                self.menu_accent(if active { 1. } else { 0.78 }),
            );
        }
        self.archive_footer(f);
        self.draw_archive_prompt(f);
    }
}

#[cfg(test)]
pub(super) fn settle(ui: &mut Ui) {
    let start = Instant::now();
    while ui.archive.pending.is_some() || ui.archive.prompt_loading() {
        ui.poll_archive();
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_is_nonblocking_and_old_work_cannot_replace_a_new_page_or_prompt() {
        let (mut ui, dir) = super::super::tests::temporary_ui("archive-reader-order");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.save(1);
        ui.save(0);
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.save(10);

        // A slow, otherwise valid JSON file should never be read on the click path.
        let mut bytes = std::fs::read(ui.slot(1)).unwrap();
        bytes.resize(8 * 1024 * 1024, b' ');
        std::fs::write(ui.slot(1), bytes).unwrap();
        let started = Instant::now();
        ui.perform(Action::Open(View::Load));
        let frame = ui.frame();
        eprintln!(
            "archive open + first UI frame with large save: {:?}",
            started.elapsed()
        );
        assert!(ui.archive.opening);
        assert!(frame.text.iter().any(|t| t.id == "panel_heading"));
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::PickArchive(_)))
        );
        ui.set_archive_page(1);
        settle(&mut ui);
        assert_eq!(ui.archive.page, 1);
        assert!(matches!(ui.archive.slots[1], Slot::Saved(_)));
        ui.set_archive_page(0);
        ui.set_archive_page(1);
        assert!(ui.archive.pending.is_none(), "second page was cached");
        assert!(matches!(ui.archive.slots[0], Slot::Empty));
        ui.perform(Action::PickArchive(0));
        assert!(ui.archive.prompt_loading());
        ui.perform(Action::ArchiveDecide(true));
        assert_eq!(ui.view, View::Load);
        ui.perform(Action::Back);
        assert!(!ui.archive.confirming());
        ui.perform(Action::PickArchive(10));
        ui.perform(Action::ArchiveRead);
        assert!(ui.archive.confirming() && !ui.archive.prompt_loading());
        ui.perform(Action::ArchiveDecide(true));
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        assert!(ui.archive.pending.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_two_nearby_clicks_on_the_same_slot_activate_it() {
        let mut album = Archive::default();
        let start = Instant::now();
        let mut click = |slot, ms, x| {
            album.activate_on_second_click(slot, start + Duration::from_millis(ms), (x, 100.))
        };
        assert!(!click(1, 0, 10.));
        assert!(!click(8, 40, 10.));
        assert!(!click(8, 700, 10.));
        assert!(!click(8, 730, 80.));
        assert!(click(8, 770, 83.));
        assert!(!click(8, 800, 83.));
    }

    #[test]
    fn reopening_archive_locates_the_latest_manual_save_or_first_free_slot() {
        use std::fs::{self, File};
        use std::time::SystemTime;
        let (mut ui, path) = super::super::tests::temporary_ui("archive-entry-pages");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        assert_eq!(ui.archive.page, 0);

        let snapshot = ui.engine.snapshot();
        for (slot, seconds) in [(0, 500), (9, 100), (74, 200)] {
            persistence::write_snapshot(&ui.slot(slot), &snapshot).unwrap();
            File::open(ui.slot(slot))
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        }
        for slot in 1..=8 {
            fs::write(ui.slot(slot), "invalid").unwrap();
        }
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        assert_eq!(ui.archive.page, 1); // Slot 10 is the first free position.
        ui.set_archive_page(7);
        assert_eq!(ui.archive.page, 7);
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        assert_eq!(ui.archive.page, 9);
        assert_eq!(ui.archive.marker.value, 9.);
        assert!(matches!(ui.archive.slots[1], Slot::Saved(_)));
        // Overwriting an earlier slot should move the next entry back to its page.
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        ui.perform(Action::Save(9));
        assert!(ui.archive.confirming());
        ui.perform(Action::ArchiveDecide(true));
        assert_eq!(ui.archive.page, 1);
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        assert_eq!(ui.archive.page, 1);
        fs::remove_file(ui.slot(3)).unwrap();
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        assert_eq!(ui.archive.page, 0);
        for slot in 1..=80 {
            if !ui.slot(slot).exists() {
                fs::write(ui.slot(slot), "occupied").unwrap();
            }
        }
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        assert_eq!(ui.archive.page, LIST_PAGE);
        assert_eq!(ui.archive.visible_slots().last(), Some(&81));
        assert!(matches!(ui.archive.slots.last(), Some(Slot::Empty)));
        ui.perform(Action::Save(81));
        assert!(ui.slot(81).is_file());
        assert_eq!(ui.archive.selection, Some(81));
        ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        assert_eq!(ui.archive.selection, Some(82));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.slot(82).is_file());
        assert_eq!(ui.archive.list.last(), Some(&83));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn last_tab_scrolls_without_new_tabs_or_stale_clicks_and_loads_sparse_ids() {
        use clannad_remake::gamepad::{Direction, Event};
        use std::fs;
        use winit::event::MouseButton;
        let (mut ui, path) = super::super::tests::temporary_ui("archive-long-list");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.save(73);
        for id in 74..=120 {
            fs::copy(ui.slot(73), ui.slot(id)).unwrap();
        }
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.save(10000);
        // A newer unreadable slot must not hide the most recent readable one.
        for (slot, seconds) in [(10000, 5), (10001, 10)] {
            if slot == 10001 {
                fs::write(ui.slot(slot), "corrupt").unwrap();
            }
            fs::File::open(ui.slot(slot))
                .unwrap()
                .set_modified(std::time::SystemTime::now() + Duration::from_secs(seconds))
                .unwrap();
        }
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        assert_eq!(ui.archive.page, LIST_PAGE);
        assert_eq!(ui.archive.list.len(), 50);
        assert_eq!(ui.archive.scroll, 42);
        let f = ui.frame();
        assert_eq!(
            f.text
                .iter()
                .filter(|t| t.id.starts_with("archive_page_"))
                .count(),
            PAGES
        );
        assert_eq!(
            f.text
                .iter()
                .filter(|t| t.id.ends_with("_number") && t.id.starts_with("slot_"))
                .count(),
            SLOTS_PER_PAGE
        );
        assert!(
            f.text
                .iter()
                .any(|t| t.id == "slot_10000_name" && t.value == "夜晚的小镇")
        );
        assert!(
            f.text
                .iter()
                .any(|t| t.id == "archive_count" && t.value == "本页存档   50 个")
        );
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::PickArchive(10001)))
        );
        ui.perform(Action::PickArchive(10000));
        ui.wheel(1.);
        assert_eq!(ui.archive.scroll, 41);
        assert_eq!(ui.archive.selection, None);
        assert!(ui.buttons.is_empty());
        ui.perform(Action::PickArchive(10000));
        assert_eq!(ui.view, View::Load);
        ui.key_pressed(&Key::Named(NamedKey::Home));
        settle(&mut ui);
        assert_eq!(ui.archive.visible_slots(), [73, 74, 75, 76, 77, 78, 79, 80]);
        ui.perform(Action::PickArchive(80));
        ui.gamepad(Event::Navigate(Direction::Down));
        assert_eq!(ui.archive.selection, Some(81));
        assert_eq!(ui.archive.scroll, 1);
        assert!(ui.archive.can_swipe());
        ui.gamepad(Event::Scroll(0., -1.));
        assert_eq!(ui.archive.scroll, 2);
        ui.key_pressed(&Key::Named(NamedKey::PageDown));
        assert_eq!(ui.archive.scroll, 10);
        ui.key_pressed(&Key::Named(NamedKey::PageUp));
        assert_eq!(ui.archive.scroll, 2);
        ui.key_pressed(&Key::Named(NamedKey::Home));
        ui.key_pressed(&Key::Named(NamedKey::PageUp));
        assert_eq!(ui.archive.page, LIST_PAGE - 1);
        ui.key_pressed(&Key::Named(NamedKey::PageDown));
        assert_eq!(ui.archive.page, LIST_PAGE);
        ui.frame();
        ui.pointer_moved((1170., 172.));
        ui.mouse_pressed(MouseButton::Left);
        assert!(!ui.archive.can_swipe());
        ui.pointer_moved((1170., 594.));
        assert_eq!(ui.archive.scroll, ui.archive.max_scroll());
        ui.frame();
        ui.pointer_moved((400., 550.));
        ui.mouse_released(MouseButton::Left, &[]);
        assert_eq!(ui.archive.selection, None);
        ui.key_pressed(&Key::Named(NamedKey::End));
        settle(&mut ui);
        if cfg!(feature = "accessibility") {
            assert_eq!(ui.archive.selection, Some(10000));
            ui.key_pressed(&Key::Named(NamedKey::ArrowUp));
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        } else {
            ui.key_pressed(&Key::Named(NamedKey::ArrowUp));
        }
        assert_eq!(ui.archive.selection, Some(10000));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.archive.confirming());
        ui.perform(Action::ArchiveDecide(true));
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.scroll_archive_to(0);
        ui.wheel(-1.);
        settle(&mut ui);
        ui.frame();
        let [x, y, _, _] = row_rect(7);
        ui.pointer_moved((x + 300., y + 22.));
        for click in 0..2 {
            ui.mouse_pressed(MouseButton::Left);
            if click == 1 {
                // Model adjacent input events independently of frame work and
                // CI scheduling. Timeout/distance rules have their own test.
                let (_, first_click, _) = ui
                    .archive
                    .last_click
                    .as_mut()
                    .expect("first click was not recorded");
                *first_click = Instant::now();
            }
            ui.mouse_released(MouseButton::Left, &[]);
        }
        assert!(!ui.archive.confirming());
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.engine.node().id, "hill.question");
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn old_and_new_slots_share_the_album_and_keep_their_story_positions() {
        let (mut ui, path) = super::super::tests::temporary_ui("archive-eight");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        persistence::write_snapshot(&ui.slot(6), &ui.engine.snapshot()).unwrap();
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        ui.frame();
        assert_eq!(
            ui.buttons
                .iter()
                .filter(|b| matches!(b.action, Action::Save(1..)))
                .count(),
            SLOTS_PER_PAGE
        );
        ui.perform(Action::Save(8));
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        let f = ui.frame();
        assert!(!f.text.iter().any(|t| t.id == "archive_count"));
        assert_eq!(
            f.text.iter().find(|t| t.id == "slot_8_name").unwrap().value,
            "夜晚的小镇"
        );
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::PickArchive(7)))
        );
        ui.perform(Action::PickArchive(6));
        assert_eq!(ui.view, View::Load);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        ui.perform(Action::PickArchive(6));
        assert!(!ui.archive.confirming());
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.engine.node().id, "hill.question");
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.perform(Action::PickArchive(8));
        ui.perform(Action::PickArchive(8));
        assert!(!ui.archive.confirming());
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[cfg(test)]
mod separation_tests {
    use super::super::tests::temporary_ui;
    use super::*;
    use clannad_remake::direction::Gate;
    use std::fs;

    fn choose_at_school(ui: &mut Ui) {
        ui.perform(Action::Jump("chapter1.02520".into()));
        ui.review_mode = false;
        ui.perform(Action::Advance);
        assert_eq!(ui.director.gate, Gate::Choice);
    }

    #[test]
    fn damaged_slot_recovers_previous_generation_without_losing_live_progress() {
        let (mut ui, root) = temporary_ui("recover-slot");
        ui.perform(Action::Jump("hill.question".into()));
        ui.save(1);
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.save(1);
        let slot = ui.slot(1);
        fs::write(&slot, b"{").unwrap();
        let Some(card) = reader::Preview::read(&slot).and_then(|p| p.card(&ui, 1)) else {
            panic!("expected a recoverable save");
        };
        assert!(card.saved_at.starts_with("备份于"));
        assert!(card.picture.iter().any(|q| q.thumbnail));
        assert!(card.picture.iter().all(|q| q.thumbnail == (q.texture != 0)));
        ui.load(1);
        assert_eq!(ui.engine.node().id, "hill.question");
        ui.perform(Action::Jump("chapter1.01100".into()));
        let before = ui.director.snapshot();
        fs::write(slot.with_extension("json.bak"), b"{").unwrap();
        assert!(
            reader::Preview::read(&slot)
                .and_then(|p| p.card(&ui, 1))
                .is_none()
        );
        ui.load(1);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        assert_eq!(ui.director.snapshot(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn quick_resume_and_manual_are_independent_after_restart() {
        let (mut ui, root) = temporary_ui("separate-progress");
        ui.settings.no_window_animation = true;
        fs::create_dir_all(&ui.save_dir).unwrap();
        let retired = ui.save_dir.join("slot-0.json");
        persistence::write_snapshot(&retired, &ui.engine.snapshot()).unwrap();
        let original = fs::read(&retired).unwrap();
        assert!(!ui.slot(0).exists() && !ui.resume_path().exists());
        ui.perform(Action::Jump("hill.question".into()));
        ui.review_mode = false;
        ui.perform(Action::Save(0));
        ui.save(91);
        let quick = fs::read(ui.save_dir.join("quick.json")).unwrap();
        let manual = fs::read(ui.slot(91)).unwrap();
        assert!(!ui.resume_path().exists());
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.review_mode = false;
        ui.perform(Action::Open(View::Title));
        let normal = fs::read(ui.save_dir.join("resume.json")).unwrap();
        assert_ne!(normal, quick);
        ui.perform(Action::Jump("chapter1.02520".into()));
        ui.perform(Action::Advance);
        ui.perform(Action::Choice(0));
        ui.autosave();
        assert!(ui.branch_paths().unwrap().is_empty());
        assert_eq!(fs::read(ui.resume_path()).unwrap(), normal);
        drop(ui);
        let mut ui = Ui::new(root.clone()).unwrap();
        ui.perform(Action::Continue);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        ui.perform(Action::Load(0));
        assert_eq!(ui.engine.node().id, "hill.question");
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.frame();
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Continue))
        );
        ui.perform(Action::Continue);
        settle(&mut ui);
        assert!(ui.archive.confirming());
        let frame = ui.frame();
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "confirm_archive_label" && t.value == "继续上次")
        );
        ui.perform(Action::ArchiveDecide(true));
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        assert_eq!(fs::read(ui.slot(0)).unwrap(), quick);
        assert_eq!(fs::read(ui.slot(91)).unwrap(), manual);
        assert_eq!(fs::read(retired).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn branch_list_reopens_actual_choice_and_keeps_manual_scroll() {
        let (mut ui, root) = temporary_ui("branch-list");
        ui.settings.no_window_animation = true;
        choose_at_school(&mut ui);
        let before = ui.director.snapshot();
        ui.perform(Action::Choice(99));
        assert!(ui.branch_paths().unwrap().is_empty());
        ui.perform(Action::Choice(0));
        let first = ui.engine.node().id.clone();
        let path = ui.branch_paths().unwrap().pop().unwrap();
        assert_eq!(
            persistence::read_snapshot(&path).unwrap().direction,
            Some(before.clone())
        );
        for index in 73..=90 {
            ui.save(index);
        }
        assert!(ui.branch_paths().unwrap().len() == 1);
        drop(ui);
        let mut ui = Ui::new(root.clone()).unwrap();
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.scroll_archive_to(3);
        let rows = ui.archive.visible_slots();
        if cfg!(feature = "accessibility") {
            ui.accessibility_test_focus_action(|action| {
                matches!(action, Action::ArchiveMode(true))
            });
            ui.key_pressed(&Key::Named(NamedKey::Enter));
        } else {
            ui.key_pressed(&Key::Named(NamedKey::Tab));
        }
        settle(&mut ui);
        let frame = ui.frame();
        assert!(ui.archive.branches.is_some());
        assert!(!frame.text.iter().any(|t| t.id.starts_with("archive_page_")));
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "slot_1_body" && t.value.contains('／'))
        );
        assert_eq!(
            ui.buttons
                .iter()
                .filter(|b| matches!(b.action, Action::PickArchive(_)))
                .count(),
            1
        );
        ui.perform(Action::ArchiveMode(false));
        settle(&mut ui);
        assert_eq!(rows, ui.archive.visible_slots());
        ui.perform(Action::ArchiveMode(true));
        settle(&mut ui);
        ui.perform(Action::PickArchive(1));
        ui.perform(Action::ArchiveRead);
        assert!(ui.archive.confirming());
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::Load);
        assert!(!ui.archive.confirming());
        ui.perform(Action::ArchiveRead);
        settle(&mut ui);
        ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::Play);
        // Loading reinstalls the current profile's persistent flags.
        let mut expected = before;
        expected.state.flags.extend(ui.story_progress.start_flags());
        assert_eq!(ui.director.snapshot(), expected);
        ui.perform(Action::Choice(1));
        assert_ne!(ui.engine.node().id, first);
        assert_eq!(ui.branch_paths().unwrap(), vec![path]);
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.perform(Action::ArchiveMode(true));
        settle(&mut ui);
        ui.perform(Action::PickArchive(1));
        assert_eq!(ui.view, View::Load);
        ui.perform(Action::PickArchive(1));
        assert!(!ui.archive.confirming());
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.director.snapshot(), expected);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rotate_only_after_success_and_ignore_unrelated_files() {
        let (mut ui, root) = temporary_ui("branch-rotation");
        ui.settings.no_window_animation = true;
        choose_at_school(&mut ui);
        for i in 0..10 {
            ui.save_branch(i, i as u64).unwrap();
        }
        let first = ui.branch_paths().unwrap();
        let dir = ui.save_dir.join("auto");
        fs::write(dir.join("keep.json"), "untouched").unwrap();
        let blocked = dir.join("auto-00000000000000000011-11-000000000000000b.tmp");
        fs::create_dir(&blocked).unwrap();
        assert!(ui.save_branch(11, 11).is_err());
        assert_eq!(first, ui.branch_paths().unwrap());
        fs::remove_dir(&blocked).unwrap();
        ui.save_branch(11, 11).unwrap();
        ui.save_branch(11, 11).unwrap();
        let last = ui.branch_paths().unwrap();
        assert_eq!(last.len(), 10);
        assert_eq!(&last[1..], &first[..9]);
        assert!(!first[9].exists());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 11);
        ui.perform(Action::Open(View::Load));
        settle(&mut ui);
        ui.perform(Action::ArchiveMode(true));
        settle(&mut ui);
        ui.key_pressed(&Key::Named(NamedKey::End));
        assert_eq!(ui.archive.scroll, 4);
        assert_eq!(ui.archive.visible_slots()[5], 10);
        if cfg!(feature = "accessibility") {
            assert_eq!(
                ui.archive.selection,
                Some(10),
                "End places focus on the last branch save"
            );
        } else {
            ui.key_pressed(&Key::Named(NamedKey::ArrowUp));
        }
        assert_eq!(ui.archive.selection, Some(10));
        ui.frame();
        ui.perform(Action::Back);
        ui.perform(Action::Open(View::Save));
        settle(&mut ui);
        ui.perform(Action::ArchiveMode(true));
        settle(&mut ui);
        assert!(ui.archive.branches.is_none());
        ui.key_pressed(&Key::Named(NamedKey::F5));
        assert!(ui.slot(0).is_file());
        ui.perform(Action::Save(1));
        settle(&mut ui);
        let bytes = fs::read(ui.slot(1)).unwrap();
        ui.perform(Action::Save(1));
        assert!(ui.archive.confirming());
        ui.perform(Action::ArchiveDecide(false));
        assert_eq!(bytes, fs::read(ui.slot(1)).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}
