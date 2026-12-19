use super::*;
use clannad_remake::accessibility::navigation::{Direction, Node};

impl Timeline {
    pub(in crate::ui) fn accessible_details_open(&self) -> bool {
        self.details
    }

    pub(in crate::ui) fn accessible_graph_focus(&mut self, index: usize) {
        if index < MAP.nodes.len() {
            self.selected = Some(index);
            self.last_click = None;
            self.accessible_reveal_scene(index);
        }
    }

    pub(in crate::ui) fn accessible_graph_target(
        &self,
        button: &Button,
    ) -> Option<crate::ui::accessibility::Target> {
        if button.semantic.is_some() {
            return None;
        }
        let Action::Timeline(control) = &button.action else {
            return None;
        };
        let (index, suffix) = match control {
            Control::Pick(i) => (*i, String::new()),
            Control::Focus(i) => (*i, "/focus".into()),
            Control::Passage(i) => (*i, "/passage".into()),
            Control::Fold(i) => (*i, "/fold".into()),
            Control::Answer(i, answer) => (*i, format!("/answer/{answer}")),
            _ => return None,
        };
        let scene = MAP.nodes.get(index)?;
        let title = if self.hidden(index) {
            "未探索场景"
        } else {
            &scene.accessible_title
        };
        let name = match control {
            Control::Fold(_) => format!(
                "{title}，{}",
                if self.folded.contains(&index) {
                    "展开分支"
                } else {
                    "折叠分支"
                }
            ),
            Control::Answer(_, row) => {
                let row = MAP.points[index].rows.get(*row)?;
                if self.hidden(index) {
                    "未探索选项".into()
                } else {
                    scene.options.get(row.option)?.text.clone()
                }
            }
            Control::Focus(_) => MAP.routes[MAP.route_ids[index]].name.clone(),
            _ => {
                let route = &MAP.routes[MAP.route_ids[index]].name;
                [
                    (!title.contains(&scene.date)).then_some(scene.date.as_str()),
                    (!title.contains(route)).then_some(route.as_str()),
                    Some(title),
                ]
                .into_iter()
                .flatten()
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join("，")
            }
        };
        Some(crate::ui::accessibility::Target {
            id: format!("timeline/graph/{index}{suffix}"),
            name,
            rect: button.rect,
            action: Action::Timeline(if suffix.is_empty() {
                Control::AccessibleDetails(index)
            } else {
                control.clone()
            }),
        })
    }

    pub(in crate::ui) fn accessible_region_at(&self, x: f32, y: f32) -> u8 {
        let (x, _) = self.local((x, y));
        ((x / self.right().max(1.) * 3.).floor() as i32).clamp(0, 2) as u8
    }

