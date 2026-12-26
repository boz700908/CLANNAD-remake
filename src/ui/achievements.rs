mod layout;
mod records;
pub(super) use layout::icon;

use super::*;
use clannad_remake::profile::Progress;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry},
    fs::{self, OpenOptions},
    path::Path,
    sync::LazyLock,
    time::Duration,
};
use winit::keyboard::{Key, NamedKey};

const COMPLETION: u8 = 2;
const FIRST_LIGHT: u8 = 14;
const ALL_LIGHTS: u8 = 15;
const NOTICE_ENTER_MS: u64 = 320;
const NOTICE_HOLD_MS: u64 = 2_000;
const NOTICE_EXIT_MS: u64 = 320;
const VISIBLE_ROWS: usize = 6;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    School,
    After,
    Lights,
    Special,
}

const CATEGORIES: [(Option<Category>, &str); 5] = [
    (None, "全部"),
    (Some(Category::School), "学园篇"),
    (Some(Category::After), "After Story"),
    (Some(Category::Lights), "光玉"),
    (Some(Category::Special), "特别记录"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Unlocked,
    Locked,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Overlay {
    Light,
    Gamebook(String),
    Portrait(String),
}

#[derive(Deserialize)]
struct Definition {
    id: u8,
    category: Category,
    title: String,
    person: String,
    #[serde(default)]
    icon: String,
    image: Option<String>,
    anchor: Option<f32>,
    // Normalized focal point and scale of the list crop, on the portrait if present.
    thumbnail: Option<[f32; 3]>,
    overlay: Option<Overlay>,
    description: String,
    condition: String,
    target: Option<usize>,
    flag: Option<String>,
    hint: Option<String>,
}

static CATALOG: LazyLock<Vec<Definition>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/ui/achievements/catalog.json"))
        .expect("reviewed achievement catalog")
});

type Unlocks = BTreeMap<u8, Option<i64>>;

#[derive(Default, Deserialize, Serialize)]
struct Records {
    unlocked: Unlocks,
}

pub(super) struct State {
    path: PathBuf,
    records: Records,
    repair: bool,
    pending: Unlocks,
    retry_at: Option<Instant>,
    notices: VecDeque<u8>,
    notice_ms: u64,
    browser: Browser,
}

#[derive(Default)]
struct Browser {
    category: Option<Category>,
    filter: Filter,
    recent: bool,
    selected: Option<u8>,
    top: usize,
    revealed: BTreeSet<u8>,
    memory: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Category(Option<Category>),
    Filter(Filter),
    Sort,
    Pick(u8),
    Reveal,
    Memory,
    ClearFilters,
}

impl State {
    pub(super) fn load(dir: &Path, progress: &Progress) -> Self {
        let path = dir.join("achievements.json");
        let (records, damaged) = Records::read(&path).unwrap_or_else(|error| {
            eprintln!("无法读取成就记录：{error}");
            (Records::default(), None)
        });
        let mut state = Self {
            path,
            records,
            repair: damaged.is_some(),
            pending: BTreeMap::new(),
            retry_at: None,
            notices: VecDeque::new(),
            notice_ms: 0,
            browser: Browser::default(),
        };
        state.observe_progress(progress, false);
        state.complete_collection(false);
        state.refocus(None);
        state
    }

    pub(super) fn queue(&mut self, id: u8, announce: bool) {
        if CATALOG.iter().any(|item| item.id == id) && !self.is_unlocked(id) {
            self.pending
                .entry(id)
                .or_insert_with(|| announce.then(|| chrono::Utc::now().timestamp_millis()));
        }
    }

    pub(super) fn observe_progress(&mut self, progress: &Progress, announce: bool) {
        let lights = progress.flags.get("@光").copied().unwrap_or(0);
        let true_end = progress.flags.get("@トゥルーエンドを見た") == Some(&1);
        for item in &*CATALOG {
            if item
                .flag
                .as_ref()
                .is_some_and(|flag| progress.flags.get(flag) == Some(&1))
                || item.id == FIRST_LIGHT
                    && (lights > 0 || progress.flags.get("@風子のために光を使った") == Some(&1))
                || item.id == ALL_LIGHTS && (lights >= 13 || true_end)
            {
                self.queue(item.id, announce);
            }
        }
    }

    fn is_unlocked(&self, id: u8) -> bool {
        self.records.unlocked.contains_key(&id)
    }

    fn count(&self) -> usize {
        CATALOG
            .iter()
            .filter(|item| self.is_unlocked(item.id))
            .count()
    }

