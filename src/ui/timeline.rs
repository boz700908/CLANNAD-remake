mod canvas;
mod compact;
mod entry;
mod explore;
mod screen;
use explore::{Explore, Filter};
pub(super) mod navigator;
mod trace;
use trace::{Origin, Trace};
mod catalog;
use catalog::MAP;
mod accessibility;
mod routes;
mod visits;
use super::*;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};
use visits::Journal;
use winit::keyboard::{Key, NamedKey};
pub(super) const DIRECTORY_TITLE: &str = "剧情目录";

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    AccessibleTree,
    AccessibleDetails(usize),
    AccessibleNode(String),
    Search,
    SearchIcon,
    EraseQuery,
    ClearSearch,
    Unfinished,
    Favorites,
    Shield,
    Favorite,
    Result(usize),
    Read,
    Pick(usize),
    Fold(usize),
    Answer(usize, usize),
    Library,
    Passage(usize),
    DetailPage(i32),
    Target(usize),
    Focus(usize),
    Fit,
    Zoom(f32),
    Reset,
    Locate,
    Route(Option<usize>),
    Directory,
    Blank,
    Exit,
}

struct SlotImport {
    saves: std::sync::mpsc::Receiver<clannad_remake::story::Snapshot>,
    resume: Option<u64>,
    initial_camera: [f32; 3],
}

pub(super) struct Timeline {
    accessible_tree: clannad_remake::accessibility::navigation::Tree,
    accessible_scroll: usize,
    accessible_revision: Option<(bool, usize)>,
    explore: Explore,
    entry: entry::Loader,
    import: Option<SlotImport>,
    pub(super) journal: Journal,
    directory: bool,
    directory_offset: f32,
    browsing: Option<usize>,
    after: bool,
    library: bool,
    library_scroll: f32,
    library_height: f32,
    detail_page: usize,
    pinned: Option<(usize, usize)>,
    trace: Trace,
    cards: Vec<(usize, Rect)>,
    compact: compact::Layout,
    screen_bounds: Rect,
    anchor: Option<(usize, bool)>,
    opened: Instant,
    bookmarks: HashMap<usize, usize>,
    current: usize,
    active_edges: HashSet<(usize, usize)>,
    folded: HashSet<usize>,
    visible: Vec<bool>,
    selected: Option<usize>,
    details: bool,
    zoom: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    mini_drag: Option<(f32, f32)>,
    mini_focus: bool,
    drag: Option<((f32, f32), (f32, f32))>,
    dragged: bool,
    last_click: Option<(usize, Instant, (f32, f32))>,
    node_word_pressed: bool,
    last_node_word_click: Option<Instant>,
}
impl Timeline {
    pub(super) fn close_entries(&mut self) {
        self.entry = entry::Loader::default();
    }

    fn request_entry(&mut self, i: usize, source: &Director, enter: bool) -> std::io::Result<()> {
        let visit = self.bookmarks.get(&i).map(|&j| &self.journal.visits[j]);
        self.entry.request(i, source, visit, enter)
    }

    fn prepare_entry(&mut self, i: usize, source: &Director) {
        // A speculative failure is retried when the player actually enters.
        let _ = self.request_entry(i, source, false);
    }

    pub(super) fn waiting_since(&self) -> Option<Duration> {
        let (_, start) = self.entry.confirmed()?;
        start.elapsed().checked_sub(Duration::from_millis(180))
    }

    pub(super) fn hint_selected(&self, engine: &Engine, frame: &mut Frame) {
        let Some(i) = self.selected else { return };
        if self.hidden(i) || (!self.details && self.entry.confirmed().is_none()) {
            return;
        }
        if let Some(&j) = self.bookmarks.get(&i) {
            let state = &self.journal.visits[j].stage.state;
            stage::hint_artwork(frame, &state.resource, &state.portraits);
        } else if let Some(node) = engine.node_by_id(&MAP.nodes[i].entry_message) {
            stage::hint_artwork(frame, &node.background, &node.portraits);
        }
    }

    pub(super) fn controller_pan(&mut self, x: f32, y: f32) {
        if self.library {
            self.library_scroll = (self.library_scroll - y * 75.).clamp(0., self.library_height);
        } else {
            self.x -= x * 65.;
            self.y += y * 65.;
            self.clamp_pan();
        }
    }
    // MAP resolves @db labels once. The window is created before the player
    // chooses an original directory, so only warm this after text binding.
    pub(super) fn warm_catalog() {
        let _ = std::thread::Builder::new()
            .name("timeline-map".into())
            .spawn(|| {
                std::sync::LazyLock::force(&MAP);
            });
    }