    pub(in crate::ui) fn accessible_list_focus(&self) -> Option<String> {
        if !self.directory {
            return None;
        }
        if self.explore.listing() {
            let last = self.explore.results.len().checked_sub(1)?;
            Some(format!(
                "timeline/result/{}",
                self.explore.highlight.unwrap_or(0).min(last)
            ))
        } else {
            Some("timeline/tree".into())
        }
    }
    pub(in crate::ui) fn accessible_reveal_list_focus(&mut self) -> Option<String> {
        let id = self.accessible_list_focus()?;
        if let Some(index) = id
            .strip_prefix("timeline/result/")
            .and_then(|value| value.parse().ok())
        {
            self.focus_result(index)?;
        }
        Some(id)
    }
    fn accessible_rebuild(&mut self) {
        let revision = (self.explore.shield, self.bookmarks.len());
        if self.accessible_revision == Some(revision) {
            return;
        }
        self.accessible_revision = Some(revision);
        // A scene has exactly one directory parent; graph merges remain links.
        let mut nodes = vec![];
        for (chapter, after) in [("学园篇", false), ("After Story", true)] {
            let book = format!("book/{after}");
            nodes.push(Node {
                id: book.clone(),
                parent: None,
                name: chapter.into(),
                has_children: true,
            });
            for &route in &MAP.directory[usize::from(after)] {
                let rid = format!("route/{route}");
                let scenes: Vec<_> = MAP
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| MAP.route_ids[*i] == route)
                    .collect();
                if scenes.is_empty() {
                    continue;
                }
                nodes.push(Node {
                    id: rid.clone(),
                    parent: Some(book.clone()),
                    name: MAP.routes[route].name.clone(),
                    has_children: true,
                });
                let mut dates: Vec<&String> = vec![];
                for (_, scene) in &scenes {
                    if !dates.contains(&&scene.date) {
                        dates.push(&scene.date);
                    }
                }
                for (date_index, date) in dates.iter().enumerate() {
                    let did = format!("date/{route}/{date_index}");
                    nodes.push(Node {
                        id: did.clone(),
                        parent: Some(rid.clone()),
                        name: (*date).clone(),
                        has_children: true,
                    });
                    for &(index, scene) in &scenes {
                        if &scene.date != *date {
                            continue;
                        }
                        let name = if self.hidden(index) {
                            "未探索场景".into()
                        } else if scene.accessible_title.is_empty() {
                            "场景".into()
                        } else {
                            scene.accessible_title.clone()
                        };
                        nodes.push(Node {
                            id: format!("scene/{index}"),
                            parent: Some(did.clone()),
                            name,
                            has_children: false,
                        });
                    }
                }
            }
        }
        self.accessible_tree.nodes = nodes;
        if self.accessible_tree.focus.is_none() {
            self.accessible_reveal_scene(self.current);
            if self.accessible_tree.focus.is_none() {
                self.accessible_tree.navigate(Direction::First);
            }
        }
    }
    pub(super) fn accessible_scene(&self) -> Option<usize> {
        self.accessible_tree
            .focus
            .as_deref()?
            .strip_prefix("scene/")?
            .parse()
            .ok()
    }
    pub(super) fn accessible_sync(&mut self) {
        if let Some(index) = self.accessible_scene() {
            self.focus(index);
            self.last_click = None;
        }
        self.accessible_scroll_to_focus();
    }
    pub(super) fn accessible_reveal_scene(&mut self, index: usize) {
        if self.accessible_tree.nodes.is_empty() {
            self.accessible_rebuild();
        }
        self.accessible_tree.reveal(&format!("scene/{index}"));
        self.accessible_scroll_to_focus();
    }
    fn accessible_scroll_to_focus(&mut self) {
        let visible = self.accessible_tree.visible();
        if let Some(at) = visible.iter().position(|&i| {
            Some(&self.accessible_tree.nodes[i].id) == self.accessible_tree.focus.as_ref()
        }) {
            let capacity = ((self.bottom() - 119.) / 34.).max(1.) as usize;
            self.accessible_scroll = self
                .accessible_scroll
                .clamp(at.saturating_sub(capacity - 1), at);
        }
    }
    pub(super) fn accessible_name(&self) -> String {
        let t = &self.accessible_tree;
        let Some(n) = t.current() else {
            return "剧情目录，树视图".into();
        };
        let state = if n.has_children {
            if t.expanded.contains(&n.id) {
                "，已展开"
            } else {
                "，已折叠"
            }
        } else {
            ""
        };
        format!("{}，第{}级{state}", n.name, t.level(&n.id))
    }
    pub(super) fn draw_accessible_tree(&mut self, frame: &mut Frame, buttons: &mut Vec<Button>) {
        if !self.directory {
            return;
        }
        self.accessible_rebuild();
        let w = self.left();
        let bottom = self.bottom();
        frame.rect([0., 64., w, bottom - 64.], [0.12, 0.15, 0.20, 1.]);
        frame.text(
            "timeline/tree/title",
            DIRECTORY_TITLE,
            [12., 76., w - 24., 30.],
            19.,
            [244, 239, 231, 255],
        );
        let area = [0., 110., w, bottom - 110.];
        buttons.push(Button::named(
            "timeline/tree",
            self.accessible_name(),
            area,
            Action::Timeline(Control::AccessibleTree),
        ));
        let t = &self.accessible_tree;
        for (row, &index) in t.visible().iter().skip(self.accessible_scroll).enumerate() {
            let node = &t.nodes[index];
            let y = 112. + row as f32 * 34.;
            if y + 34. > bottom {
                break;
            }
            let rect = [2., y, w - 4., 34.];
            if t.focus.as_ref() == Some(&node.id) {
                frame.rect(rect, [0.28, 0.37, 0.48, 1.]);
            }
            let left = 8. + (t.level(&node.id) - 1) as f32 * 14.;
            let marker = if node.has_children {
                if t.expanded.contains(&node.id) {
                    "−"
                } else {
                    "+"
                }
            } else {
                " "
            };
            frame.text(
                format!("timeline/tree/{}", node.id),
                format!("{marker} {}", node.name),
                [left, y + 4., w - left - 8., 30.],
                14.,
                [244, 239, 231, 255],
            );
            frame.text.last_mut().unwrap().clip = Some(area);
            let c = if let Some(id) = node.id.strip_prefix("scene/").and_then(|v| v.parse().ok()) {
                Control::AccessibleDetails(id)
            } else {
                Control::AccessibleNode(node.id.clone())
            };
            // One keyboard stop for the tree; row hit areas are for exploration.
            buttons.push(Button::new(rect, Action::Timeline(c)));
        }
    }
}
impl Ui {
    pub(in crate::ui) fn accessibility_timeline_result_move(
        &mut self,
        index: usize,
        key: &Key,
    ) -> Option<String> {
        let last = self.timeline.explore.results.len().checked_sub(1)?;
        if matches!(key, Key::Named(NamedKey::ArrowUp)) && index == 0
            || matches!(key, Key::Named(NamedKey::ArrowDown)) && index == last
        {
            return None;
        }
        let next = match key {
            Key::Named(NamedKey::ArrowUp) => index.saturating_sub(1),
            Key::Named(NamedKey::ArrowDown) => index.saturating_add(1).min(last),
            Key::Named(NamedKey::Home) => 0,
            Key::Named(NamedKey::End) => last,
            _ => return None,
        };
        self.timeline.focus_result(next)?;
        if next != index {
            self.accessibility_feedback(2);
        }
        Some(format!("timeline/result/{next}"))
    }
    pub(in crate::ui) fn accessibility_timeline_key(&mut self, key: &Key) -> Option<Signal> {
        let direction = match key {
            Key::Named(NamedKey::ArrowUp) => Direction::Up,
            Key::Named(NamedKey::ArrowDown) => Direction::Down,
            Key::Named(NamedKey::ArrowLeft) => Direction::Left,
            Key::Named(NamedKey::ArrowRight) => Direction::Right,
            Key::Named(NamedKey::Home) => Direction::First,
            Key::Named(NamedKey::End) => Direction::Last,
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                self.accessibility_feedback(0);
                if let Some(index) = self.timeline.accessible_scene() {
                    self.timeline_control(Control::AccessibleDetails(index));
                    self.accessibility_focus("timeline/details/text/tl-detail-meta");
                } else {
                    self.timeline.accessible_tree.toggle();
                    self.accessibility_refresh();
                    self.accessibility_select("timeline/tree".into(), true);
                }
                return Some(Signal::None);
            }
            _ => return None,
        };
        let before_focus = self.timeline.accessible_tree.focus.clone();
        let before_name = self.timeline.accessible_name();
        self.timeline.accessible_tree.navigate(direction);
        if self.timeline.accessible_tree.focus == before_focus
            && matches!(direction, Direction::Up | Direction::Down)
        {
            // The tree is a composite stop inside the left region. At its
            // edge, return to adjacent controls so the toolbar stays reachable
            // through the same gestures as every other item in this region.
            self.accessibility_move_in_timeline_region(if direction == Direction::Up {
                -1
            } else {
                1
            });
            return Some(Signal::None);
        }
        self.timeline.accessible_sync();
        if before_focus != self.timeline.accessible_tree.focus {
            self.accessibility_feedback(2);
        } else if before_name != self.timeline.accessible_name() {
            self.accessibility_feedback(0);
        } else if matches!(direction, Direction::Left | Direction::Right) {
            self.accessibility_feedback(1);
        }
        self.accessibility_refresh();
        self.accessibility_select("timeline/tree".into(), true);
        Some(Signal::None)
    }
}