    fn complete_collection(&mut self, announce: bool) {
        if CATALOG.iter().all(|item| {
            item.id == COMPLETION
                || self.is_unlocked(item.id)
                || self.pending.contains_key(&item.id)
        }) {
            self.queue(COMPLETION, announce);
        }
    }

    fn flush(&mut self) -> anyhow::Result<()> {
        let parent = self.path.parent().expect("achievement save directory");
        fs::create_dir_all(parent)?;
        // Keep unlocks monotonic if two game instances use the same profile.
        // Single instance, no advisory file locking on Horizon.
        #[cfg(not(target_os = "horizon"))]
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        #[cfg(not(target_os = "horizon"))]
        try_lock_records(&lock)?;
        // Another instance may have written or repaired the file since load().
        let (mut previous, damaged) = Records::read(&self.path)?;
        if damaged.is_some() {
            for (&id, &date) in &self.records.unlocked {
                previous.unlocked.entry(id).or_insert(date);
            }
        }
        self.records = previous;
        self.complete_collection(self.pending.values().any(Option::is_some));

        let mut records = Records {
            unlocked: self.records.unlocked.clone(),
        };
        let mut added = Vec::new();
        for (&id, &date) in &self.pending {
            if let Entry::Vacant(entry) = records.unlocked.entry(id) {
                entry.insert(date);
                added.push((id, date));
            }
        }
        if !added.is_empty() || damaged.is_some() {
            records.write(&self.path, damaged.as_deref())?;
        }
        self.records = records;
        self.repair = false;
        self.pending.clear();
        // Show the completion notice after the last individual achievement.
        added.sort_by_key(|&(id, _)| id == COMPLETION);
        self.notices
            .extend(added.into_iter().filter_map(|(id, date)| date.map(|_| id)));
        Ok(())
    }

    pub(super) fn tick_notice(&mut self, elapsed: u64, animate: bool) {
        if self.notices.is_empty() {
            return;
        }
        let duration = NOTICE_HOLD_MS
            + if animate {
                NOTICE_ENTER_MS + NOTICE_EXIT_MS
            } else {
                0
            };
        self.notice_ms = self.notice_ms.saturating_add(elapsed);
        if self.notice_ms >= duration {
            self.notices.pop_front();
            self.notice_ms = 0;
        }
    }

    fn visible_notice(&self) -> Option<&'static Definition> {
        let &id = self.notices.front()?;
        CATALOG.iter().find(|item| item.id == id)
    }

    pub(super) fn close_memory(&mut self) -> bool {
        std::mem::take(&mut self.browser.memory)
    }

    fn category_items(&self) -> impl Iterator<Item = &'static Definition> + '_ {
        CATALOG.iter().filter(|item| {
            self.browser
                .category
                .is_none_or(|category| item.category == category)
        })
    }

    fn visible(&self) -> Vec<&'static Definition> {
        let mut rows: Vec<_> = self
            .category_items()
            .filter(|item| match self.browser.filter {
                Filter::All => true,
                Filter::Unlocked => self.is_unlocked(item.id),
                Filter::Locked => !self.is_unlocked(item.id),
            })
            .collect();
        if self.browser.recent {
            rows.sort_by_key(|item| {
                std::cmp::Reverse((
                    self.is_unlocked(item.id),
                    self.records.unlocked.get(&item.id).copied().flatten(),
                ))
            });
        }
        rows
    }

    fn secret(&self, item: &Definition) -> bool {
        item.hint.is_some()
            && !self.is_unlocked(item.id)
            && !self.browser.revealed.contains(&item.id)
    }

    fn refocus(&mut self, id: Option<u8>) {
        let rows = self.visible();
        let position = id
            .and_then(|id| rows.iter().position(|item| item.id == id))
            .unwrap_or(0);
        self.browser.selected = rows.get(position).map(|item| item.id);
        let top = self
            .browser
            .top
            .min(rows.len().saturating_sub(VISIBLE_ROWS));
        self.browser.top = top
            .min(position)
            .max(position.saturating_sub(VISIBLE_ROWS - 1));
    }

    fn browse(&mut self, step: isize) {
        let rows = self.visible();
        let at = rows
            .iter()
            .position(|item| Some(item.id) == self.browser.selected)
            .unwrap_or(0);
        let at = at
            .saturating_add_signed(step)
            .min(rows.len().saturating_sub(1));
        self.refocus(rows.get(at).map(|item| item.id));
    }

    fn selected(&self) -> Option<&'static Definition> {
        CATALOG
            .iter()
            .find(|item| Some(item.id) == self.browser.selected)
    }
}

