//! Discovery is indexed by canonical map nodes, not by the number of paths to them.
//! Bookmarks use script identifiers on disk so recompiling the layout is harmless.
use super::*;
use serde::{Deserialize, Serialize};

const SEARCH: Rect = [435., 13., 369., 37.];
pub(super) const RESULT_HEIGHT: f32 = 53.;

#[derive(Default, Copy, Clone)]
pub(super) struct Progress {
    pub scenes: usize,
    pub seen: usize,
    pub options: usize,
    pub tried: usize,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Line {
    pub message: String,
    pub voice: Option<String>,
    pub stage: PlaybackSnapshot,
    pub cursor: Option<visits::Cursor>,
}

impl Line {
    pub fn caption(&self, engine: &Engine) -> (String, String) {
        let Some(n) = engine.node_by_id(&self.message) else {
            return (String::new(), "台词不可用".into());
        };
        let flags = &self.stage.state.flags;
        (
            text::resolve_names(&n.speaker, false, flags),
            text::resolve_names(&n.text, false, flags),
        )
    }
}

#[derive(Serialize, Deserialize)]
struct Favorite {
    node: String,
    line: Option<Box<Line>>,
}

#[derive(Default)]
pub(super) struct Favorites {
    items: Vec<Favorite>,
    unavailable: bool,
}

impl Favorites {
    pub fn load(dir: &Path) -> Self {
        match crate::settings::read_json(&dir.join("favorites.json")) {
            Ok(items) => Self {
                items: items.unwrap_or_default(),
                unavailable: false,
            },
            Err(error) => {
                eprintln!("无法读取收藏：{error}");
                Self {
                    unavailable: true,
                    ..Self::default()
                }
            }
        }
    }
    fn position(&self, node: &str, line: Option<&str>) -> Option<usize> {
        self.items.iter().position(|item| match (&item.line, line) {
            (Some(l), Some(id)) => l.message == id,
            (None, None) => item.node == node,
            _ => false,
        })
    }
    fn toggle(&mut self, dir: &Path, item: Favorite) -> anyhow::Result<bool> {
        anyhow::ensure!(!self.unavailable, "原收藏文件无法读取，已保留原文件");
        let remove = self.position(&item.node, item.line.as_ref().map(|l| l.message.as_str()));
        let removed = if let Some(j) = remove {
            Some((j, self.items.remove(j)))
        } else {
            self.items.push(item);
            None
        };
        if let Err(error) = crate::settings::write_json(&dir.join("favorites.json"), &self.items) {
            if let Some((j, old)) = removed {
                self.items.insert(j, old);
            } else {
                self.items.pop();
            }
            return Err(error);
        }
        Ok(remove.is_none())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Unfinished,
    Favorites,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Hit {
    pub node: usize,
    pub line: Option<usize>,
}

#[derive(Default)]
pub(super) struct Explore {
    pub favorites: Favorites,
    pub line: Option<usize>,
    pub shield: bool,
    pub marks: bool,
    pub picked: HashSet<(usize, usize)>,
    pub counts: Vec<Progress>,
    pub total: Progress,
    pub focused: bool,
    pub select_all: bool,
    search_phase: f32,
    pub shield_phase: f32,
    pub query: String,
    pub composing: String,
    pub filter: Filter,
    pub results: Vec<Hit>,
    pub scroll: f32,
    pub highlight: Option<usize>,
    // Built only on first text search. No text indexing or sorting during panning.
    search: Vec<String>,
    ids: HashMap<&'static str, usize>,
    starred: HashSet<usize>,
}

impl Explore {
    pub fn load(dir: &Path) -> Self {
        Self {
            favorites: Favorites::load(dir),
            ..Default::default()
        }
    }

    pub fn listing(&self) -> bool {
        self.filter != Filter::All || !self.query.trim().is_empty()
    }
    pub fn blur(&mut self) {
        self.composing.clear();
        self.focused = false;
        self.select_all = false;
        if self.query.trim().is_empty() {
            self.query.clear();
        }
    }
    pub fn tick(&mut self, delta: u64, animate: bool) {
        let advance = |phase: f32, enabled: bool, duration: f32| {
            let step = if animate { delta as f32 / duration } else { 1. };
            (phase + if enabled { step } else { -step }).clamp(0., 1.)
        };
        self.search_phase = advance(
            self.search_phase,
            self.focused || !self.query.is_empty(),
            240.,
        );
        self.shield_phase = advance(self.shield_phase, self.shield, 200.);
    }
    pub fn search_rect(&self) -> Rect {
        let [x, y, w, h] = SEARCH;
        let inset = (w - h) * (1. - self.search_phase).powi(3);
        [x + inset, y, w - inset, h]
    }
    pub fn reset_filter(&mut self) {
        self.filter = Filter::All;
        self.query.clear();
        self.blur();
        self.highlight = None;
        self.scroll = 0.;
        self.results.clear();
    }
    pub fn remaining(&self, i: usize) -> usize {
        (0..MAP.nodes[i].options.len())
            .filter(|&j| !self.picked.contains(&(i, j)))
            .count()
    }
    fn update_stars(&mut self) {
        self.starred.clear();
        for item in &self.favorites.items {
            if let Some(&i) = self.ids.get(item.node.as_str()) {
                self.starred.insert(i);
            }
        }
    }
    pub fn starred(&self, i: usize) -> bool {
        self.starred.contains(&i)
    }
    pub fn line_at(&self, j: usize) -> Option<&Line> {
        self.favorites.items.get(j)?.line.as_deref()
    }
    pub fn line(&self) -> Option<&Line> {
        self.line_at(self.line?)
    }
    pub fn saved(&self, i: usize) -> bool {
        self.line.is_some() || self.favorites.position(&MAP.nodes[i].id, None).is_some()
    }
}

fn scene_for(engine: &Engine, archive: &archive::Archive, message: &str) -> Option<usize> {
    MAP.scenes
        .get(message)
        .or_else(|| {
            let node = engine.node_by_id(message)?;
            MAP.scenes.get(archive.scene_entry(node)?)
        })
        .copied()
}

impl Timeline {
    pub(in crate::ui) fn tick_toolbar(&mut self, delta: u64, animate: bool) {
        self.explore.tick(delta, animate);
    }
    pub(super) fn show_results(&mut self) {
        self.library = false;
        if !self.directory {
            self.directory = true;
            self.x += self.left() * 0.5;
            self.clamp_pan();
        }
    }
    pub(super) fn clear_query(&mut self, engine: &Engine, focus: bool) {
        self.explore.query.clear();
        self.explore.blur();
        self.explore.focused = focus;
        self.refresh_results(engine);
    }
    pub(in crate::ui) fn favorite_line(&self, id: &str) -> bool {
        self.explore.favorites.position("", Some(id)).is_some()
    }
    pub(super) fn hidden(&self, i: usize) -> bool {
        self.explore.shield && !self.bookmarks.contains_key(&i)
    }
    pub(super) fn rebuild_progress(&mut self, engine: &Engine) {
        let e = &mut self.explore;
        if e.ids.is_empty() {
            e.ids.extend(
                MAP.nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id.as_str(), i)),
            );
        }
        e.update_stars();
        e.picked.clear();
        for v in &self.journal.visits {
            if !v.chosen.is_empty()
                && let Some(i) = MAP.match_visit(v)
            {
                for &j in &v.chosen {
                    if j < MAP.nodes[i].options.len() {
                        e.picked.insert((i, j));
                    }
                }
            }
        }
        e.counts = vec![Progress::default(); MAP.routes.len()];
        e.total = Progress::default();
        for (i, n) in MAP.nodes.iter().enumerate() {
            // Shared and converging nodes count once, on the route owning their card.
            let tried = n.options.len() - e.remaining(i);
            for count in [&mut e.counts[MAP.route_ids[i]], &mut e.total] {
                count.scenes += 1;
                count.seen += usize::from(self.bookmarks.contains_key(&i));
                count.options += n.options.len();
                count.tried += tried;
            }
        }
        self.refresh_results(engine);
    }
    fn index_search(&mut self, engine: &Engine, archive: &archive::Archive) {
        if !self.explore.search.is_empty() {
            return;
        }
        let mut search: Vec<_> = MAP
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let mut s = format!(
                    "{} {} {} {}",
                    MAP.route(i),
                    MAP.days[MAP.points[i].group].name,
                    n.title,
                    n.id
                );
                for answer in &n.options {
                    s.push(' ');
                    s.push_str(&answer.text);
                }
                if let Some(node) = engine.node_by_id(&n.entry_message) {
                    s.push_str(&format!(" {} {}", node.speaker, node.text));
                }
                s.to_lowercase()
            })
            .collect();
        for n in &engine.story.nodes {
            if let Some(&i) = archive.scene_entry(n).and_then(|id| MAP.scenes.get(id)) {
                for field in [&n.speaker, &n.text, &n.japanese_speaker, &n.japanese_text] {
                    if !field.is_empty() {
                        search[i].push('\n');
                        search[i].extend(field.chars().flat_map(char::to_lowercase));
                    }
                }
            }
        }
        self.explore.search = search;
    }
    pub(super) fn refresh_results(&mut self, engine: &Engine) {
        let e = &mut self.explore;
        e.highlight = None;
        e.scroll = 0.;
        e.results.clear();
        if !e.listing() {
            return;
        }
        let query = e.query.trim().to_lowercase();
        let matches = |i: usize| !e.shield || self.bookmarks.contains_key(&i);
        let search = |i: usize| query.is_empty() || (matches(i) && e.search[i].contains(&query));
        if e.filter == Filter::Favorites {
            for (j, item) in e.favorites.items.iter().enumerate().rev() {
                let Some(&i) = e.ids.get(item.node.as_str()) else {
                    continue;
                };
                if let Some(line) = &item.line {
                    // A line saved from history has been read, even if the scene
                    // is absent from the journal. Keep the scene title protected.
                    if !query.is_empty()
                        && !engine.node_by_id(&line.message).is_some_and(|n| {
                            let title = if matches(i) {
                                MAP.nodes[i].title.as_str()
                            } else {
                                ""
                            };
                            [
                                n.speaker.as_str(),
                                n.text.as_str(),
                                n.speaker_japanese(),
                                n.japanese(),
                                title,
                            ]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&query))
                        })
                    {
                        continue;
                    }
                } else if !search(i) {
                    continue;
                }
                e.results.push(Hit {
                    node: i,
                    line: item.line.as_ref().map(|_| j),
                });
            }
        } else {
            for i in 0..MAP.nodes.len() {
                if (e.filter != Filter::Unfinished || e.remaining(i) > 0) && search(i) {
                    e.results.push(Hit {
                        node: i,
                        line: None,
                    });
                }
            }
            e.results
                .sort_by_cached_key(|h| (MAP.points[h.node].group, MAP.points[h.node].x as i32));
        }
    }
    pub(super) fn results_rect(&self) -> Rect {
        let note = if self.explore.shield { 44. } else { 0. };
        [0., 111., self.left() - 1., self.bottom() - 111. - note]
    }
    pub(super) fn scroll_results(&mut self, dy: f32) {
        let max =
            (self.explore.results.len() as f32 * RESULT_HEIGHT - self.results_rect()[3]).max(0.);
        self.explore.scroll = (self.explore.scroll + dy).clamp(0., max);
    }
    pub(super) fn focus_result(&mut self, index: usize) -> Option<Hit> {
        let hit = self.explore.results.get(index).copied()?;
        self.library = false;
        self.browsing = None;
        if !self.visible[hit.node] {
            self.folded.clear();
            self.visible = MAP.visible(&self.folded);
        }
        self.explore.highlight = Some(index);
        self.explore.line = hit.line;
        if self.selected != Some(hit.node) {
            self.entry.cancel();
        }
        self.focus(hit.node);
        self.accessible_reveal_scene(hit.node);
        self.last_click = None;
        let top = index as f32 * RESULT_HEIGHT;
        let height = self.results_rect()[3];
        if top < self.explore.scroll {
            self.explore.scroll = top;
        } else if top + RESULT_HEIGHT > self.explore.scroll + height {
            self.explore.scroll = top + RESULT_HEIGHT - height;
        }
        self.scroll_results(0.);
        Some(hit)
    }
    pub(super) fn select_result(&mut self, index: usize, director: &Director) {
        if index >= self.explore.results.len() {
            return;
        }
        self.dismiss_details();
        self.details = true;
        let hit = self.focus_result(index).unwrap();
        if hit.line.is_none() && !cfg!(feature = "accessibility") {
            self.prepare_entry(hit.node, director);
        }
    }
}