    pub fn new(dir: &Path) -> Self {
        Self {
            accessible_tree: Default::default(),
            accessible_scroll: 0,
            accessible_revision: None,
            journal: Journal::load(dir),
            explore: Explore::load(dir),
            import: None,
            entry: entry::Loader::default(),
            directory: true,
            directory_offset: 0.,
            browsing: None,
            after: false,
            library: false,
            library_scroll: 0.,
            library_height: 0.,
            detail_page: 0,
            pinned: None,
            trace: Trace::default(),
            cards: Vec::new(),
            compact: compact::Layout::default(),
            screen_bounds: [0., 0., 1280., 720.],
            anchor: None,
            opened: Instant::now(),
            bookmarks: HashMap::new(),
            current: 0,
            active_edges: HashSet::new(),
            visible: vec![],
            folded: HashSet::new(),
            selected: None,
            details: false,
            zoom: 1.,
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.,
            mini_drag: None,
            mini_focus: false,
            drag: None,
            dragged: false,
            last_click: None,
            node_word_pressed: false,
            last_node_word_click: None,
        }
    }
    pub(super) fn back(&mut self) -> bool {
        if self.explore.focused || self.explore.listing() {
            self.entry.cancel();
            self.explore.reset_filter();
            return true;
        }
        self.dismiss_details()
    }
    pub(super) fn dismiss_details(&mut self) -> bool {
        self.entry.cancel();
        self.explore.line = None;
        self.last_click = None;
        self.pinned = None;
        self.detail_page = 0;
        let was_open = std::mem::take(&mut self.details);
        if was_open && self.zoom < self.min_zoom() {
            self.scale_to(self.min_zoom(), (640., 360.));
        }
        was_open
    }
    fn rebuild(&mut self, engine: &Engine, archive: &archive::Archive, mut cursor: Option<u64>) {
        self.accessible_revision = None;
        self.width = MAP.width;
        self.height = MAP.height;
        let locate = |v: &visits::Visit| {
            MAP.match_visit(v).or_else(|| {
                engine
                    .node_by_id(&v.message)
                    .and_then(|n| archive.scene_entry(n))
                    .and_then(|m| MAP.scenes.get(m))
                    .copied()
            })
        };
        self.bookmarks.clear();
        for (i, v) in self.journal.visits.iter().enumerate() {
            if let Some(key) = locate(v) {
                if self.bookmarks.get(&key).is_none_or(|&old: &usize| {
                    self.journal.visits[old].stage.now_ms <= v.stage.now_ms
                }) {
                    self.bookmarks.insert(key, i);
                }
            }
        }
        self.current = MAP.start;
        self.active_edges.clear();
        let mut next = None;
        while let Some(&j) = cursor.and_then(|id| self.journal.by_id.get(&id)) {
            let v = &self.journal.visits[j];
            if let Some(i) = locate(v) {
                if next.is_none() {
                    self.current = i;
                    self.bookmarks.insert(i, j);
                }
                if let Some(child) = next {
                    self.active_edges.insert((i, child));
                }
                next = Some(i);
            }
            cursor = v.parent;
        }
        self.visible = MAP.visible(&self.folded);
        self.rebuild_progress(engine);
    }
    pub(super) fn bottom(&self) -> f32 {
        self.footer() - if self.details { 108. } else { 0. }
    }
    pub(super) fn accessibility_detail_text(&self, rect: Rect) -> bool {
        let y = self.local((rect[0], rect[1])).1;
        self.details && y >= self.bottom() && y < self.footer()
    }
    fn left(&self) -> f32 {
        if self.directory { 206. } else { 0. }
    }
    fn directory_row(&self) -> f32 {
        30.
    }
    fn directory_height(&self) -> f32 {
        let both = self.zoom < 0.085
            && self.screen_x(MAP.boundary) > self.left()
            && self.screen_x(MAP.boundary) < self.right();
        let rows = if both {
            MAP.directory[0].len().max(MAP.directory[1].len())
        } else {
            MAP.directory[self.after as usize].len()
        };
        rows as f32 * self.directory_row()
    }
    fn book(&mut self, after: bool) {
        if self.after != after {
            self.after = after;
            self.directory_offset = 0.;
        }
    }
    fn world_y(&self, i: usize, z: f32) -> f32 {
        let p = &MAP.points[i];
        if z < 0.64 { MAP.stops[p.stop].y } else { p.y }
    }
    fn row_at(&self, p: (f32, f32)) -> Option<usize> {
        if self.explore.listing() || !(175. ..self.bottom() - 30.).contains(&p.1) {
            return None;
        }
        let row = (p.1 - 175. + self.directory_offset) / self.directory_row();
        if row < 0. {
            return None;
        }
        MAP.directory[self.after as usize]
            .get(row as usize)
            .copied()
    }
    fn scroll_directory(&mut self, by: f32) {
        let max = (self.directory_height() - (self.bottom() - 205.)).max(0.);
        self.directory_offset = (self.directory_offset + by).clamp(0., max);
    }
    fn browse_route(&mut self, route: Option<usize>) {
        self.browsing = route;
        self.pinned = None;
        if self.library {
            self.library_scroll = 0.;
            return;
        }
        self.details = false;
        self.last_click = None;
        if let Some(id) = route {
            let x = if self.zoom < 0.085 {
                0.
            } else {
                ((self.right() + self.left()) * 0.5 - self.x) / self.zoom
            };
            let target = MAP.routes[id]
                .nodes
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    (MAP.points[a].x - x)
                        .abs()
                        .total_cmp(&(MAP.points[b].x - x).abs())
                        .then(a.cmp(&b))
                })
                .unwrap();
            if !self.visible[target] {
                self.folded.clear();
                self.visible = MAP.visible(&self.folded);
            }
            self.focus(target);
        }
    }
    fn min_zoom(&self) -> f32 {
        ((self.right() - self.left() - 35.) / self.width)
            .min((self.bottom() - 94.) / self.height)
            .min(1.)
    }
    fn fit(&mut self) {
        self.zoom = self.min_zoom();
        self.x = (self.right() + self.left() - (self.width - 222.) * self.zoom) * 0.5;
        self.y = (64. + self.bottom()) * 0.5;
    }
    fn clamp_pan(&mut self) {
        let mx = (self.width - 150.) * self.zoom;
        self.x = self.x.clamp(self.left() + 80. - mx, self.right() - 80.);
        let half = self.height * self.zoom * 0.5;
        self.y = self.y.clamp(95. - half, self.bottom() - 24. + half);
    }
    fn center(&self) -> (f32, f32) {
        (
            (self.left() + self.right()) / 2.,
            (104. + self.bottom()) / 2.,
        )
    }
    fn screen_x(&self, x: f32) -> f32 {
        self.x + MAP.project(x, self.zoom, false) * self.zoom
    }
    fn world_at(&self, x: f32) -> f32 {
        MAP.project((x - self.x) / self.zoom, self.zoom, true)
    }
    fn anchor_scene(&mut self, p: (f32, f32), wx: f32, route: Option<usize>) {
        let mut best = None;
        for (i, n) in MAP
            .points
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible[*i])
        {
            let sx = self.screen_x(n.x);
            let preferred =
                Some(MAP.route_ids[i]) == route && (self.left()..=self.right()).contains(&sx);
            let key = (
                !preferred,
                (n.x - wx).abs(),
                self.world_y(i, self.zoom).abs(),
            );
            if best.is_none_or(|(_, k)| key < k) {
                best = Some((i, key));
            }
        }
        if let Some((i, _)) = best {
            let (w, h) = canvas::dimensions(i, self.zoom, false);
            let sx = self.screen_x(MAP.points[i].x);
            let py = (h / 2.).min((self.bottom() - 104.) / 2.);
            if !(self.left()..=self.right()).contains(&sx) {
                self.x += sx.clamp(self.left() + w / 2., self.right() - w / 2.) - sx;
            }
            self.y =
                p.1.clamp(104. + py, self.bottom() - py) - self.world_y(i, self.zoom) * self.zoom;
        }
    }
    fn recover_empty(&mut self, p: (f32, f32)) {
        let occupied = MAP.points.iter().enumerate().any(|(i, n)| {
            let x = self.x + n.x * self.zoom;
            let hw = if self.zoom >= 0.64 {
                111. * self.zoom
            } else {
                0.
            };
            if x + hw < self.left() + 4. || x - hw > self.right() - 4. || !self.visible[i] {
                return false;
            }
            let y = self.y + self.world_y(i, self.zoom) * self.zoom;
            let hh = if self.zoom >= 0.64 {
                canvas::dimensions(i, self.zoom, false).1 / 2.
            } else {
                0.
            };
            y + hh >= 108. && y - hh <= self.bottom() - 4.
        });
        if !occupied {
            self.anchor_scene(p, self.world_at(p.0), None);
        }
    }
    fn scale_to(&mut self, scale: f32, p: (f32, f32)) {
        let next = scale.clamp(self.min_zoom(), 2.);
        let old = self.zoom;
        let held = self
            .cards
            .iter()
            .rev()
            .find(|(_, r)| contains(*r, p))
            .copied();
        let world_x = self.world_at(p.0);
        let world_x = if old < 0.085 {
            world_x.clamp(0., MAP.width - 222.)
        } else {
            world_x
        };
        let route = if old < 0.085 {
            self.atlas_route_at(p)
        } else {
            None
        };
        let ratio = next / self.zoom;
        self.x = p.0 - MAP.project(world_x, next, false) * next;
        self.y = p.1 - (p.1 - self.y) * ratio;
        self.zoom = next;
        self.anchor = None;
        if next >= 0.085 {
            if let Some((i, r)) = held.filter(|_| old >= 0.085) {
                let dot = r[2] <= 14.;
                self.anchor = Some((i, dot));
                let (w, h) = canvas::dimensions(i, next, dot);
                self.x = p.0 - MAP.points[i].x * next - ((p.0 - r[0]) / r[2] - 0.5) * w;
                self.y = p.1 - self.world_y(i, next) * next - ((p.1 - r[1]) / r[3] - 0.5) * h;
            } else if old < 0.085 {
                self.anchor_scene(p, world_x, route);
            } else if next > old {
                self.recover_empty(p);
            }
        } else {
            self.y = self.center().1;
        }
        self.clamp_pan();
    }
    fn focus(&mut self, i: usize) {
        self.anchor = None;
        self.book(MAP.routes[MAP.route_ids[i]].after);
        let p = &MAP.points[i];
        self.zoom = self.zoom.max(0.90);
        let anchor_x = self.left() + if i == MAP.start { 148. } else { 285. };
        self.x = anchor_x - p.x * self.zoom;
        let (mut top, mut bottom) = (p.y, p.y);
        for q in &MAP.points {
            if q.group == p.group && (q.x - p.x).abs() <= catalog::COLUMN * 2.5 {
                top = top.min(q.y);
                bottom = bottom.max(q.y);
            }
        }
        let middle = (64. + self.bottom()) * 0.5;
        let center = if MAP.routes[MAP.route_ids[i]].rank == 0 {
            0.
        } else {
            (top + bottom) * 0.5
        };
        let anchor_y = (middle + (p.y - center) * self.zoom).clamp(166., self.bottom() - 102.);
        self.y = anchor_y - p.y * self.zoom;
        self.clamp_pan();
        self.selected = Some(i);
        self.accessible_reveal_scene(i);
    }
    pub(super) fn wheel(&mut self, y: f32, p: (f32, f32)) {
        let p = self.local(p);
        if self.library && p.0 >= self.left() {
            self.library_scroll = (self.library_scroll - y * 75.).clamp(0., self.library_height);
        } else if self.directory && p.0 < self.left() && p.1 >= 64. && p.1 < self.bottom() {
            if self.explore.listing() {
                self.scroll_results(-y * 65.);
            } else {
                self.scroll_directory(-y * 55.);
            }
        } else if p.0 >= self.left() && p.1 >= 104. && p.1 < self.bottom() {
            self.scale_to(self.zoom * 1.22f32.powf(y.clamp(-4., 4.)), p);
        }
    }
    pub(super) fn press(&mut self, p: (f32, f32)) {
        let p = self.local(p);
        if !contains(self.search_rect(), p) {
            self.explore.blur();
        }
        self.node_word_pressed = contains(canvas::node_word_rect(self.footer()), p);
        if !self.node_word_pressed {
            self.last_node_word_click = None;
        }
        self.anchor = None;
        self.dragged = false;
        self.drag = None;
        if self.mini_press(p) {
            return;
        }
        // A vertical gesture started in the sidebar must never drag the graph
        // or select the row under the finger when the gesture ends.
        if self.directory && p.0 < self.left() && p.1 >= 104. && p.1 < self.bottom() {
            let offset = if self.explore.listing() {
                self.explore.scroll
            } else {
                self.directory_offset
            };
            self.drag = Some((p, (0., offset)));
            return;
        }
        let top = if self.library {
            self.library_scroll
        } else if self.zoom < 0.085 {
            self.directory_offset
        } else {
            self.y
        };
        self.drag =
            (p.0 >= self.left() && p.1 > 104. && p.1 < self.bottom()).then_some((p, (self.x, top)));
    }
    pub(super) fn pointer_moved(&mut self, p: (f32, f32)) {
        let p = self.local(p);
        if self.node_word_pressed && !contains(canvas::node_word_rect(self.footer()), p) {
            self.node_word_pressed = false;
            self.last_node_word_click = None;
        }
        if p == (-1., -1.) {
            self.mini_drag = None;
            self.drag = None;
            return;
        }
        if self.mini_drag.is_some() {
            self.mini_move(p);
            return;
        }
        if let Some((origin, (_, offset))) = self.drag
            && origin.0 < self.left()
        {
            let dy = p.1 - origin.1;
            if self.dragged || dy.abs() > 5. {
                self.dragged = true;
                self.last_click = None;
                if self.explore.listing() {
                    self.explore.scroll = offset - dy;
                    self.scroll_results(0.);
                } else {
                    self.directory_offset = offset - dy;
                    self.scroll_directory(0.);
                }
            }
            return;
        }
        if self.drag.is_none() && self.mini_visible() && contains(self.mini_panel(), p) {
            return;
        }
        if !self.library && p.0 >= self.left() && p.1 >= 104. && p.1 < self.bottom() {
            self.book(self.world_at(p.0) >= MAP.boundary);
        }
        if let Some((origin, offset)) = self.drag {
            let dx = p.0 - origin.0;
            let dy = p.1 - origin.1;
            if self.dragged || dx.hypot(dy) > 5. {
                self.dragged = true;
                self.last_click = None;
                if self.library {
                    self.library_scroll = (offset.1 - dy).clamp(0., self.library_height);
                    return;
                }
                self.x = offset.0 + dx;
                if self.zoom < 0.085 {
                    self.directory_offset = offset.1 - dy;
                    self.scroll_directory(0.);
                } else {
                    self.y = offset.1 + dy;
                }
                self.clamp_pan();
            }
        }
    }
    pub(super) fn pending_double_click(&self, point: (f32, f32)) -> Option<Control> {
        let point = self.local(point);
        let (i, last, origin) = self.last_click?;
        (last.elapsed() <= Duration::from_millis(500)
            && (point.0 - origin.0).hypot(point.1 - origin.1) <= 5.)
            .then_some(Control::Pick(i))
    }
    pub(super) fn double_clicked_node_word(&mut self, left: bool, point: (f32, f32)) -> bool {
        let point = self.local(point);
        let previous = self.last_node_word_click.take();
        if !std::mem::take(&mut self.node_word_pressed)
            || !left
            || !contains(canvas::node_word_rect(self.footer()), point)
        {
            return false;
        }
        let now = Instant::now();
        if previous.is_some_and(|time| now.duration_since(time) <= Duration::from_millis(500)) {
            return true;
        }
        self.last_node_word_click = Some(now);
        false
    }
    pub(super) fn release(&mut self) -> bool {
        self.mini_drag = None;
        self.drag = None;
        std::mem::take(&mut self.dragged)
    }
}