impl Ui {
    pub(super) fn accessibility_achievement_targets(&self) -> Vec<accessibility::Target> {
        let s = &self.achievements;
        if s.browser.memory {
            return vec![];
        }
        let mut targets: Vec<_> = s
            .visible()
            .iter()
            .enumerate()
            .map(|(position, item)| accessibility::Target {
                id: format!("achievement/{}", item.id),
                name: format!(
                    "{}，{}",
                    if s.secret(item) {
                        "隐藏成就"
                    } else {
                        &item.title
                    },
                    if s.is_unlocked(item.id) {
                        "已解锁"
                    } else {
                        "未解锁"
                    }
                ),
                rect: [
                    layout::LIST[0],
                    layout::LIST[1] + (position as f32 - s.browser.top as f32) * layout::ROW,
                    layout::LIST[2] - 12.,
                    layout::ROW,
                ],
                action: Action::Achievement(Control::Pick(item.id)),
            })
            .collect();
        if s.selected().is_some() {
            targets.push(accessibility::Target {
                id: "achievement/details".into(),
                name: String::new(),
                rect: [900., 337., 350., 275.],
                action: Action::Ignore,
            });
        }
        targets
    }
    pub(super) fn accessibility_achievement_reveal(&mut self, id: u8) {
        let s = &mut self.achievements;
        if let Some(pos) = s.visible().iter().position(|i| i.id == id) {
            s.browser.top = s
                .browser
                .top
                .clamp(pos.saturating_sub(VISIBLE_ROWS - 1), pos);
        }
    }
    pub(super) fn save_achievements(&mut self) {
        let state = &mut self.achievements;
        let now = Instant::now();
        if (state.pending.is_empty() && !state.repair) || state.retry_at.is_some_and(|at| now < at) {
            return;
        }
        match state.flush() {
            Ok(()) => state.retry_at = None,
            Err(error) if error.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::WouldBlock) => {
                state.retry_at = Some(now + Duration::from_millis(250));
            }
            Err(error) => {
                let first = state.retry_at.is_none();
                state.retry_at = Some(now + Duration::from_secs(2));
                if first {
                    self.notify(format!("成就记录保存失败：{error}"));
                }
            }
        }
    }

    pub(super) fn achievement_control(&mut self, control: Control) {
        let state = &mut self.achievements;
        let selected = state.browser.selected;
        match control {
            Control::Category(category) => {
                state.browser.category = category;
                state.browser.top = 0;
                state.refocus(selected);
            }
            Control::Filter(filter) => {
                state.browser.filter = filter;
                state.browser.top = 0;
                state.refocus(selected);
            }
            Control::Sort => {
                state.browser.recent = !state.browser.recent;
                state.browser.top = 0;
                state.refocus(selected);
            }
            Control::Pick(id) => state.refocus(Some(id)),
            Control::Reveal => {
                if let Some(id) = selected {
                    state.browser.revealed.insert(id);
                }
            }
            Control::Memory => {
                state.browser.memory = !state.browser.memory
                    && state
                        .selected()
                        .is_some_and(|item| state.is_unlocked(item.id));
            }
            Control::ClearFilters => {
                state.browser.category = None;
                state.browser.filter = Filter::All;
                state.browser.top = 0;
                state.refocus(selected);
            }
        }
    }

    pub(super) fn achievement_key(&mut self, key: &Key) -> Option<Signal> {
        if matches!(key, Key::Named(NamedKey::Escape)) {
            return Some(self.perform(Action::Back));
        }
        let state = &mut self.achievements;
        if state.browser.memory {
            return Some(Signal::None);
        }
        let step = match key {
            Key::Named(NamedKey::ArrowUp) => -1,
            Key::Named(NamedKey::ArrowDown) => 1,
            Key::Named(NamedKey::PageUp) => -(VISIBLE_ROWS as isize),
            Key::Named(NamedKey::PageDown) => VISIBLE_ROWS as isize,
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(item) = state.selected() {
                    let control = if state.secret(item) {
                        Control::Reveal
                    } else {
                        Control::Memory
                    };
                    return Some(self.perform(Action::Achievement(control)));
                }
                return Some(Signal::None);
            }
            _ => return None,
        };
        state.browse(step);
        Some(Signal::None)
    }

    pub(super) fn achievement_wheel(&mut self, amount: f32) {
        if !self.achievements.browser.memory && contains(layout::LIST, self.cursor) {
            let state = &mut self.achievements;
            let step = amount.abs().ceil().clamp(1., 3.) as isize;
            state.browser.top = state
                .browser
                .top
                .saturating_add_signed(if amount > 0. { -step } else { step })
                .min(state.visible().len().saturating_sub(VISIBLE_ROWS));
        }
    }
}