impl Ui {
    pub(in crate::ui) fn timeline_search_active(&self) -> bool {
        self.view == View::Timeline && self.timeline.explore.focused
    }
    pub(in crate::ui) fn timeline_search_rect(&self) -> Option<Rect> {
        self.timeline_search_active()
            .then(|| self.timeline.explore.search_rect())
    }
    pub(in crate::ui) fn timeline_preedit(&mut self, text: String) {
        self.timeline.explore.composing = text;
    }
    pub(in crate::ui) fn timeline_blur(&mut self) {
        self.timeline.explore.blur();
    }
    pub(in crate::ui) fn timeline_insert(&mut self, text: &str) {
        let s = &mut self.timeline;
        let e = &mut s.explore;
        e.composing.clear();
        if std::mem::take(&mut e.select_all) {
            e.query.clear();
        }
        let remaining = 80usize.saturating_sub(e.query.chars().count());
        e.query
            .extend(text.chars().filter(|c| !c.is_control()).take(remaining));
        if !e.query.trim().is_empty() {
            s.show_results();
            s.index_search(&self.engine, &self.archive);
        }
        s.refresh_results(&self.engine);
    }
    pub(super) fn search_key(&mut self, key: &Key) -> bool {
        if !self.timeline_search_active() {
            return false;
        }
        let ctrl = self.settings_ctrl();
        let s = &mut self.timeline;
        match key {
            Key::Named(NamedKey::Escape) => s.clear_query(&self.engine, false),
            Key::Named(NamedKey::Enter) => {
                if s.explore.composing.is_empty() {
                    if !s.explore.results.is_empty() {
                        s.select_result(s.explore.highlight.unwrap_or(0), &self.director);
                    }
                    self.timeline_blur();
                }
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)
                if !s.explore.results.is_empty() =>
            {
                let down = *key == Key::Named(NamedKey::ArrowDown);
                let index = s.explore.highlight.map_or(0, |j| {
                    if down {
                        (j + 1).min(s.explore.results.len() - 1)
                    } else {
                        j.saturating_sub(1)
                    }
                });
                s.explore.highlight = Some(index);
                let y = index as f32 * RESULT_HEIGHT;
                let visible = s.results_rect()[3];
                s.explore.scroll = s.explore.scroll.clamp(y + RESULT_HEIGHT - visible, y);
            }
            Key::Named(NamedKey::Backspace) => {
                if ctrl || s.explore.select_all {
                    s.explore.query.clear();
                } else {
                    s.explore.query.pop();
                }
                self.timeline_insert("");
            }
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("a") => {
                s.explore.select_all = !s.explore.query.is_empty();
            }
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("v") => {
                match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    Ok(text) => self.timeline_insert(&text),
                    Err(_) => self.notify("剪贴板中没有可用文字"),
                }
            }
            Key::Character(text) if !ctrl => self.timeline_insert(text),
            Key::Named(NamedKey::Space) => self.timeline_insert(" "),
            _ => {}
        }
        true
    }

    pub(in crate::ui) fn favorite_dialogue(
        &mut self,
        stage: PlaybackSnapshot,
        voice: Option<String>,
    ) {
        let Some(message) = stage.state.message.clone() else {
            return;
        };
        let journal = &self.timeline.journal;
        let cursor = if self.review_mode {
            None
        } else {
            journal.cursor_at(&stage)
        };
        let Some(i) = scene_for(&self.engine, &self.archive, &message).or_else(|| {
            cursor
                .and_then(|(id, _)| journal.by_id.get(&id))
                .and_then(|&j| MAP.match_visit(&journal.visits[j]))
        }) else {
            self.notify("找不到这句台词所属的场景");
            return;
        };
        let item = Favorite {
            node: MAP.nodes[i].id.clone(),
            line: Some(Box::new(Line {
                message,
                voice,
                stage,
                cursor,
            })),
        };
        match self.timeline.explore.favorites.toggle(&self.save_dir, item) {
            Ok(true) => self.notify("已收藏台词"),
            Ok(false) => self.notify("已取消收藏"),
            Err(error) => self.notify(format!("无法更新收藏：{error}")),
        }
    }
    pub(super) fn toggle_favorite(&mut self) {
        let s = &mut self.timeline;
        let Some(i) = s.selected else { return };
        if s.hidden(i) && s.explore.line().is_none() {
            return;
        }
        let item = Favorite {
            node: MAP.nodes[i].id.clone(),
            line: s.explore.line().map(|line| {
                Box::new(Line {
                    message: line.message.clone(),
                    voice: line.voice.clone(),
                    stage: line.stage.clone(),
                    cursor: line.cursor,
                })
            }),
        };
        match s.explore.favorites.toggle(&self.save_dir, item) {
            Ok(_) => {
                if s.explore.line.take().is_some() {
                    s.dismiss_details();
                }
                s.explore.update_stars();
                if s.explore.filter == Filter::Favorites {
                    let old = s.explore.scroll;
                    s.refresh_results(&self.engine);
                    s.scroll_results(old);
                }
            }
            Err(error) => self.notify(format!("无法更新收藏：{error}")),
        }
    }
    pub(super) fn resume_line(&mut self) {
        let s = &self.timeline;
        let (Some(i), Some(line)) = (s.selected, s.explore.line()) else {
            return;
        };
        let mut director = self.director.clone();
        if let Err(error) = director
            .upgrade_snapshot(line.stage.clone())
            .and_then(|saved| director.restore(saved, &line.message))
        {
            self.notify(format!("无法恢复收藏的台词：{error}"));
            return;
        }
        let id = line.message.clone();
        let cursor = line
            .cursor
            .filter(|(id, _)| s.journal.by_id.contains_key(id));
        self.finish_timeline_jump(i, director, &id, cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::temporary_ui;
    use clannad_remake::direction::Gate;
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_result_navigation_reaches_the_last_row_and_enter_only_opens_details() {
        let (mut ui, dir) = temporary_ui("a11y-search-last-result");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.timeline.explore.shield = false;
        ui.timeline_control(Control::Unfinished);
        let last = ui.timeline.explore.results.len().checked_sub(1).unwrap();
        let rows_on_screen = (ui.timeline.results_rect()[3] / RESULT_HEIGHT).ceil() as usize;
        assert!(
            last + 1 > rows_on_screen,
            "use the current game's real long result list"
        );
        let scene = ui.timeline.explore.results[last].node;
        let before = ui.director.snapshot();
        ui.accessibility_test_focus_action(|action| {
            matches!(action, Action::Timeline(Control::Result(0)))
        });
        ui.key_pressed(&Key::Named(NamedKey::End));
        assert_eq!(ui.timeline.explore.highlight, Some(last));
        assert_eq!(ui.timeline.selected, Some(scene));
        assert!(!ui.timeline.details);
        assert!(
            ui.frame()
                .text
                .iter()
                .any(|text| text.id == format!("tl-result-{last}"))
        );
        ui.key_pressed(&Key::Named(NamedKey::Enter));
        assert!(ui.timeline.details);
        assert_eq!(ui.timeline.accessible_scene(), Some(scene));
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(dir).ok();
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_search_result_updates_and_reveals_the_same_tree_scene() {
        let (mut ui, dir) = temporary_ui("a11y-search-tree-sync");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        let before = ui.director.snapshot();
        let selected = ui.timeline.accessible_scene().unwrap();
        let target = if selected + 1 == MAP.nodes.len() {
            0
        } else {
            MAP.nodes.len() - 1
        };
        ui.timeline.explore.results = vec![Hit {
            node: target,
            line: None,
        }];
        ui.timeline.select_result(0, &ui.director);
        assert_eq!(ui.timeline.selected, Some(target));
        assert_eq!(ui.timeline.accessible_scene(), Some(target));
        assert!(
            ui.frame()
                .text
                .iter()
                .any(|text| text.id == format!("timeline/tree/scene/{target}"))
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn search_icon_expands_left_and_keeps_filters_independent() {
        let (mut ui, dir) = temporary_ui("timeline-toolbar");
        ui.perform(Action::Open(View::Timeline));
        let frame = ui.frame();
        assert!(!frame.text.iter().any(|t| t.id == "tl-search"));
        let icon = ui
            .buttons
            .iter()
            .find(|b| matches!(b.action, Action::Timeline(Control::SearchIcon)))
            .unwrap()
            .rect;
        assert_eq!(icon[2], icon[3]);
        assert_eq!(ui.text_search_rect(), None);
        ui.timeline_control(Control::SearchIcon);
        ui.timeline.tick_toolbar(80, true);
        let rect = ui.text_search_rect().unwrap();
        assert!(rect[0] < icon[0] && rect[0] > SEARCH[0]);
        assert!((rect[0] + rect[2] - icon[0] - icon[2]).abs() < 0.01);
        ui.timeline.tick_toolbar(160, true);
        assert_eq!(ui.text_search_rect(), Some(SEARCH));
        ui.timeline.press((35., 32.));
        ui.timeline.tick_toolbar(0, false);
        assert_eq!(ui.timeline.explore.search_rect(), icon);
        assert!(!ui.text_search_active());

        ui.timeline_control(Control::Unfinished);
        let count = ui.timeline.explore.results.len();
        ui.key_pressed(&Key::Character("/".into()));
        ui.timeline.tick_toolbar(0, false);
        ui.type_search_query("春原");
        ui.timeline.press((35., 32.));
        ui.timeline.tick_toolbar(240, true);
        assert!(!ui.text_search_active());
        assert_eq!(ui.timeline.explore.search_rect(), SEARCH);
        assert_eq!(ui.timeline.explore.query, "春原");
        ui.set_settings_ctrl(true);
        ui.key_pressed(&Key::Character("f".into()));
        ui.set_settings_ctrl(false);
        ui.type_search_query("古河");
        assert_eq!(ui.timeline.explore.query, "古河");
        ui.timeline_control(Control::EraseQuery);
        assert!(ui.text_search_active() && ui.timeline.explore.query.is_empty());
        assert_eq!(ui.timeline.explore.results.len(), count);
        ui.key_pressed(&Key::Named(NamedKey::Escape));
        assert!(!ui.text_search_active());
        assert!(ui.timeline.explore.filter == Filter::Unfinished);
        ui.timeline.tick_toolbar(240, true);
        assert_eq!(ui.timeline.explore.search_rect(), icon);
        assert_eq!(ui.view, View::Timeline);
        if dir.exists() {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn picked_answers_survive_immediate_rewind_reopening_and_legacy_visits() {
        let (mut ui, dir) = temporary_ui("explore-picked");
        ui.perform(Action::Start(false));
        for _ in 0..2000 {
            let cues = match ui.director.gate {
                Gate::Choice => break,
                Gate::Message => ui.director.advance(),
                Gate::Time { .. } | Gate::Ready => ui.director.tick(30_000),
                _ => panic!("unexpected gate {:?}", ui.director.gate),
            };
            ui.apply_cues(cues);
        }
        assert_eq!(ui.director.gate, Gate::Choice);
        let director = ui.director.clone();
        let id = ui.timeline.journal.cursor.unwrap().0;
        let fork = MAP
            .match_visit(ui.timeline.journal.current().unwrap())
            .unwrap();
        assert!(!ui.timeline.journal.was_chosen(&director, 0));
        ui.perform(Action::Choice(0));
        let mut journal = Journal::load(&ui.save_dir);
        assert!(journal.was_chosen(&director, 0));
        assert!(!journal.was_chosen(&director, 1));
        journal.cursor = Some((id, None));
        assert!(journal.choose(0));
        assert!(journal.choose(1));
        journal.cursor = Some((id, None));
        ui.timeline.journal = journal;
        ui.director = director.clone();
        let frame = ui.frame();
        assert!(frame.text.iter().any(|t| t.id == "choice_mark0"));
        ui.settings.mark_choices = false;
        assert!(
            !ui.frame()
                .text
                .iter()
                .any(|t| t.id.starts_with("choice_mark"))
        );
        ui.perform(Action::Open(View::Timeline));
        let e = &ui.timeline.explore;
        assert_eq!(e.total.tried, 2);
        assert_eq!(e.counts[MAP.route_ids[fork]].tried, 2);
        assert_eq!(e.total.scenes, MAP.nodes.len());
        assert_eq!(
            e.total.scenes,
            e.counts.iter().map(|p| p.scenes).sum::<usize>()
        );
        assert_eq!(e.total.seen, ui.timeline.bookmarks.len());
        ui.timeline_control(Control::Unfinished);
        assert!(!ui.timeline.explore.results.iter().any(|r| r.node == fork));

        // Simulate the pre-upgrade format: no new field on the parent, just a child exit.
        let j = &mut ui.timeline.journal;
        j.cursor = Some((id, Some(0)));
        j.scene(&MAP.nodes[MAP.start].entry_message, &director.snapshot());
        let path = ui.save_dir.join("timeline").join(format!("{id:016x}.json"));
        let mut old: serde_json::Value = crate::settings::read_json(&path).unwrap().unwrap();
        old.as_object_mut().unwrap().remove("chosen");
        crate::settings::write_json(&path, &old).unwrap();
        let journal = Journal::load(&ui.save_dir);
        assert!(journal.was_chosen(&director, 0));
        assert!(!journal.was_chosen(&director, 1));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn filters_and_masks_cover_search_cards_library_and_detail_links() {
        let (mut ui, dir) = temporary_ui("explore-search");
        ui.perform(Action::Open(View::Timeline));
        let before = ui.director.snapshot();
        let fork = MAP.menus["chapter1.02390"][0];
        assert!(ui.timeline.hidden(fork));
        ui.timeline_control(Control::Shield);
        assert!(!ui.timeline.hidden(fork));
        ui.timeline_control(Control::Search);
        ui.timeline.tick_toolbar(240, true);
        assert!(ui.text_search_active() && ui.text_search_rect() == Some(SEARCH));
        ui.search_preedit("选择".into());
        assert!(ui.timeline.explore.query.is_empty());
        ui.type_search_query(&MAP.nodes[fork].id);
        assert_eq!(ui.timeline.explore.results.len(), 1);
        ui.timeline_key(&Key::Named(NamedKey::Enter));
        assert!(!ui.text_search_active());
        assert_eq!(ui.timeline.selected, Some(fork));
        assert!(ui.timeline.details);
        ui.timeline_control(Control::Favorite);
        ui.timeline_control(Control::Shield);
        assert!(ui.timeline.explore.results.is_empty());
        let f = ui.frame();
        assert!(
            f.text
                .iter()
                .any(|t| t.id == "tl-detail-title" && t.value == "未探索场景")
        );
        assert!(
            !f.text
                .iter()
                .any(|t| t.id.starts_with("tl-answer-") || t.id.starts_with("tl-detail-link"))
        );
        assert!(!f.quads.iter().any(|q| q.thumbnail));
        assert!(ui.timeline.entry.confirmed().is_none());
        assert_eq!(ui.director.snapshot(), before);
        ui.timeline_control(Control::ClearSearch);
        ui.timeline_control(Control::Unfinished);
        assert!(!ui.timeline.explore.results.is_empty());
        ui.timeline_control(Control::Result(0));
        assert!(ui.timeline.hidden(ui.timeline.selected.unwrap()));
        ui.timeline_control(Control::Library);
        let frame = ui.frame();
        assert!(!frame.quads.iter().any(|q| q.thumbnail));
        assert!(!ui.resume_path().exists());
        drop(ui);
        let mut ui = Ui::new(dir.clone()).unwrap();
        ui.perform(Action::Open(View::Timeline));
        assert!(ui.timeline.explore.shield);
        ui.timeline_control(Control::Favorites);
        assert_eq!(ui.timeline.explore.results[0].node, fork);
        ui.timeline_control(Control::Shield);
        ui.timeline_control(Control::Result(0));
        ui.timeline_control(Control::Favorite);
        assert!(ui.timeline.explore.results.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn starred_dialogue_resumes_exact_line_after_restart_without_overwriting_manual_save() {
        let (mut ui, dir) = temporary_ui("explore-line");
        ui.perform(Action::Jump("hill.00640".into()));
        let line = ui.director.snapshot();
        ui.perform(Action::Advance);
        while let Gate::Time { until_ms, .. } = ui.director.gate {
            let cues = ui.director.tick(until_ms - ui.director.now_ms);
            ui.apply_cues(cues);
        }
        ui.perform(Action::Save(1));
        let slot = std::fs::read(ui.slot(1)).unwrap();
        let later = ui.engine.node().id.clone();
        assert_ne!(later, "hill.00640");
        ui.perform(Action::Open(View::History));
        ui.perform(Action::FavoriteLine(0));
        assert!(ui.timeline.favorite_line("hill.00640"));
        ui.perform(Action::Timeline(Control::Favorites));
        assert_eq!(ui.view, View::Timeline);
        assert_eq!(ui.timeline.explore.results.len(), 1);
        assert_eq!(ui.engine.node().id, later);
        drop(ui);
        let mut ui = Ui::new(dir.clone()).unwrap();
        ui.perform(Action::Open(View::Timeline));
        ui.timeline_control(Control::Favorites);
        assert!(ui.timeline.hidden(ui.timeline.explore.results[0].node));
        ui.timeline_control(Control::Search);
        ui.type_search_query(&ui.engine.node_by_id("hill.00640").unwrap().text.clone());
        assert_eq!(ui.timeline.explore.results.len(), 1);
        ui.timeline_control(Control::Result(0));
        let frame = ui.frame();
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "tl-read" && t.value == "从这句继续")
        );
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.id == "tl-detail-title" && t.value == "收藏台词")
        );
        assert!(frame.text.iter().any(|t| t.id == "tl-line-preview"));
        ui.timeline_key(&Key::Named(NamedKey::Enter));
        assert_eq!(ui.view, View::Play);
        assert_eq!(ui.engine.node().id, "hill.00640");
        assert_eq!(ui.director.snapshot().state.message, line.state.message);
        assert_eq!(ui.director.snapshot().now_ms, line.now_ms);
        assert_eq!(ui.director.gate, line.gate);
        assert_eq!(std::fs::read(ui.slot(1)).unwrap(), slot);
        assert_eq!(
            persistence::read_snapshot(&ui.resume_path())
                .unwrap()
                .node_id,
            "hill.00640"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