// Reconstruct an unvisited scene using the same canonical routes as chapter review.
fn canonical_entry(
    source: &Director,
    node: &catalog::Node,
    cancelled: impl Fn() -> bool,
) -> Option<(Director, bool)> {
    use clannad_remake::direction::Gate;
    let mut fallback = None;
    for message in std::iter::once(&node.entry_message).chain(
        node.entry_messages
            .iter()
            .filter(|m| *m != &node.entry_message),
    ) {
        if cancelled() {
            return None;
        }
        let mut d = source.clone();
        if d.seek_cancellable(message, &cancelled).is_err() {
            continue;
        }
        if node.options.is_empty() {
            return Some((d, true));
        }
        if fallback.is_none() {
            fallback = Some(d.clone());
        }
        let mut queue = std::collections::VecDeque::from([d]);
        let mut seen = HashSet::new();
        while let Some(mut d) = queue.pop_front() {
            if cancelled() {
                return None;
            }
            if d.is_message() {
                d.advance();
            }
            while let Gate::Time { until_ms, .. } = d.gate {
                if cancelled() {
                    return None;
                }
                d.tick(until_ms.saturating_sub(d.now_ms));
            }
            if d.gate != Gate::Choice || !seen.insert(d.cursor()) {
                continue;
            }
            if node.matches_options(d.choice_options()) {
                return Some((d, true));
            }
            for option in 0..d.choice_options().len() {
                let mut next = d.clone();
                if next.choose(option).is_ok() && !next.is_message() {
                    queue.push_back(next);
                }
            }
        }
    }
    fallback.map(|d| (d, false))
}

impl Ui {
    #[cfg(any(target_os = "android", test))]
    pub fn timeline_pinch_allowed(&self, p: (f32, f32)) -> bool {
        let s = &self.timeline;
        let p = s.local(p);
        self.view == View::Timeline
            && !s.library
            && p.0 >= s.left()
            && p.0 < s.right()
            && p.1 >= 104.
            && p.1 < s.bottom()
            && !(s.mini_visible() && contains(s.mini_panel(), p))
    }

    #[cfg(any(target_os = "android", test))]
    pub fn timeline_pinch(&mut self, pinch: crate::touch::Pinch) {
        if self.view != View::Timeline {
            return;
        }
        let s = &mut self.timeline;
        s.last_click = None;
        s.last_node_word_click = None;
        s.scale_to(s.zoom * pinch.factor, s.local(pinch.from));
        s.x += pinch.to.0 - pinch.from.0;
        s.y += pinch.to.1 - pinch.from.1;
        s.clamp_pan();
    }

    pub fn timeline_header_hit(&self, point: (f32, f32)) -> bool {
        self.view == View::Timeline
            && self
                .buttons
                .iter()
                .any(|b| matches!(b.action, Action::Timeline(_)) && contains(b.rect, point))
    }
    pub(super) fn open_timeline(&mut self) {
        self.timeline.close_entries();
        let from_story = matches!(self.previous, View::Play | View::End);
        let s = &mut self.timeline;
        s.explore.reset_filter();
        s.explore.shield = self.settings.hide_spoilers;
        s.explore.tick(0, false);
        s.explore.marks = self.settings.mark_choices;
        s.explore.line = None;
        s.library = false;
        s.pinned = None;
        s.detail_page = 0;
        s.trace.set(None);
        s.anchor = None;
        s.cards.clear();
        s.opened = Instant::now();
        s.node_word_pressed = false;
        s.last_node_word_click = None;
        s.mini_focus = false;
        s.mini_drag = None;
        s.details = false;
        s.last_click = None;
        s.folded.clear();
        self.rebuild_timeline_position(from_story);
        let s = &mut self.timeline;
        s.accessible_tree.focus = None;
        s.accessible_revision = None;
        s.browsing = None;
        s.directory_offset = 0.;
        self.focus_timeline_position();
        if let Some(import) = &mut self.timeline.import {
            import.initial_camera = [self.timeline.x, self.timeline.y, self.timeline.zoom];
        }
        self.start_timeline_import();
        self.toast = None;
    }
    fn rebuild_timeline_position(&mut self, from_story: bool) {
        let s = &mut self.timeline;
        let cursor = if from_story {
            s.journal.cursor.filter(|_| !self.review_mode).map(|c| c.0)
        } else {
            s.journal.resume
        };
        s.rebuild(&self.engine, &self.archive, cursor);
        if from_story && (self.review_mode || s.journal.current().is_none()) {
            let node = self.engine.node();
            let options = self.director.choice_options();
            s.current = MAP
                .menus
                .get(&node.id)
                .and_then(|menus| {
                    menus
                        .iter()
                        .find(|&&i| MAP.nodes[i].matches_options(options))
                })
                .or_else(|| MAP.scenes.get(&node.id))
                .or_else(|| {
                    self.archive
                        .scene_entry(node)
                        .and_then(|id| MAP.scenes.get(id))
                })
                .copied()
                .unwrap_or(s.current);
        }
    }

    fn focus_timeline_position(&mut self) {
        let s = &mut self.timeline;
        s.zoom = 0.90;
        s.focus(s.current);
        let p = &MAP.points[s.current];
        let anchor = (s.x + p.x * s.zoom, s.y + p.y * s.zoom);
        s.scale_to(0.54, anchor);
        s.y = anchor.1 - s.world_y(s.current, s.zoom) * s.zoom;
        s.trace.set(Some(Origin::Node(s.current)));
    }

    // Populate the map from the visit journal immediately. Older slots may contain
    // a full rollback history, so read them in order with just one result queued.
    fn start_timeline_import(&mut self) {
        if self.timeline.journal.imported || self.timeline.import.is_some() {
            return;
        }
        let dir = self.save_dir.clone();
        let extra = [self.slot(0), self.resume_path()];
        let story = self.engine.story.id.clone();
        let (send, saves) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("timeline-saves".into())
            .spawn(move || {
                let mut paths: Vec<_> = clannad_legacy::apply::occupied_slots(&dir)
                    .into_iter()
                    .map(|n| dir.join(format!("slot-{n}.json")))
                    .collect();
                paths.sort_by_cached_key(|p| p.metadata().and_then(|m| m.modified()).ok());
                for path in paths.into_iter().chain(extra) {
                    if let Ok((slot, _)) = persistence::read_protected(&path)
                        && !slot.review
                        && slot.story_id == story
                        && send.send(slot).is_err()
                    {
                        break;
                    }
                }
            });
        if let Err(error) = worker {
            eprintln!("无法导入时间线存档：{error}");
            return;
        }
        let s = &mut self.timeline;
        s.import = Some(SlotImport {
            saves,
            resume: None,
            initial_camera: [s.x, s.y, s.zoom],
        });
    }