#[cfg(not(target_os = "horizon"))]
fn try_lock_records(file: &fs::File) -> std::io::Result<()> {
    file.try_lock().map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene_texture;

    #[test]
    fn achievement_page_reopens_with_existing_unlocks_and_empty_filters() {
        let (mut ui, dir) = super::super::tests::temporary_ui("achievement-reopen");
        let save = dir.join(&ui.engine.story.id);
        fs::create_dir_all(&save).unwrap();
        ui.perform(Action::Open(View::Extras));
        for ids in [vec![1], vec![3], vec![1, 3, 255], (1..=22).collect()] {
            let records = Records {
                unlocked: ids.iter().map(|&id| (id, None)).collect(),
            };
            crate::settings::write_json(&save.join("achievements.json"), &records).unwrap();
            ui.achievements = State::load(&save, &ui.story_progress);
            ui.perform(Action::Open(View::Achievements));
            let page = ui.frame();
            assert!(
                page.quads
                    .iter()
                    .any(|q| q.thumbnail && q.texture == scene_texture(Scene::NagisaA))
            );
            assert_eq!(
                ui.achievements.count(),
                ids.iter().filter(|&&id| id != 255).count()
            );
            ui.achievement_control(Control::Filter(Filter::Unlocked));
            ui.achievement_control(Control::Sort);
            ui.achievement_control(Control::Memory);
            assert!(ui.frame().overlay_start.is_some());
            ui.perform(Action::Back);
            ui.achievement_control(Control::Filter(Filter::Locked));
            ui.achievement_control(Control::Category(Some(Category::Lights)));
            ui.achievement_control(Control::Sort);
            let filtered = ui.frame();
            if ids.len() == 22 {
                assert!(filtered.text.iter().any(|text| text.id == "ach.empty"));
                ui.achievement_control(Control::Memory);
                assert!(!ui.achievements.browser.memory);
            }
            ui.perform(Action::Back);
            assert_eq!(ui.view, View::Extras);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn achievement_covers_render_in_list_details_and_memory() {
        let (mut ui, dir) = super::super::tests::temporary_ui("achievement-covers");
        ui.perform(Action::Open(View::Extras));
        ui.perform(Action::Open(View::Achievements));
        let nagisa = scene_texture(Scene::NagisaA);
        let texture = |image: &str| match image {
            "nagisa-a" => nagisa,
            id => {
                let art = clannad_remake::assets::art(id).expect("achievement artwork");
                assert!(art.bytes.is_some(), "{id} must be bundled");
                art.texture
            }
        };
        for item in CATALOG.iter() {
            ui.achievement_control(Control::Pick(item.id));
            ui.achievement_control(Control::Reveal);
            ui.achievement_control(Control::Memory);
            assert!(!ui.achievements.browser.memory);
            let locked = ui.frame();
            assert!(
                !locked
                    .quads
                    .iter()
                    .any(|q| q.texture == texture(item.image.as_deref().unwrap()))
            );
        }

        for item in CATALOG.iter() {
            let image = item
                .image
                .as_deref()
                .expect("every achievement has a cover");
            let expected = texture(image);
            ui.achievements.records.unlocked.insert(item.id, None);
            ui.achievement_control(Control::Pick(item.id));
            let page = ui.frame();
            assert!(
                page.quads
                    .iter()
                    .any(|q| q.texture == expected && q.thumbnail)
                    && page
                        .quads
                        .iter()
                        .any(|q| q.texture == expected && !q.thumbnail),
                "{image}"
            );
            let subject = match &item.overlay {
                Some(Overlay::Portrait(id)) => texture(id),
                _ => expected,
            };
            let thumb = page
                .quads
                .iter()
                .find(|q| q.texture == subject && q.thumbnail && q.standard_art);
            let [x, y, w, h] = thumb.expect("list thumbnail").uv;
            assert!(
                w > 0. && h > 0. && x >= 0. && y >= 0. && x + w <= 1.001 && y + h <= 1.001,
                "{image}"
            );
            ui.achievement_control(Control::Memory);
            let memory = ui.frame();
            let (first, first_text) = memory.overlay_start.expect("memory overlay");
            assert!(
                memory.quads[first..].iter().any(|q| q.texture == expected),
                "{image}"
            );
            assert!(
                memory.quads[first..]
                    .iter()
                    .any(|q| q.texture == subject && !q.thumbnail)
            );
            if let Some(Overlay::Gamebook(name)) = &item.overlay {
                assert!(memory.text[first_text..].iter().any(|t| &t.value == name));
            }
            assert!(ui.achievements.close_memory());
        }
        let _ = fs::remove_dir_all(dir);
    }
}
