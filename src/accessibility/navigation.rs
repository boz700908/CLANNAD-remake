//! Windows-style visible-tree navigation. Scene graph edges are references,
//! never recursive tree children, so a merge cannot create duplicate subtrees.
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub parent: Option<String>,
    pub name: String,
    pub has_children: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
}
#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub expanded: HashSet<String>,
    pub focus: Option<String>,
}
impl Tree {
    pub fn visible(&self) -> Vec<usize> {
        let by_id: std::collections::HashMap<_, _> =
            self.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let mut parent = n.parent.as_deref();
                let mut visited = HashSet::new();
                while let Some(id) = parent {
                    if !visited.insert(id) || !self.expanded.contains(id) {
                        return None;
                    }
                    parent = by_id.get(id)?.parent.as_deref();
                }
                Some(i)
            })
            .collect()
    }
    pub fn current(&self) -> Option<&Node> {
        self.nodes
            .iter()
            .find(|n| Some(&n.id) == self.focus.as_ref())
    }
    pub fn level(&self, id: &str) -> usize {
        let mut level = 1;
        let mut node = self.nodes.iter().find(|n| n.id == id);
        let mut visited = HashSet::new();
        while let Some(parent) = node.and_then(|n| n.parent.as_deref()) {
            if !visited.insert(parent) {
                break;
            }
            level += 1;
            node = self.nodes.iter().find(|n| n.id == parent);
        }
        level
    }
    pub fn reveal(&mut self, id: &str) -> bool {
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        let mut parent = node.parent.clone();
        let mut visited = HashSet::new();
        while let Some(p) = parent {
            if !visited.insert(p.clone()) {
                return false;
            }
            self.expanded.insert(p.clone());
            parent = self
                .nodes
                .iter()
                .find(|n| n.id == p)
                .and_then(|n| n.parent.clone());
        }
        self.focus = Some(id.into());
        true
    }
    pub fn navigate(&mut self, direction: Direction) {
        let visible = self.visible();
        if visible.is_empty() {
            self.focus = None;
            return;
        }
        let at = visible
            .iter()
            .position(|&i| Some(&self.nodes[i].id) == self.focus.as_ref());
        let Some(at) = at else {
            self.focus = Some(self.nodes[visible[0]].id.clone());
            return;
        };
        let n = self.nodes[visible[at]].clone();
        match direction {
            Direction::Up => {
                self.focus = Some(self.nodes[visible[at.saturating_sub(1)]].id.clone())
            }
            Direction::Down => {
                self.focus = Some(
                    self.nodes[visible[(at + 1).min(visible.len() - 1)]]
                        .id
                        .clone(),
                )
            }
            Direction::First => self.focus = Some(self.nodes[visible[0]].id.clone()),
            Direction::Last => self.focus = Some(self.nodes[*visible.last().unwrap()].id.clone()),
            Direction::Right if n.has_children => {
                if !self.expanded.insert(n.id.clone()) {
                    if let Some(child) =
                        self.nodes.iter().find(|c| c.parent.as_ref() == Some(&n.id))
                    {
                        self.focus = Some(child.id.clone());
                    }
                }
            }
            Direction::Left => {
                if !self.expanded.remove(&n.id) {
                    if let Some(parent) = n.parent {
                        self.focus = Some(parent);
                    }
                }
            }
            _ => {}
        }
    }
    pub fn toggle(&mut self) {
        if let Some(node) = self.current().filter(|n| n.has_children) {
            let id = node.id.clone();
            if !self.expanded.remove(&id) {
                self.expanded.insert(id);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn tree() -> Tree {
        Tree {
            nodes: vec![
                Node {
                    id: "book".into(),
                    parent: None,
                    name: "学园篇".into(),
                    has_children: true,
                },
                Node {
                    id: "route".into(),
                    parent: Some("book".into()),
                    name: "共通线".into(),
                    has_children: true,
                },
                Node {
                    id: "scene".into(),
                    parent: Some("route".into()),
                    name: "坡道".into(),
                    has_children: false,
                },
                Node {
                    id: "after".into(),
                    parent: None,
                    name: "After Story".into(),
                    has_children: false,
                },
            ],
            focus: Some("book".into()),
            ..Default::default()
        }
    }
    #[test]
    fn right_expands_then_enters_left_collapses_then_goes_parent() {
        let mut t = tree();
        t.navigate(Direction::Right);
        assert_eq!(t.focus.as_deref(), Some("book"));
        t.navigate(Direction::Right);
        assert_eq!(t.focus.as_deref(), Some("route"));
        t.navigate(Direction::Right);
        t.navigate(Direction::Left);
        assert_eq!(t.focus.as_deref(), Some("route"));
        t.navigate(Direction::Left);
        assert_eq!(t.focus.as_deref(), Some("book"));
    }
    #[test]
    fn visible_navigation_stops_at_boundaries_and_reveal_expands_ancestors() {
        let mut t = tree();
        t.navigate(Direction::Down);
        assert_eq!(t.focus.as_deref(), Some("after"));
        t.navigate(Direction::Down);
        assert_eq!(t.focus.as_deref(), Some("after"));
        assert!(t.reveal("scene"));
        assert_eq!(t.visible().len(), 4);
        assert_eq!(t.level("scene"), 3);
        t.navigate(Direction::Left);
        assert_eq!(t.focus.as_deref(), Some("route"));
        t.navigate(Direction::Left);
        assert_eq!(t.visible().len(), 3);
    }
}