    pub(super) fn poll_timeline_import(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let s = &mut self.timeline;
        let Some(import) = &mut s.import else {
            return;
        };
        let start = Instant::now();
        loop {
            match import.saves.try_recv() {
                Ok(slot) => {
                    let cursor = s.journal.cursor;
                    s.journal
                        .restore_slot(&slot, &self.engine, &self.archive, &self.director);
                    import.resume = s.journal.cursor.map(|c| c.0).or(import.resume);
                    s.journal.cursor = cursor;
                    if start.elapsed() >= Duration::from_millis(2) {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        let untouched = import.initial_camera == [s.x, s.y, s.zoom]
            && s.drag.is_none()
            && s.mini_drag.is_none()
            && s.browsing.is_none()
            && !s.details
            && !s.library
            && s.selected == Some(s.current)
            && s.entry.confirmed().is_none();
        let follow_resume = s.journal.resume.is_none() && import.resume.is_some() && untouched;
        s.journal.resume = s.journal.resume.or(import.resume);
        s.import = None;
        s.journal.imported = true;
        if self.view == View::Timeline {
            let from_story = matches!(self.previous, View::Play | View::End);
            self.rebuild_timeline_position(from_story);
            if follow_resume && !from_story {
                self.focus_timeline_position();
            }
        }
    }

    fn play_from_timeline(&mut self, i: usize) {
        if self.view != View::Timeline {
            return;
        }
        self.timeline.selected = Some(i);
        self.timeline.last_click = None;
        if let Err(error) = self.timeline.request_entry(i, &self.director, true) {
            self.notify(format!("无法准备剧情入口：{error}"));
        }
    }

    pub(super) fn poll_timeline_entry(&mut self) {
        let Some((i, _)) = self.timeline.entry.confirmed() else {
            return;
        };
        if self.view != View::Timeline || self.timeline.selected != Some(i) {
            self.timeline.entry.cancel();
            return;
        }
        // A legacy save may have supplied a real bookmark during the replay.
        // A changed visit invalidates even a result that is already queued.
        if let Err(error) = self.timeline.request_entry(i, &self.director, true) {
            self.notify(format!("无法准备剧情入口：{error}"));
            return;
        }
        let Some(result) = self.timeline.entry.poll() else {
            return;
        };
        match result {
            Ok(prepared) => {
                self.enter_prepared(i, prepared);
                self.after_action(View::Timeline);
            }
            Err(message) => self.notify(message),
        }
    }

    fn enter_prepared(&mut self, i: usize, prepared: entry::Prepared) {
        let entry::Prepared {
            director,
            visit,
            exact,
        } = prepared;
        let cursor = visit.map(|id| (id, None));
        let id = if let Some(id) = visit {
            self.timeline.journal.visits[self.timeline.journal.by_id[&id]]
                .message
                .clone()
        } else {
            director
                .state
                .message
                .clone()
                .unwrap_or_else(|| MAP.nodes[i].entry_message.clone())
        };
        if !exact {
            self.notify("已定位到选择前的剧情");
        }
        self.finish_timeline_jump(i, director, &id, cursor);
    }

    fn finish_timeline_jump(
        &mut self,
        i: usize,
        mut director: Director,
        id: &str,
        cursor: Option<visits::Cursor>,
    ) {
        let node = &MAP.nodes[i];
        if let Err(error) = self.engine.seek(id) {
            self.notify(format!("无法进入剧情：{error}"));
            return;
        }
        self.audio.stop_preview();
        // The entry provides local route state. Permanent rewards come from the player's profile.
        for key in self.director.persistent_flags() {
            director.state.flags.remove(key);
        }
        director.state.flags.remove("@タイトル＿モード");
        self.director = director;
        self.review_mode = false;
        self.install_story_globals();
        self.navigation.clear();
        self.direction_history.clear();
        self.timeline.journal.cursor = cursor;
        if cursor.is_none() {
            if self.director.choice_options().is_empty() {
                self.timeline.journal.append(
                    id,
                    &self.director.snapshot(),
                    Vec::new(),
                    Some(&node.title),
                );
            } else {
                self.timeline.journal.choice(&self.director);
            }
        }
        self.timeline.journal.resume = self.timeline.journal.cursor.map(|(id, _)| id);
        self.timeline.details = false;
        self.timeline.last_click = None;
        self.stop_skipping();
        self.automatic = false;
        self.choices = Default::default();
        self.departure = Some(self.director.snapshot());
        self.line_changed();
        self.last_tick = Instant::now();
        self.submillis_us = 0;
        self.resume_story_view();
        if let Err(error) = self.write_progress(&self.resume_path()) {
            self.notify(format!("续玩进度保存失败：{error}"));
        }
    }
    pub(super) fn timeline_control(&mut self, c: Control) {
        if self.native_input_action(&Action::Timeline(c.clone())) {
            return;
        }
        let report = matches!(
            c,
            Control::Unfinished | Control::Favorites | Control::Shield | Control::DetailPage(_)
        )
        .then(|| c.clone());
        if matches!(c, Control::Favorites) && self.view == View::History {
            self.perform_inner(Action::Open(View::Timeline));
        }
        if !matches!(
            c,
            Control::Search | Control::SearchIcon | Control::EraseQuery
        ) {
            self.timeline_blur();
        }
        let s = &mut self.timeline;
        if matches!(
            c,
            Control::Pick(_)
                | Control::Answer(..)
                | Control::Focus(_)
                | Control::Route(_)
                | Control::Fit
                | Control::Locate
                | Control::Fold(_)
        ) {
            s.explore.line = None;
            s.explore.highlight = None;
        }
        if matches!(
            c,
            Control::Fold(_)
                | Control::Focus(_)
                | Control::Route(_)
                | Control::Fit
                | Control::Locate
                | Control::Answer(_, _)
        ) {
            s.entry.cancel();
        }
        match c {
            Control::AccessibleTree => {}
            Control::AccessibleNode(id) => {
                s.accessible_tree.focus = Some(id);
                s.accessible_tree.toggle();
                s.accessible_sync();
            }
            Control::AccessibleDetails(i) => {
                if i < MAP.nodes.len() {
                    s.accessible_tree.reveal(&format!("scene/{i}"));
                    s.focus(i);
                    s.details = true;
                    s.detail_page = 0;
                    s.pinned = None;
                    s.last_click = None;
                }
            }
            Control::Search | Control::SearchIcon => {
                let e = &mut s.explore;
                if matches!(c, Control::SearchIcon) && e.focused && e.query.is_empty() {
                    e.blur();
                } else {
                    let select_all = matches!(c, Control::SearchIcon) && !e.query.is_empty();
                    e.focused = true;
                    e.select_all = select_all;
                }
            }
            Control::EraseQuery => {
                s.clear_query(&self.engine, false);
                self.timeline_control(Control::Search);
            }
            Control::Unfinished | Control::Favorites => {
                s.show_results();
                let filter = if matches!(c, Control::Favorites) {
                    Filter::Favorites
                } else {
                    Filter::Unfinished
                };
                let e = &mut s.explore;
                e.filter = if e.filter == filter {
                    Filter::All
                } else {
                    filter
                };
                s.refresh_results(&self.engine);
            }
            Control::ClearSearch => s.explore.reset_filter(),
            Control::Shield => {
                s.explore.shield = !s.explore.shield;
                self.settings.hide_spoilers = s.explore.shield;
                s.pinned = None;
                s.refresh_results(&self.engine);
                self.audio.stop_preview();
                self.save_settings();
            }
            Control::Favorite => self.toggle_favorite(),
            Control::Result(index) => s.select_result(index, &self.director),
            Control::Read => {
                if s.explore.line.is_some() {
                    self.resume_line();
                } else if let Some(i) = s.selected {
                    self.play_from_timeline(i);
                }
            }
            Control::Answer(i, row) => {
                s.selected = Some(i);
                s.details = true;
                s.last_click = None;
                s.detail_page = 0;
                s.pinned = if s.pinned == Some((i, row)) {
                    None
                } else {
                    Some((i, row))
                };
            }
            Control::Library => {
                s.library = !s.library;
                s.library_scroll = 0.;
                s.dismiss_details();
            }
            Control::Passage(i) | Control::Target(i) => {
                s.library = false;
                s.dismiss_details();
                if !s.visible[i] {
                    s.folded.clear();
                    s.visible = MAP.visible(&s.folded);
                }
                s.focus(i);
                s.details = true;
                if !cfg!(feature = "accessibility") {
                    s.prepare_entry(i, &self.director);
                }
            }
            Control::DetailPage(delta) => {
                s.detail_page = s.detail_page.saturating_add_signed(delta as isize);
            }
            Control::Pick(i) => {
                s.pinned = None;
                s.detail_page = 0;
                if s.zoom < 0.64 {
                    s.focus(i);
                }
                let double = s
                    .last_click
                    .take()
                    .is_some_and(|(last, t, _)| last == i && t.elapsed().as_millis() <= 500);
                s.selected = Some(i);
                if double {
                    self.play_from_timeline(i);
                } else {
                    s.details = true;
                    s.last_click = Some((i, Instant::now(), s.local(self.cursor)));
                    s.prepare_entry(i, &self.director);
                }
            }
            Control::Fold(i) => {
                if !s.folded.remove(&i) {
                    s.folded.insert(i);
                }
                s.visible = MAP.visible(&s.folded);
                s.details = false;
                s.last_click = None;
                s.scale_to(s.zoom, (640., 360.));
            }
            Control::Focus(i) => {
                s.browsing = Some(MAP.route_ids[i]);
                s.details = false;
                s.focus(i);
                s.last_click = None;
            }
            Control::Fit => {
                s.library = false;
                s.pinned = None;
                s.browsing = None;
                s.details = false;
                s.folded.clear();
                s.visible = MAP.visible(&s.folded);
                s.fit();
                s.last_click = None;
            }
            Control::Zoom(k) => s.scale_to(s.zoom * k, s.center()),
            Control::Reset => s.scale_to(1., s.center()),
            Control::Directory => {
                let fit = s.zoom <= s.min_zoom() + f32::EPSILON;
                let old = s.left();
                s.directory = !s.directory;
                if fit {
                    s.fit();
                } else {
                    s.x += (s.left() - old) * 0.5;
                    s.clamp_pan();
                }
                s.last_click = None;
            }
            Control::Route(route) => s.browse_route(route),
            Control::Locate => {
                s.library = false;
                s.pinned = None;
                s.browsing = None;
                s.folded.clear();
                s.visible = MAP.visible(&s.folded);
                s.details = false;
                s.focus(s.current);
            }
            Control::Blank => {
                s.dismiss_details();
            }
            Control::Exit => {
                s.explore.reset_filter();
                s.library = false;
                s.dismiss_details();
                self.perform_inner(Action::Back);
            }
        }
        if let Some(control) = report {
            self.accessibility_timeline_state(&control);
        }
    }
    pub(super) fn native_timeline_query(&self) -> String {
        self.timeline.explore.query.clone()
    }
    pub(super) fn apply_native_timeline_query(&mut self, value: &str) {
        self.timeline.explore.select_all = true;
        self.timeline_insert(value);
        self.timeline_blur();
    }
    pub(super) fn timeline_key(&mut self, key: &Key) -> Option<Signal> {
        if (key == &Key::Character("/".into()) && !self.timeline_search_active())
            || (self.settings_ctrl()
                && matches!(key, Key::Character(t) if t.eq_ignore_ascii_case("f")))
        {
            self.timeline_control(Control::Search);
            self.timeline.explore.select_all = !self.timeline.explore.query.is_empty();
            return Some(Signal::None);
        }
        if self.search_key(key) {
            return Some(Signal::None);
        }
        let s = &mut self.timeline;
        if s.mini_key(key) {
            return Some(Signal::None);
        }
        let current = s.selected.unwrap_or(s.current);
        if s.library && !matches!(key, Key::Named(NamedKey::Escape)) {
            let delta = match key {
                Key::Named(NamedKey::ArrowDown) => 50.,
                Key::Named(NamedKey::ArrowUp) => -50.,
                Key::Named(NamedKey::PageDown) => 400.,
                Key::Named(NamedKey::PageUp) => -400.,
                _ => return Some(Signal::None),
            };
            s.library_scroll = (s.library_scroll + delta).clamp(0., s.library_height);
            return Some(Signal::None);
        }
        match key {
            Key::Named(NamedKey::Escape) if s.library && !s.details => {
                s.library = false;
            }
            Key::Named(NamedKey::Escape) => return Some(self.perform(Action::Back)),
            Key::Named(NamedKey::Enter) => {
                return Some(self.perform(Action::Timeline(Control::Read)));
            }
            Key::Named(NamedKey::Space) => {
                if let Some(i) = s.selected {
                    s.details = true;
                    s.prepare_entry(i, &self.director);
                }
            }
            Key::Named(
                NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::ArrowUp
                | NamedKey::ArrowDown,
            ) => {
                let target = match key {
                    Key::Named(NamedKey::ArrowLeft) => MAP.incoming[current]
                        .iter()
                        .map(|&e| MAP.edges[e].from)
                        .find(|&i| s.visible[i]),
                    Key::Named(NamedKey::ArrowRight) => MAP.outgoing[current]
                        .iter()
                        .map(|&e| MAP.edges[e].to)
                        .find(|&i| s.visible[i]),
                    _ => {
                        let parent = MAP.incoming[current].first().map(|&e| MAP.edges[e].from);
                        parent.and_then(|p| {
                            let options: Vec<_> = MAP.outgoing[p]
                                .iter()
                                .map(|&e| MAP.edges[e].to)
                                .filter(|&i| s.visible[i])
                                .collect();
                            let k = options.iter().position(|&i| i == current)?;
                            if matches!(key, Key::Named(NamedKey::ArrowUp)) {
                                k.checked_sub(1).and_then(|j| options.get(j)).copied()
                            } else {
                                options.get(k + 1).copied()
                            }
                        })
                    }
                };
                if let Some(i) = target {
                    s.explore.line = None;
                    s.explore.highlight = None;
                    if s.browsing.is_some() {
                        s.browsing = Some(MAP.route_ids[i]);
                    }
                    s.last_click = None;
                    s.focus(i);
                    s.prepare_entry(i, &self.director);
                }
            }
            _ => return None,
        }
        Some(Signal::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clannad_remake::direction::Gate;

    fn finish_jump(ui: &mut Ui) {
        let start = Instant::now();
        while ui.timeline.entry.confirmed().is_some() {
            ui.update();
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ui.view, View::Play);
    }

    #[test]
    fn cancelling_or_reselecting_never_enters_a_stale_timeline_node() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-cancel");
        ui.perform(Action::Open(View::Timeline));
        let first = MAP.menus["chapter1.02390"][0];
        let last = MAP.scenes["after-story.19000030"];
        let before = ui.director.snapshot();
        ui.timeline_control(Control::Target(first));
        ui.timeline_key(&Key::Named(NamedKey::Enter));
        assert!(ui.timeline.entry.confirmed().is_some());
        ui.perform(Action::Back);
        ui.poll_timeline_entry();
        assert_eq!(ui.view, View::Timeline);
        assert!(ui.timeline.entry.confirmed().is_none());
        ui.play_from_timeline(first);
        ui.timeline_control(Control::Exit);
        ui.poll_timeline_entry();
        assert_eq!(ui.view, View::Title);
        ui.perform(Action::Open(View::Timeline));
        ui.play_from_timeline(first);
        ui.timeline_control(Control::Pick(last));
        ui.poll_timeline_entry();
        assert_eq!(ui.view, View::Timeline);
        assert!(ui.timeline.entry.confirmed().is_none());
        assert_eq!(ui.director.snapshot(), before);
        assert!(!ui.resume_path().exists());
        ui.timeline_key(&Key::Named(NamedKey::Enter));
        finish_jump(&mut ui);
        assert_eq!(ui.engine.node().id, "after-story.19000030");
        let saved = persistence::read_snapshot(&ui.resume_path()).unwrap();
        assert_eq!(saved.node_id, ui.engine.node().id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn large_cards_use_previews_and_only_the_inspected_scene_is_preloaded() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-previews");
        ui.settings.hide_spoilers = false;
        ui.perform(Action::Open(View::Timeline));
        let (node, artwork) = MAP
            .nodes
            .iter()
            .enumerate()
            .find_map(|(i, scene)| {
                let entry = ui.engine.node_by_id(&scene.entry_message)?;
                let mut hint = Frame::default();
                stage::hint_artwork(&mut hint, &entry.background, &entry.portraits);
                (!hint.upcoming.is_empty()).then_some((i, hint.upcoming))
            })
            .unwrap();
        ui.timeline_control(Control::Target(node));
        let frame = ui.frame();
        assert!(frame.refine_thumbnails);
        assert_eq!(frame.upcoming, artwork);
        assert!(frame.quads.iter().any(|q| q.thumbnail));
        assert!(
            frame
                .quads
                .iter()
                .filter(|q| q.standard_art && q.texture != 0)
                .all(|q| q.thumbnail)
        );
        ui.timeline_control(Control::Blank);
        ui.timeline.dragged = true;
        let frame = ui.frame();
        assert!(frame.upcoming.is_empty());
        assert!(!frame.refine_thumbnails);
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "preloading must not create a save");
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn timeline_discovers_high_slots_without_opening_the_archive() {
        let (mut ui, path) = super::super::tests::temporary_ui("archive-timeline");
        ui.perform(Action::Jump("chapter1.01100".into()));
        ui.review_mode = false;
        ui.save(120);
        drop(ui);
        let mut ui = Ui::new(path.clone()).unwrap();
        assert!(ui.timeline.journal.visits.is_empty());
        ui.perform(Action::Open(View::Timeline));
        let start = Instant::now();
        assert!(!ui.timeline.journal.imported);
        let cursor = ui.timeline.journal.cursor;
        ui.timeline.scale_to(0.35, (640., 360.));
        ui.timeline.x -= 140.;
        let camera = [ui.timeline.x, ui.timeline.y, ui.timeline.zoom];
        while !ui.timeline.journal.imported {
            ui.poll_timeline_import();
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ui.timeline.journal.cursor, cursor);
        assert_eq!([ui.timeline.x, ui.timeline.y, ui.timeline.zoom], camera);
        assert!(
            ui.timeline
                .journal
                .visits
                .iter()
                .any(|v| v.message == "chapter1.01100")
        );
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn timeline_fills_wide_and_tablet_surfaces_independently_of_system_insets() {
        use crate::render::layout::{Layout, Placement};
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-screen-edges");
        ui.perform(Action::Open(View::Timeline));
        for (surface, safe) in [
            ([2160., 1080.], [0., 0., 2160., 1080.]),
            ([2160., 1080.], [96., 20., 2016., 997.]),
            ([2400., 1080.], [136., 0., 2138., 1017.]),
            ([1600., 1200.], [48., 24., 1520., 1122.]),
            ([2560., 1600.], [0., 0., 2560., 1552.]),
        ] {
            let layout = Layout::new(surface, safe, true).without_safe_area();
            let bounds = layout.ui_bounds();
            ui.set_display_bounds(bounds, layout.surface_bounds(), layout.canvas_bounds());
            for mode in [0, 1, 2, 3] {
                ui.timeline.library = mode == 2;
                ui.timeline.details = mode == 3;
                ui.timeline.selected = Some(ui.timeline.current);
                ui.timeline.zoom = if mode == 1 {
                    ui.timeline.min_zoom()
                } else {
                    0.5
                };
                let frame = ui.frame();
                assert!(frame.ignore_safe_area);
                for expected in [
                    [bounds[0], bounds[1], bounds[2], 64.],
                    [bounds[0], bounds[1] + bounds[3] - 40., bounds[2], 40.],
                ] {
                    let quad = frame
                        .quads
                        .iter()
                        .find(|q| q.rect == expected)
                        .expect("full-width page bar");
                    assert_eq!(quad.placement, Placement::Ui);
                    let a = layout.ui.point([quad.rect[0], quad.rect[1]]);
                    let b = layout
                        .ui
                        .point([quad.rect[0] + quad.rect[2], quad.rect[1] + quad.rect[3]]);
                    assert!(a[0].abs() < 0.01 && (b[0] - surface[0]).abs() < 0.01);
                }
                let clip = frame.underlay_clip.unwrap();
                let right = layout.ui.point([clip[0] + clip[2], clip[1]]);
                assert!((right[0] - surface[0]).abs() < 0.01);
                let back = ui
                    .buttons
                    .iter()
                    .find(|b| matches!(b.action, Action::Timeline(Control::Exit)))
                    .unwrap();
                let back_center = (
                    back.rect[0] + back.rect[2] / 2.,
                    back.rect[1] + back.rect[3] / 2.,
                );
                assert!(ui.timeline_header_hit(back_center));
                if mode == 3 {
                    assert!(frame.quads.iter().any(|q| q.rect
                        == [bounds[0], bounds[1] + ui.timeline.bottom(), bounds[2], 108.]));
                }
            }
        }
        assert!(!dir.exists());
    }

    #[test]
    fn timeline_edge_touches_and_tablet_footer_share_the_expanded_drawing_coordinates() {
        use crate::render::layout::Layout;
        use winit::event::MouseButton;
        let (mut ui, _) = super::super::tests::temporary_ui("timeline-edge-touch");
        ui.perform(Action::Open(View::Timeline));
        let wide = Layout::new([2160., 1080.], [96., 0., 2016., 1032.], true).without_safe_area();
        ui.set_display_bounds(
            wide.ui_bounds(),
            wide.surface_bounds(),
            wide.canvas_bounds(),
        );
        ui.frame();
        let [x, y] = wide.ui.inverse([2148., 360.]);
        assert!(x > 1280., "exercise the area beyond the old 16:9 page");
        assert!(ui.timeline_pinch_allowed((x, y)));
        let before = (ui.timeline.x, ui.timeline.y);
        ui.timeline.press((x, y));
        ui.timeline.pointer_moved((x - 20., y + 20.));
        assert!(ui.timeline.release());
        assert!((ui.timeline.x - before.0 + 20.).abs() < 0.02);
        assert!((ui.timeline.y - before.1 - 20.).abs() < 0.02);
        let bounds = wide.ui_bounds();
        let left_point = (bounds[0] + 20., bounds[1] + 125.);
        assert!(left_point.0 < 0.);
        assert!(ui.buttons.iter().any(|b| contains(b.rect, left_point)
            && if cfg!(feature = "accessibility") {
                matches!(b.action, Action::Timeline(Control::AccessibleTree))
            } else {
                matches!(b.action, Action::Timeline(Control::Route(None)))
            }));

        let tablet =
            Layout::new([1600., 1200.], [48., 24., 1520., 1122.], true).without_safe_area();
        ui.set_display_bounds(
            tablet.ui_bounds(),
            tablet.surface_bounds(),
            tablet.canvas_bounds(),
        );
        let frame = ui.frame();
        let word = frame
            .text
            .iter()
            .find(|t| t.id == "tl-node-word")
            .unwrap()
            .rect;
        assert!(word[1] > 720.);
        let screen_bottom = tablet.ui.point([word[0], word[1]]);
        assert!(screen_bottom[1] > 1100.);
        ui.pointer_moved((word[0] + word[2] / 2., word[1] + word[3] / 2.));
        for click in 0..2 {
            ui.mouse_pressed(MouseButton::Left);
            if click == 1 {
                // These are adjacent simulated input events. Rendering and
                // diagnostics may take longer than the double-click window.
                *ui.timeline
                    .last_node_word_click
                    .as_mut()
                    .expect("first node-word click") = Instant::now();
            }
            ui.mouse_released(MouseButton::Left, &[]);
        }
        assert_eq!(ui.view, View::Continue);
    }

    #[test]
    fn wide_timeline_search_and_scrolling_use_the_same_touch_coordinates() {
        use winit::event::MouseButton;
        let (mut ui, _) = super::super::tests::temporary_ui("timeline-sidebar-touch");
        ui.perform(Action::Open(View::Timeline));
        let bounds = [-160., -40., 1600., 800.];
        ui.set_display_bounds(bounds, bounds, bounds);
        ui.frame();
        let icon = ui
            .buttons
            .iter()
            .find(|b| matches!(b.action, Action::Timeline(Control::SearchIcon)))
            .unwrap()
            .rect;
        assert_eq!(icon[0] + icon[2], bounds[0] + bounds[2] - 476.);
        ui.timeline.explore.focused = true;
        ui.timeline.tick_toolbar(240, true);
        let field = ui.text_search_rect().unwrap();
        assert_eq!(field[0] + field[2], icon[0] + icon[2]);
        assert_eq!(field[1], icon[1]);

        ui.timeline_control(Control::Unfinished);
        ui.frame();
        let (x, y) = (bounds[0] + 64., bounds[1] + 310.);
        assert!(!ui.timeline_pinch_allowed((x, y)));
        let before = (ui.timeline.x, ui.timeline.y, ui.timeline.selected);
        ui.pointer_moved((x, y));
        ui.mouse_pressed(MouseButton::Left);
        ui.pointer_moved((x, y - 75.));
        ui.mouse_released(MouseButton::Left, &[]);
        assert_eq!(ui.timeline.explore.scroll, 75.);
        assert_eq!((ui.timeline.x, ui.timeline.y, ui.timeline.selected), before);
        assert!(!ui.timeline.details);
    }

    #[test]
    fn touch_pinch_then_two_finger_pan_keeps_compact_previews_stable() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-touch-pan");
        ui.perform(Action::Open(View::Timeline));
        let current = MAP.scenes["chapter7.36580"];
        ui.timeline.current = current;
        ui.timeline.selected = Some(current);
        ui.timeline.zoom = 0.4;
        ui.timeline.x = 490. - MAP.points[current].x * 0.4;
        ui.timeline.y = 365.;
        ui.timeline.dragged = true;
        ui.frame();
        let pointer = (700., 180.);
        assert!(ui.timeline_pinch_allowed(pointer));
        assert!(!ui.timeline_pinch_allowed((100., 75.)));
        assert!(!ui.timeline_pinch_allowed((1100., 580.)));
        ui.timeline_pinch(crate::touch::Pinch {
            from: pointer,
            to: pointer,
            factor: 1.25,
        });
        ui.frame();
        assert!((ui.timeline.zoom - 0.5).abs() < 0.001);
        let mut previous: HashMap<_, _> = ui.timeline.cards.iter().copied().collect();
        let mut checked = 0;
        for _ in 0..100 {
            ui.timeline_pinch(crate::touch::Pinch {
                from: pointer,
                to: (pointer.0 + 2., pointer.1 + 1.),
                factor: 1.,
            });
            ui.frame();
            for &(i, r) in &ui.timeline.cards {
                if let Some(old) = previous.get(&i) {
                    assert_eq!((r[2], r[3]), (old[2], old[3]));
                    assert!((r[0] - old[0] - 2.).abs() < 0.02);
                    assert!((r[1] - old[1] - 1.).abs() < 0.02);
                    checked += 1;
                }
            }
            previous = ui.timeline.cards.iter().copied().collect();
        }
        assert!(checked > 100);
        assert!(!dir.exists());
    }

    #[test]
    fn compact_previews_do_not_reshuffle_or_snap_during_canvas_drags() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-pan-stability");
        ui.settings.hide_spoilers = false;
        ui.perform(Action::Open(View::Timeline));
        let current = MAP.scenes["chapter7.36580"];
        ui.timeline.current = current;
        ui.timeline.selected = Some(current);
        for zoom in [0.09, 0.12, 0.2, 0.3, 0.5, 0.63] {
            for axis in [0, 1] {
                ui.timeline.zoom = zoom;
                ui.timeline.x = 490. - MAP.points[current].x * zoom;
                ui.timeline.y = 365.;
                ui.timeline.anchor = None;
                ui.timeline.trace.set(None);
                ui.timeline.dragged = true;
                let initial = ui.frame();
                assert!(initial.quads.iter().any(|q| q.thumbnail));
                let mut previous: HashMap<_, _> = ui.timeline.cards.iter().copied().collect();
                let origin = (650., 350.);
                ui.timeline.press(origin);
                let mut checked = 0;
                for step in 1..=160 {
                    let delta = step as f32 * 2.;
                    ui.timeline.pointer_moved(if axis == 0 {
                        (origin.0 + delta, origin.1)
                    } else {
                        (origin.0, origin.1 + delta)
                    });
                    // Skip the normal five-pixel click/drag threshold.
                    if !ui.timeline.dragged {
                        continue;
                    }
                    let frame = ui.frame();
                    for &(i, rect) in &ui.timeline.cards {
                        if let Some(old) = previous.get(&i) {
                            assert_eq!(
                                (rect[2], rect[3]),
                                (old[2], old[3]),
                                "node {} changed size while panning at {zoom}",
                                MAP.nodes[i].id
                            );
                            if step > 3 {
                                assert!((rect[axis] - old[axis] - 2.).abs() < 0.02);
                            }
                            checked += 1;
                        }
                    }
                    assert!(
                        frame
                            .quads
                            .iter()
                            .filter(|q| q.thumbnail)
                            .all(|q| q.standard_art)
                    );
                    previous = ui.timeline.cards.iter().copied().collect();
                }
                assert!(checked > 100, "insufficient panning coverage at {zoom}");
                ui.timeline.release();
            }
        }
        assert!(
            std::fs::read_dir(&dir).unwrap().next().is_none(),
            "browsing must not alter saves"
        );
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn compact_layout_retains_wheel_anchor_and_rebuilds_for_folded_branches() {
        let (mut ui, _) = super::super::tests::temporary_ui("timeline-compact-layout");
        ui.perform(Action::Open(View::Timeline));
        let current = MAP.scenes["chapter3.15340"];
        ui.timeline.focus(current);
        ui.frame();
        let rect = ui
            .timeline
            .cards
            .iter()
            .find(|(i, _)| *i == current)
            .unwrap()
            .1;
        let pointer = (rect[0] + rect[2] / 2., rect[1] + rect[3] / 2.);
        ui.timeline.scale_to(0.3, pointer);
        ui.frame();
        let before: Vec<_> = ui
            .timeline
            .compact
            .stops
            .iter()
            .map(|s| (s.index, s.node, s.picture))
            .collect();
        ui.timeline.press(pointer);
        ui.timeline.pointer_moved((pointer.0 + 10., pointer.1));
        ui.frame();
        assert!(
            before.iter().copied().eq(ui
                .timeline
                .compact
                .stops
                .iter()
                .map(|s| (s.index, s.node, s.picture)))
        );
        ui.timeline.release();
        // A fresh wheel gesture may return to a previously cached scale with
        // a different node under the pointer; that anchor still takes priority.
        let held = ui
            .timeline
            .compact
            .stops
            .iter()
            .find(|s| s.picture && s.node != current)
            .unwrap()
            .node;
        ui.timeline.anchor = Some((held, true));
        ui.timeline.prepare_compact();
        assert!(
            !ui.timeline
                .compact
                .stops
                .iter()
                .find(|s| s.node == held)
                .unwrap()
                .picture
        );
        ui.timeline.anchor = None;
        ui.timeline.prepare_compact();
        assert!(
            !ui.timeline
                .compact
                .stops
                .iter()
                .find(|s| s.node == held)
                .unwrap()
                .picture
        );
        let fork = MAP.points.iter().position(|p| !p.rows.is_empty()).unwrap();
        ui.timeline.folded.insert(fork);
        ui.timeline.visible = MAP.visible(&ui.timeline.folded);
        ui.timeline.prepare_compact();
        assert!(ui.timeline.visible.iter().any(|visible| !visible));
        assert!(
            ui.timeline
                .compact
                .stops
                .iter()
                .all(|s| ui.timeline.visible[s.node])
        );
    }

    fn advance_until(ui: &mut Ui, reached: impl Fn(&Ui) -> bool) {
        for _ in 0..2000 {
            if reached(ui) {
                return;
            }
            let cues = match ui.director.gate {
                Gate::Message => ui.director.advance(),
                Gate::Time { .. } | Gate::Ready => ui.director.tick(30_000),
                _ => panic!("unexpected gate {:?}", ui.director.gate),
            };
            ui.apply_cues(cues);
        }
        panic!("timeline anchor was not reached");
    }

    #[test]
    fn opening_from_review_locates_live_scenes_and_choices_without_changing_continue() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-live-position");
        ui.perform(Action::Jump("after-story.19000030".into()));
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(ui.timeline.current, MAP.scenes["after-story.19000030"]);
        let current = ui.timeline.current;
        assert_eq!(ui.timeline.trace.origin, Some(Origin::Node(current)));
        assert!(
            ui.frame()
                .text
                .iter()
                .any(|text| text.id == "tl-current" && text.value == "当前位置")
        );
        ui.frame();
        assert_eq!(ui.timeline.trace.origin, Some(Origin::Node(current)));
        let (other, rect) = *ui
            .timeline
            .cards
            .iter()
            .find(|(i, r)| *i != current && r[2] > 14. && r[0] >= ui.timeline.left())
            .unwrap();
        ui.pointer_moved((rect[0] + rect[2] / 2., rect[1] + rect[3] / 2.));
        ui.frame();
        assert_eq!(ui.timeline.trace.origin, Some(Origin::Node(other)));
        ui.pointer_moved((570., 704.));
        ui.frame();
        assert_eq!(ui.timeline.trace.origin, Some(Origin::Node(current)));
        ui.timeline_control(Control::Fit);
        ui.frame();
        assert_eq!(ui.timeline.trace.origin, None);
        ui.timeline_control(Control::Exit);
        ui.perform(Action::Open(View::Timeline));
        ui.play_from_timeline(MAP.start);
        finish_jump(&mut ui);
        let resume = ui.timeline.journal.resume;
        let visits = ui.timeline.journal.visits.len();
        let saved = std::fs::read(ui.resume_path()).unwrap();
        for entry in ["chapter2.ryou.02002020", "after-story.19000030"] {
            let message = ui
                .engine
                .story
                .nodes
                .iter()
                .find(|node| node.id != entry && ui.archive.scene_entry(node) == Some(entry))
                .unwrap()
                .id
                .clone();
            ui.perform(Action::Jump(message.clone()));
            let stage = ui.director.snapshot();
            ui.perform(Action::Open(View::Timeline));
            let current = MAP.scenes[entry];
            assert_eq!(ui.timeline.current, current);
            assert_eq!(ui.timeline.selected, Some(current));
            assert_eq!(ui.timeline.after, MAP.routes[MAP.route_ids[current]].after);
            let frame = ui.frame();
            assert!(ui.timeline.cards.iter().any(|&(i, r)| {
                i == current
                    && r[0] >= ui.timeline.left()
                    && r[1] >= 104.
                    && r[0] + r[2] <= 1280.
                    && r[1] + r[3] <= ui.timeline.bottom()
            }));
            assert!(
                frame
                    .text
                    .iter()
                    .any(|text| text.id == "tl-current" && text.value == "当前位置")
            );
            ui.timeline_control(Control::Exit);
            assert_eq!(ui.view, View::Play);
            assert_eq!(ui.engine.node().id, message);
            assert_eq!(ui.director.snapshot(), stage);
        }
        let menu = MAP.menus["chapter1.02390"][0];
        ui.perform(Action::Jump(MAP.nodes[menu].entry_message.clone()));
        advance_until(&mut ui, |u| u.director.gate == Gate::Choice);
        assert!(MAP.nodes[menu].matches_options(ui.director.choice_options()));
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(ui.timeline.current, menu);
        assert_eq!(ui.timeline.selected, Some(menu));
        assert_eq!(ui.timeline.journal.resume, resume);
        assert_eq!(ui.timeline.journal.visits.len(), visits);
        assert_eq!(std::fs::read(ui.resume_path()).unwrap(), saved);
        ui.perform(Action::Open(View::Title));
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(ui.timeline.current, MAP.start);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn opening_from_play_after_rollback_follows_the_current_visit() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-rollback-position");
        ui.perform(Action::Start(false));
        advance_until(&mut ui, |u| u.timeline.journal.cursor.is_some());
        let start = ui.timeline.journal.cursor.unwrap().0;
        advance_until(&mut ui, |u| u.timeline.journal.cursor.unwrap().0 != start);
        let resume = ui.timeline.journal.resume;
        ui.perform(Action::Rollback);
        assert_ne!(ui.timeline.journal.cursor.map(|c| c.0), resume);
        let current = MAP.scenes[ui.archive.scene_entry(ui.engine.node()).unwrap()];
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(ui.timeline.current, current);
        assert_eq!(ui.timeline.selected, Some(current));
        let frame = ui.frame();
        assert!(frame.text.iter().any(|text| text.id == "tl-current"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_double_clicking_the_node_word_opens_the_old_load_screen() {
        use winit::event::MouseButton;
        let (mut ui, _dir) = super::super::tests::temporary_ui("timeline-node-word");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        let frame = ui.frame();
        let word = frame
            .text
            .iter()
            .find(|t| t.value == "节点" && t.id == "tl-node-word")
            .unwrap()
            .rect;
        let inside = (word[0] + 7., word[1] + 12.);
        let number = (word[0] - 18., inside.1);
        let suffix = (word[0] + word[2] + 7., inside.1);
        let click = |ui: &mut Ui, point| {
            ui.pointer_moved(point);
            ui.mouse_pressed(MouseButton::Left);
            ui.mouse_released(MouseButton::Left, &[]);
        };
        for point in [number, number, inside, suffix, inside] {
            click(&mut ui, point);
            assert_eq!(ui.view, View::Timeline);
        }
        ui.timeline.last_node_word_click = Some(Instant::now() - Duration::from_secs(2));
        click(&mut ui, inside);
        assert_eq!(ui.view, View::Timeline);
        click(&mut ui, inside);
        assert_eq!(ui.view, View::Continue);
        ui.escape();
        assert_eq!(ui.view, View::Timeline);
        click(&mut ui, inside);
        assert_eq!(ui.view, View::Timeline);
    }

    #[test]
    fn an_unvisited_timeline_node_becomes_normal_play_and_the_continue_point() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-full-map");
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(
            ui.timeline.visible.iter().filter(|v| **v).count(),
            MAP.nodes.len()
        );
        assert!(MAP.nodes.len() > 7000 && MAP.visible(&HashSet::new())[MAP.after_start]);
        assert!(ui.timeline.bookmarks.is_empty());
        assert_eq!(ui.timeline.selected, Some(MAP.start));
        assert_eq!(
            MAP.route(MAP.scenes["chapter2.ryou.02002020"]),
            "学园篇 · 藤林椋线"
        );
        assert_eq!(MAP.route(MAP.menus["chapter2.04830"][0]), "学园篇 · 共通线");
        let menu = MAP.menus["chapter1.02390"][0];
        ui.timeline_control(Control::Pick(menu));
        assert_eq!(ui.timeline.current, MAP.start);
        let frame = ui.frame();
        assert!(
            !frame
                .text
                .iter()
                .any(|t| matches!(t.id.as_str(), "tl-route" | "tl-position"))
        );
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "tl-title" && t.value == "剧情时间线")
        );
        assert!(!ui.resume_path().exists());
        ui.timeline_key(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::Timeline);
        assert!(!ui.resume_path().exists());
        finish_jump(&mut ui);
        assert!(!ui.review_mode && ui.navigation.is_empty());
        assert!(MAP.nodes[menu].matches_options(ui.director.choice_options()));
        let saved = persistence::read_snapshot(&ui.resume_path()).unwrap();
        assert!(!saved.review && saved.direction.unwrap().gate == Gate::Choice);
        assert_eq!(saved.node_id, ui.engine.node().id);
        assert_eq!(saved.timeline_visit, ui.timeline.journal.cursor);
        ui.escape();
        assert_eq!(ui.view, View::Pause);
        ui.perform(Action::Open(View::Title));
        ui.perform(Action::Open(View::Timeline));
        assert_eq!(ui.timeline.current, menu);
        ui.save(0);
        let quick = std::fs::read(ui.slot(0)).unwrap();
        let after = MAP.scenes["after-story.19000030"];
        ui.story_progress.flags.insert("@光".into(), 4);
        ui.play_from_timeline(after);
        finish_jump(&mut ui);
        assert_eq!(std::fs::read(ui.slot(0)).unwrap(), quick);
        assert_eq!(ui.engine.node().id, "after-story.19000030");
        assert_eq!(ui.engine.history_nodes().count(), 0);
        assert_eq!(ui.director.state.flags.get("@光"), Some(&4));
        let saved = persistence::read_snapshot(&ui.resume_path()).unwrap();
        assert_eq!(saved.node_id, ui.engine.node().id);
        assert!(!saved.review);
        for key in ui.director.persistent_flags() {
            assert_eq!(
                ui.director.state.flags.get(key),
                ui.story_progress.start_flags().get(key)
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn route_directory_and_overview_preserve_the_saved_route_and_real_branches() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-route-directory");
        ui.settings.hide_spoilers = false;
        ui.perform(Action::Open(View::Timeline));
        let start = ui.timeline.current;
        assert_eq!(
            MAP.route(MAP.scenes["chapter31.ryou.02119260"]),
            "学园篇 · 藤林杏线"
        );
        let fork = MAP.menus["chapter6.33930"][0];
        let activity = MAP.nodes[fork]
            .options
            .iter()
            .position(|o| o.id == "option.seen0419.00033960")
            .unwrap();
        assert!(
            MAP.outgoing[fork]
                .iter()
                .filter(|&&e| MAP.edges[e].option == Some(activity))
                .count()
                > 1
        );
        ui.timeline.focus(fork);
        let frame = ui.frame();
        let prefix = format!("tl-answer-{fork}-");
        let activities = frame.text.iter().filter(|t| {
            t.id.starts_with(&prefix) && t.value == MAP.nodes[fork].options[activity].text
        });
        assert_eq!(activities.count(), 1);
        let kotomi = MAP.route_ids[MAP.scenes["chapter2.kotomi.03000010"]];
        ui.timeline_control(Control::Route(Some(kotomi)));
        assert_eq!(MAP.route_ids[ui.timeline.selected.unwrap()], kotomi);
        assert_eq!(ui.timeline.current, start);
        assert!(ui.timeline.visible.iter().all(|v| *v));
        assert!(!ui.resume_path().exists());
        ui.timeline_control(Control::Fit);
        let frame = ui.frame();
        assert!(frame.text.iter().any(|t| t.id == "tl-macro-After Story"));
        assert!(ui.buttons.iter().any(
            |b| matches!(b.action,Action::Timeline(Control::Focus(i)) if MAP.route_ids[i]==kotomi)
        ));
        let after = MAP.after_start;
        ui.timeline_control(Control::Focus(after));
        assert_eq!(ui.timeline.browsing, Some(MAP.route_ids[after]));
        ui.timeline_control(Control::Locate);
        assert_eq!(ui.timeline.selected, Some(start));
        assert_eq!(ui.timeline.browsing, None);
        assert!(
            std::fs::read_dir(&dir).unwrap().next().is_none(),
            "browsing routes must not write player data"
        );
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn atlas_zoom_and_navigator_keep_the_browsed_scene_in_view() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-navigation");
        ui.perform(Action::Open(View::Timeline));
        ui.timeline_control(Control::Fit);
        let s = &mut ui.timeline;
        let saved = s.current;
        assert!(!s.mini_visible());
        let seam = (s.screen_x(MAP.boundary) - s.left()) / (1280. - s.left());
        assert!((0.57..0.65).contains(&seam));
        let pointer = (595., 665.);
        let date = s.world_at(pointer.0);
        while s.zoom < 0.1 {
            s.scale_to(s.zoom * 1.22, pointer);
        }
        assert!((s.screen_x(date) - pointer.0).abs() < 1.);
        let onscreen = |s: &Timeline| {
            MAP.points.iter().enumerate().any(|(i, n)| {
                let x = s.screen_x(n.x);
                let y = s.y + s.world_y(i, s.zoom) * s.zoom;
                s.visible[i] && (s.left()..1280.).contains(&x) && (104. ..s.bottom()).contains(&y)
            })
        };
        assert!(s.mini_visible() && onscreen(s));
        let scale = s.zoom;
        let [x, y, w, h] = s.mini_plot();
        s.press((x + w * 0.9, y + h * 0.5));
        assert!(s.release() && s.after && onscreen(s));
        let [x, y, w, h] = s.mini_frame();
        let start = (x + w / 2., y + h / 2.);
        let before = s.x;
        s.press(start);
        s.pointer_moved((start.0 - 30., start.1));
        assert!(s.release() && (s.x - before).abs() > 100. && onscreen(s));
        assert_eq!((s.zoom, s.current), (scale, saved));
        assert!(!ui.resume_path().exists());
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn hover_only_follows_guaranteed_paths_and_keeps_the_pointer_anchor() {
        let meeting = MAP.scenes["chapter3.15340"];
        let left = MAP.scenes["chapter3.15290"];
        let other = MAP.scenes["chapter3.15330"];
        let next = MAP.scenes["chapter3.16360"];
        let mut trail = Trace::default();
        trail.set(Some(Origin::Node(meeting)));
        assert_eq!(trail.nodes[&left], trace::BEFORE);
        assert_eq!(trail.nodes[&other], trace::BEFORE);
        assert_eq!(trail.nodes[&next], trace::AFTER);
        trail.set(Some(Origin::Node(left)));
        assert!(!trail.nodes.contains_key(&other));
        assert!(
            MAP.points[MAP.scenes["after-story.19140470"]]
                .next
                .is_none()
        );
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-zoom-anchor");
        ui.perform(Action::Open(View::Timeline));
        ui.timeline.focus(meeting);
        ui.frame();
        let (_, r) = ui
            .timeline
            .cards
            .iter()
            .find(|(i, _)| *i == meeting)
            .unwrap();
        let pointer = (r[0] + r[2] * 0.6, r[1] + r[3] * 0.4);
        ui.timeline.scale_to(0.5, pointer);
        ui.frame();
        let (_, r) = ui
            .timeline
            .cards
            .iter()
            .find(|(i, _)| *i == meeting)
            .unwrap();
        assert!(
            (pointer.0 - r[0] - r[2] * 0.6).abs() < 0.1
                && (pointer.1 - r[1] - r[3] * 0.4).abs() < 0.1
        );
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn zoomed_scene_cards_fit_the_title_and_optional_route_line() {
        let (mut ui, _) = super::super::tests::temporary_ui("timeline-card-caption");
        ui.settings.hide_spoilers = false;
        ui.perform(Action::Open(View::Timeline));
        let shared = MAP
            .points
            .iter()
            .position(|p| p.rows.is_empty() && p.passage.is_some())
            .unwrap();
        for i in [MAP.scenes["nagisa-mei.18152710"], shared] {
            for z in [0.9, 2.] {
                ui.timeline.zoom = z;
                ui.timeline.x = 680. - MAP.points[i].x * z;
                ui.timeline.y = 360. - MAP.points[i].y * z;
                let frame = ui.frame();
                let (_, card) = ui
                    .timeline
                    .cards
                    .iter()
                    .find(|(node, _)| *node == i)
                    .unwrap();
                let title = frame
                    .text
                    .iter()
                    .find(|t| t.id == format!("tl-card-{}", MAP.nodes[i].id))
                    .unwrap();
                let mut bottom = card[1] + card[3];
                if MAP.points[i].passage.is_some() {
                    let second = frame
                        .text
                        .iter()
                        .find(|t| t.id == format!("tl-shared-{i}"))
                        .unwrap();
                    assert!(second.rect[1] + second.size * 1.5 <= bottom);
                    bottom = second.rect[1];
                }
                let title_band = bottom - title.rect[1];
                assert!(title_band >= title.size * 1.49 && title_band <= title.size * 1.9);
            }
        }
    }

    #[test]
    fn choosing_a_visited_fork_updates_continue_and_preserves_manual_saves() {
        let (mut ui, dir) = super::super::tests::temporary_ui("timeline-branches");
        ui.perform(Action::Start(false));
        advance_until(&mut ui, |u| u.director.gate == Gate::Choice);
        let fork = ui.timeline.journal.cursor.unwrap().0;
        ui.perform(Action::Choice(0));
        advance_until(&mut ui, |u| u.timeline.journal.cursor.unwrap().0 != fork);
        ui.perform(Action::Save(1));
        let manual_slot = std::fs::read(ui.slot(1)).unwrap();
        ui.perform(Action::Open(View::Title));
        ui.perform(Action::Open(View::Timeline));
        let fork_index = MAP
            .match_visit(&ui.timeline.journal.visits[ui.timeline.journal.by_id[&fork]])
            .unwrap();
        ui.timeline_control(Control::Pick(fork_index));
        assert!(ui.timeline.details);
        ui.timeline_control(Control::Pick(fork_index));
        finish_jump(&mut ui);
        assert_eq!(ui.timeline.journal.cursor, Some((fork, None)));
        assert_eq!(ui.director.gate, Gate::Choice);
        assert_eq!(ui.view, View::Play);
        ui.perform(Action::Choice(1));
        advance_until(&mut ui, |u| u.timeline.journal.cursor.unwrap().0 != fork);
        ui.perform(Action::Save(2));
        let position = ui.director.snapshot();
        let message = ui.engine.node().id.clone();
        let visit = ui.timeline.journal.cursor;
        ui.perform(Action::Open(View::Title));
        assert_eq!(std::fs::read(ui.slot(1)).unwrap(), manual_slot);
        let new_save = persistence::read_snapshot(&ui.slot(2)).unwrap();
        assert!(!new_save.review && new_save.direction == Some(position.clone()));
        drop(ui);
        let mut ui = Ui::new(dir.clone()).unwrap();
        ui.perform(Action::Continue);
        assert_eq!(ui.view, View::Play);
        assert!(!ui.review_mode && ui.engine.node().id == message);
        assert_eq!(ui.director.snapshot(), position);
        assert_eq!(ui.timeline.journal.cursor, visit);
        let reopened = Journal::load(&ui.save_dir);
        let branches: HashSet<_> = reopened
            .visits
            .iter()
            .filter(|v| v.parent == Some(fork))
            .filter_map(|v| v.option)
            .collect();
        assert_eq!(branches, HashSet::from([0, 1]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