#[cfg(all(test, feature = "accessibility"))]
mod tests {
    #[test]
    fn accessibility_all_scene_details_expose_every_drawn_field_and_link_page() {
        let (mut ui, path) = super::super::super::tests::temporary_ui("a11y-all-scene-details");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Timeline));
        ui.frame();
        let before = ui.director.snapshot();
        let words = |value: &str| {
            value
                .trim_end_matches(['…', '.', ' '])
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .collect::<String>()
        };
        let mut drawers = 0usize;
        for shield in [true, false] {
            ui.timeline.explore.shield = shield;
            for index in 0..MAP.nodes.len() {
                let pins = std::iter::once(None).chain(
                    (0..if shield {
                        0
                    } else {
                        MAP.points[index].rows.len()
                    })
                        .map(|row| Some((index, row))),
                );
                for pin in pins {
                    ui.timeline.selected = Some(index);
                    ui.timeline.details = true;
                    ui.timeline.pinned = pin;
                    ui.timeline.explore.line = None;
                    ui.timeline.detail_page = 0;
                    let mut page = 0;
                    loop {
                        ui.timeline.detail_page = page;
                        let frame = ui.frame();
                        let pages = frame
                            .text
                            .iter()
                            .find(|text| text.id == "tl-detail-page")
                            .and_then(|text| text.value.split('/').nth(1))
                            .and_then(|value| value.trim().parse::<usize>().ok())
                            .unwrap_or(1);
                        let mut fields = 0;
                        for text in frame.text.iter().filter(|text| {
                            text.color[3] > 0
                                && (text.id.starts_with("tl-detail-")
                                    || matches!(
                                        text.id.as_str(),
                                        "tl-read"
                                            | "tl-favorite"
                                            | "tl-hidden-detail"
                                            | "tl-line-preview"
                                            | "tl-scene-preview"
                                    ))
                        }) {
                            let value = words(&text.value);
                            if value.is_empty() {
                                continue;
                            }
                            fields += 1;
                            let center = (
                                text.rect[0] + text.rect[2] * 0.5,
                                text.rect[1] + text.rect[3] * 0.5,
                            );
                            assert!(
                                ui.accessibility.targets().iter().any(|target| (target
                                    .id
                                    .starts_with("timeline/details/")
                                    || target.id.starts_with("tl-detail-"))
                                    && super::super::contains(target.rect, center)
                                    && words(&target.name).contains(&value)),
                                "scene {index}, spoiler={shield}, pin={pin:?}, page={page}: visible detail missing {} {:?}",
                                text.id,
                                text.value
                            );
                        }
                        assert!(
                            fields >= 2,
                            "scene {index} did not expose its title and metadata"
                        );
                        drawers += 1;
                        page += 1;
                        if page >= pages {
                            break;
                        }
                    }
                }
            }
        }
        assert_eq!(
            ui.director.snapshot(),
            before,
            "reading details changed the story"
        );
        println!(
            "Audited {drawers} detail drawers, including every scene, spoiler state, pinned option and link page"
        );
        std::fs::remove_dir_all(path).ok();
    }

    use super::*;
    #[test]
    fn accessibility_tree_has_one_parent_per_scene_and_browsing_never_loads_story() {
        let (mut ui, path) = super::super::super::tests::temporary_ui("a11y-timeline-tree");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        ui.perform(Action::Open(View::Timeline));
        let before = ui.director.snapshot();
        ui.frame();
        let s = &mut ui.timeline;
        let scenes: Vec<_> = s
            .accessible_tree
            .nodes
            .iter()
            .filter(|n| n.id.starts_with("scene/"))
            .collect();
        let unique: HashSet<_> = scenes.iter().map(|n| &n.id).collect();
        assert_eq!(unique.len(), scenes.len());
        assert_eq!(
            scenes.len(),
            MAP.nodes.len(),
            "every graph scene must appear in the tree"
        );
        assert!(!scenes.is_empty());
        for node in scenes.iter().take(100) {
            assert_eq!(s.accessible_tree.level(&node.id), 4);
        }
        s.accessible_tree.navigate(Direction::First);
        for _ in 0..8 {
            s.accessible_tree.navigate(Direction::Right);
            s.accessible_sync();
        }
        assert!(s.entry.confirmed().is_none());
        assert_eq!(ui.director.snapshot(), before);
        let index = ui.timeline.current;
        ui.timeline_control(Control::AccessibleDetails(index));
        assert!(ui.timeline.details);
        assert!(ui.timeline.entry.confirmed().is_none());
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
}
