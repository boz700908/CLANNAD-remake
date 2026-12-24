//! Original CG album order, including the script's non-alphabetical variations.
mod layout;
use super::*;
use crate::render::scene_texture;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::LazyLock,
    time::Duration,
};
use winit::keyboard::{Key, NamedKey};

const VISIBLE: usize = 7;
type Cast = Vec<(&'static str, HashSet<&'static str>)>;
static PEOPLE: LazyLock<Cast> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/cg-gallery/people.json")).expect("CG people")
});
const INTERVAL: u64 = 4000;
const DISSOLVE: u64 = 190;
const COMPARE: Rect = [24., 649., 160., 51.];

#[derive(Deserialize)]
struct Group {
    title: &'static str,
    section: &'static str,
    frames: Vec<&'static str>,
    dark: u16,
}
struct Picture {
    texture: usize,
    size: [f32; 2],
    tile: usize,
}
struct Album {
    groups: Vec<Group>,
    pictures: HashMap<&'static str, Picture>,
    by_texture: HashMap<usize, &'static str>,
}
pub(super) fn artwork_title(id: &str) -> Option<&'static str> {
    ALBUM.groups.iter().find(|g| g.frames.contains(&id)).map(|g| g.title)
}
static ALBUM: LazyLock<Album> = LazyLock::new(|| {
    let groups: Vec<Group> =
        serde_json::from_str(include_str!("../../assets/cg-gallery/catalog.json"))
            .expect("CG catalog");
    let mut pictures = HashMap::new();
    let mut by_texture = HashMap::new();
    for (tile, &id) in groups.iter().flat_map(|g| &g.frames).enumerate() {
        let (texture, size) = match clannad_remake::assets::art(id) {
            Some(art) => (art.texture, art.size),
            None => (scene_texture(resource_scene(id)), [1672., 941.]),
        };
        pictures.insert(
            id,
            Picture {
                texture,
                size,
                tile,
            },
        );
        by_texture.insert(texture, id);
    }
    Album {
        groups,
        pictures,
        by_texture,
    }
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picker {
    Person,
    Scope,
    Version,
}

#[derive(Clone, Debug)]
pub enum Control {
    Group(usize),
    Frame(usize),
    Step(isize),
    Rotate,
    Enlarge,
    Clean,
    Open(Picker),
    Choose(Picker, bool),
    Person(Option<usize>),
    OnlyFavorites,
    Favorite,
    ResetFilters,
    Dismiss,
}

pub(super) struct State {
    group: usize,
    frame: usize,
    offset: usize,
    playing: bool,
    elapsed: u64,
    clock: u64,
    previous: Option<&'static str>,
    fade: u64,
    full: bool,
    clean: bool,
    compare_mouse: bool,
    compare_key: bool,
    last_frame: Option<usize>,
    folder: PathBuf,
    seen: HashSet<&'static str>,
    refresh: Option<std::thread::JoinHandle<HashSet<&'static str>>>,
    retry: Option<Instant>,
    show_locked: bool,
    original: bool,
    // The keyboard highlight is provisional until the player confirms.
    picker: Option<(Picker, usize)>,
    person: Option<usize>,
    only_favorites: bool,
    favorites: HashSet<&'static str>,
    favorite_dir: PathBuf,
}

impl State {
    #[cfg(target_os = "android")]
    pub(super) fn list_at(&self, point: (f32, f32)) -> bool {
        !self.full && point.0 < layout::RAIL
    }
    pub(super) fn load(dir: &Path) -> Self {
        Self {
            group: 0,
            frame: 0,
            offset: 0,
            playing: true,
            elapsed: 0,
            clock: 0,
            previous: None,
            fade: DISSOLVE,
            full: false,
            clean: false,
            compare_mouse: false,
            compare_key: false,
            last_frame: None,
            folder: dir.join("seen-cg"),
            seen: Self::read_seen(&dir.join("seen-cg")),
            refresh: None,
            retry: None,
            show_locked: false,
            original: false,
            picker: None,
            person: None,
            only_favorites: false,
            favorites: Self::read_seen(&dir.join("favorite-cg")),
            favorite_dir: dir.join("favorite-cg"),
        }
    }
    fn read_seen(folder: &Path) -> HashSet<&'static str> {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| {
                let name = file.file_name();
                ALBUM
                    .pictures
                    .get_key_value(name.to_str()?)
                    .map(|(id, _)| *id)
            })
            .collect()
    }
    fn poll_seen(&mut self) {
        if self.refresh.as_ref().is_some_and(|h| h.is_finished())
            && let Ok(seen) = self.refresh.take().unwrap().join()
        {
            let old_len = self.seen.len();
            self.seen.extend(seen);
            if self.seen.len() != old_len {
                self.calibrate();
            }
        }
    }

    fn eligible(&self, id: &str) -> bool {
        (self.show_locked || self.seen.contains(id))
            && (!self.only_favorites || self.favorites.contains(id))
    }
    fn matches(&self, id: &str) -> bool {
        self.eligible(id) && self.person.is_none_or(|i| PEOPLE[i].1.contains(id))
    }
    fn people(&self) -> Vec<(Option<usize>, usize)> {
        let mut options = vec![(
            None,
            ALBUM.pictures.keys().filter(|id| self.eligible(id)).count(),
        )];
        for (i, (_, ids)) in PEOPLE.iter().enumerate() {
            let n = ids.iter().filter(|id| self.eligible(id)).count();
            if n > 0 || self.person == Some(i) {
                options.push((Some(i), n))
            }
        }
        options
    }
    fn toggle_favorite(&mut self) -> std::io::Result<()> {
        let Some(id) = self.visible_frame_id() else {
            return Ok(());
        };
        let path = self.favorite_dir.join(id);
        if self.favorites.contains(id) {
            match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {
                    self.favorites.remove(id);
                }
            }
        } else {
            fs::create_dir_all(&self.favorite_dir)?;
            fs::File::create(path)?;
            self.favorites.insert(id);
        }
        self.playing = false;
        self.calibrate();
        Ok(())
    }
    fn frame_visible(&self, group: usize, frame: usize) -> bool {
        ALBUM
            .groups
            .get(group)
            .and_then(|g| g.frames.get(frame))
            .is_some_and(|id| self.matches(id))
    }
    fn visible_frames_of(&self, group: usize) -> Vec<usize> {
        ALBUM
            .groups
            .get(group)
            .map(|g| {
                g.frames
                    .iter()
                    .enumerate()
                    .filter_map(|(i, id)| self.matches(id).then_some(i))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn visible_groups(&self) -> Vec<usize> {
        ALBUM
            .groups
            .iter()
            .enumerate()
            .filter_map(|(i, g)| g.frames.iter().any(|id| self.matches(id)).then_some(i))
            .collect()
    }
    fn has_content(&self) -> bool {
        self.frame_visible(self.group, self.frame)
    }
    fn filtered(&self) -> bool {
        self.only_favorites || self.person.is_some()
    }
    fn visible_position(&self) -> Option<usize> {
        self.visible_frames_of(self.group)
            .iter()
            .position(|&frame| frame == self.shown())
    }
    fn first_visible_frame(&self, group: usize) -> Option<usize> {
        self.visible_frames_of(group).into_iter().next()
    }
    fn calibrate(&mut self) {
        let groups = self.visible_groups();
        if groups.is_empty() {
            self.frame = 0;
            self.offset = 0;
            self.previous = None;
            self.last_frame = None;
            self.full = false;
            self.clean = false;
            self.clear_compare();
            return;
        }
        if !groups.contains(&self.group) {
            self.group = groups[0];
            self.previous = None;
            self.last_frame = None;
            self.fade = DISSOLVE;
            self.clear_compare();
        }
        let frames = self.visible_frames_of(self.group);
        if !frames.contains(&self.frame) {
            self.frame = frames[0];
            self.previous = None;
            self.last_frame = None;
            self.fade = DISSOLVE;
            self.clear_compare();
        }
        if self.previous.is_some_and(|id| !self.matches(id)) {
            self.previous = None;
        }
        if let Some(last) = self.last_frame
            && !self.frame_visible(self.group, last)
        {
            self.last_frame = None;
            self.clear_compare();
        }
        self.reveal();
    }
    fn toggle_locked(&mut self) {
        self.show_locked = !self.show_locked;
        self.previous = None;
        self.last_frame = None;
        self.clear_compare();
        self.calibrate();
    }
    fn visible_group_position(&self, group: usize) -> Option<usize> {
        self.visible_groups().iter().position(|&g| g == group)
    }
    fn group_by_delta(&self, delta: isize) -> Option<usize> {
        let groups = self.visible_groups();
        let pos = groups
            .iter()
            .position(|&group| group == self.group)
            .unwrap_or(0);
        let target =
            (pos as isize + delta).clamp(0, groups.len().saturating_sub(1) as isize) as usize;
        groups.get(target).copied()
    }
    fn neighbor_group(&self, delta: isize) -> Option<usize> {
        let groups = self.visible_groups();
        let pos = groups.iter().position(|&group| group == self.group)?;
        let target = pos as isize + delta;
        (target >= 0)
            .then(|| groups.get(target as usize).copied())
            .flatten()
    }
    fn first_visible_group(&self) -> Option<usize> {
        self.visible_groups().into_iter().next()
    }
    fn last_visible_group(&self) -> Option<usize> {
        self.visible_groups().into_iter().last()
    }
    pub(super) fn original(&self) -> bool {
        self.original
    }
    pub(super) fn disable_original(&mut self) {
        self.original = false;
    }
    fn record_seen(&mut self, id: &'static str) {
        if self.seen.contains(id) || self.retry.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        // One immutable marker per resource also merges sightings from other instances.
        if let Err(e) = fs::create_dir_all(&self.folder)
            .and_then(|_| fs::File::create(self.folder.join(id)))
        {
            eprintln!("无法保存 CG 鉴赏记录 {id}：{e}");
            self.retry = Some(Instant::now());
            return;
        }
        self.seen.insert(id);
    }

    pub(super) fn observe_true_credits(&mut self, elapsed_ms: u64) {
        // The TV film replaces the stills on screen. Only the original album
        // entries count, even when a tick crosses several cues at once.
        static STILLS: LazyLock<Vec<(u64, &str)>> = LazyLock::new(|| {
            clannad_remake::credits::CUES.iter()
                .filter(|(_, id, _)| ALBUM.pictures.contains_key(id))
                .map(|&(time, id, _)| (time, id))
                .collect()
        });
        for &(time, id) in STILLS.iter() {
            if time > elapsed_ms {
                break;
            }
            self.record_seen(id);
        }
    }

    pub(super) fn observe_stage(&mut self, f: &Frame) {
        for q in f.quads.iter().rev() {
            if q.tint[3] <= 0.001 {
                continue;
            }
            if let Some(&id) = ALBUM.by_texture.get(&q.texture) {
                self.record_seen(id);
            }
            if q.texture == 0
                && q.shape == 0.
                && q.tint[3] >= 1.
                && q.bottom_tint[3] >= 1.
                && q.original.is_none()
                && q.rect[0] <= if f.original_pack.is_some() { 160. } else { 0. }
                && q.rect[1] <= 0.
                && q.rect[0] + q.rect[2]
                    >= if f.original_pack.is_some() {
                        1120.
                    } else {
                        1280.
                    }
                && q.rect[1] + q.rect[3] >= 720.
            {
                break;
            }
        }
    }
    fn current(&self) -> &'static Group {
        &ALBUM.groups[self.group]
    }
    fn id(&self) -> &'static str {
        self.current().frames[self.frame]
    }
    fn shown(&self) -> usize {
        if self.compare_key || self.compare_mouse {
            self.last_frame.unwrap_or(self.frame)
        } else {
            self.frame
        }
    }
    pub(super) fn enter(&mut self, animate: bool) {
        // An already running game can unlock more entries. Keep the local set
        // visible while checking for those new marker files.
        self.poll_seen();
        if self.refresh.is_none() {
            let folder = self.folder.clone();
            self.refresh = std::thread::Builder::new()
                .name("gallery-seen".into())
                .spawn(move || Self::read_seen(&folder))
                .ok();
        }
        self.picker = None;
        self.person = None;
        self.only_favorites = false;
        self.full = false;
        self.clean = false;
        self.clear_compare();
        self.playing = animate;
        self.elapsed = 0;
        self.previous = None;
        self.last_frame = None;
        self.calibrate();
    }
    fn reveal(&mut self) {
        if let Some(position) = self.visible_group_position(self.group) {
            self.offset = self
                .offset
                .clamp(position.saturating_sub(VISIBLE - 1), position)
                .min(self.visible_groups().len().saturating_sub(VISIBLE));
        } else {
            self.offset = 0;
        }
    }
    fn select(&mut self, index: usize) {
        if index >= ALBUM.groups.len() || !self.visible_groups().contains(&index) {
            return;
        }
        if index != self.group {
            self.previous = self.visible_frame_id();
            self.fade = 0;
            self.group = index;
            self.frame = self.first_visible_frame(index).unwrap_or(0);
            self.last_frame = None;
            self.elapsed = 0;
            self.clear_compare();
        }
        self.calibrate();
    }
    fn select_frame(&mut self, index: usize) {
        if index >= self.current().frames.len() || !self.frame_visible(self.group, index) {
            return;
        }
        self.elapsed = 0;
        self.clear_compare();
        if index != self.frame {
            self.previous = self.visible_frame_id();
            self.fade = 0;
            self.last_frame = Some(self.frame);
            self.frame = index;
        }
    }
    fn step(&mut self, delta: isize) {
        let frames = self.visible_frames_of(self.group);
        if frames.is_empty() {
            return;
        }
        let position = frames
            .iter()
            .position(|&frame| frame == self.frame)
            .unwrap_or(0);
        let next = (position as isize + delta).rem_euclid(frames.len() as isize) as usize;
        self.select_frame(frames[next]);
    }
    fn scroll(&mut self, delta: isize) {
        let total = self.visible_groups().len();
        self.offset = self
            .offset
            .saturating_add_signed(delta)
            .min(total.saturating_sub(VISIBLE));
    }
    pub(super) fn tick(&mut self, ms: u64, animate: bool) {
        self.poll_seen();
        if self.playing
            && !self.full
            && self.picker.is_none()
            && self.visible_frames_of(self.group).len() > 1
        {
            self.elapsed = self.elapsed.saturating_add(ms);
            if self.elapsed >= INTERVAL {
                self.step(1);
            }
        }
        if animate {
            self.clock = self.clock.saturating_add(ms);
        }
        self.fade = if animate {
            self.fade.saturating_add(ms).min(DISSOLVE)
        } else {
            DISSOLVE
        };
        if self.fade == DISSOLVE {
            self.previous = None;
        }
    }
    fn visible_frame_id(&self) -> Option<&'static str> {
        self.frame_visible(self.group, self.frame)
            .then(|| self.current().frames.get(self.frame).copied())
            .flatten()
    }
    pub(super) fn back(&mut self) -> bool {
        self.clear_compare();
        if self.picker.take().is_some() {
            return true;
        }
        if self.clean {
            self.clean = false;
            true
        } else if self.full {
            self.full = false;
            self.last_frame = None;
            self.elapsed = 0;
            self.previous = None;
            true
        } else {
            false
        }
    }
    pub(super) fn release_mouse(&mut self) -> bool {
        std::mem::take(&mut self.compare_mouse)
    }
    pub(super) fn clear_compare(&mut self) {
        self.compare_mouse = false;
        self.compare_key = false;
    }
}
impl Ui {
    pub(super) fn accessibility_gallery_state_name(
        &self,
        control: &Control,
        name: String,
    ) -> String {
        let selected = match control {
            Control::Group(index) => Some(self.cg_gallery.group == *index),
            Control::Frame(index) => Some(self.cg_gallery.frame == *index),
            Control::Choose(Picker::Scope, value) => Some(self.cg_gallery.show_locked == *value),
            Control::Choose(Picker::Version, value) => Some(self.cg_gallery.original == *value),
            Control::Person(person) => Some(self.cg_gallery.person == *person),
            _ => None,
        };
        selected.map_or(name.clone(), |selected| {
            format!("{name}，{}", if selected { "已选中" } else { "未选中" })
        })
    }
    pub(super) fn accessibility_gallery_control(
        &self,
        control: &Control,
    ) -> Option<(String, String)> {
        let s = &self.cg_gallery;
        let name = match control {
            Control::Group(index) => ALBUM.groups.get(*index)?.title.to_owned(),
            Control::Person(index) => format!(
                "人物范围，{}",
                index.map_or("全部人物".into(), |i| format!("第{}位人物", i + 1))
            ),
            Control::Frame(index) => format!("第{}张图片", index + 1),
            Control::Step(direction) => if *direction < 0 {
                "上一张"
            } else {
                "下一张"
            }
            .into(),
            Control::Rotate => if s.playing {
                "停止轮播"
            } else {
                "开始轮播"
            }
            .into(),
            Control::Enlarge => if s.full {
                "返回相簿"
            } else {
                "放大图片"
            }
            .into(),
            Control::Clean => if s.clean {
                "显示界面"
            } else {
                "隐藏界面"
            }
            .into(),
            Control::Open(picker) => match picker {
                Picker::Person => "人物范围".into(),
                Picker::Scope => format!(
                    "显示范围，{}",
                    if s.show_locked {
                        "全部场景"
                    } else {
                        "已解锁"
                    }
                ),
                Picker::Version => {
                    format!("画面版本，{}", if s.original { "原版" } else { "重绘" })
                }
            },
            Control::Choose(picker, value) => match picker {
                Picker::Person => {
                    if *value {
                        "人物筛选开启"
                    } else {
                        "全部人物"
                    }
                }
                Picker::Scope => {
                    if *value {
                        "全部场景"
                    } else {
                        "已解锁"
                    }
                }
                Picker::Version => {
                    if *value {
                        "原版"
                    } else {
                        "重绘"
                    }
                }
            }
            .into(),
            Control::OnlyFavorites => if s.only_favorites {
                "仅收藏，已开启"
            } else {
                "仅收藏，已关闭"
            }
            .into(),
            Control::Favorite => "收藏当前图片".into(),
            Control::ResetFilters => "重置筛选".into(),
            Control::Dismiss => return None,
        };
        Some((format!("gallery/{control:?}"), name))
    }
    pub(super) fn accessibility_gallery_targets(&self) -> Vec<accessibility::Target> {
        let s = &self.cg_gallery;
        if s.clean {
            return vec![accessibility::Target {
                id: "gallery/show".into(),
                name: "显示界面".into(),
                rect: [0., 0., 1280., 720.],
                action: Action::Gallery(Control::Clean),
            }];
        }
        if s.full || s.picker.is_some() {
            return vec![];
        }
        s.visible_groups()
            .iter()
            .enumerate()
            .map(|(position, &index)| accessibility::Target {
                id: format!("gallery/{:?}", Control::Group(index)),
                name: self.accessibility_gallery_state_name(
                    &Control::Group(index),
                    ALBUM.groups[index].title.into(),
                ),
                rect: [
                    0.,
                    109. + (position as f32 - s.offset as f32) * 72.,
                    266.,
                    72.,
                ],
                action: Action::Gallery(Control::Group(index)),
            })
            .collect()
    }
    pub(super) fn accessibility_gallery_reveal(&mut self, index: usize) {
        let s = &mut self.cg_gallery;
        if let Some(pos) = s.visible_groups().iter().position(|&i| i == index) {
            s.offset = s.offset.clamp(pos.saturating_sub(VISIBLE - 1), pos);
        }
    }
    pub(super) fn enter_cg_gallery(&mut self) {
        self.cg_gallery.enter(!self.settings.no_window_animation);
        self.cg_gallery.original = self.settings.original_art;
        if self.cg_gallery.original {
            self.prepare_gallery_artwork();
        }
    }
    fn toggle_gallery_original(&mut self) {
        if !self.cg_gallery.original && !self.gallery_artwork_available() {
            self.notify("未选择原版目录，请先在 设置 → 显示与画面 → 游戏美术 中选择原版");
            return;
        }
        self.cg_gallery.original = !self.cg_gallery.original;
        if self.cg_gallery.original {
            self.prepare_gallery_artwork();
        }
    }
    pub(super) fn gallery_control(&mut self, c: Control) {
        let was_playing = self.cg_gallery.playing;
        if matches!(
            c,
            Control::Rotate
                | Control::Favorite
                | Control::OnlyFavorites
                | Control::Group(_)
                | Control::Frame(_)
        ) {
            self.accessibility_control_changed(format!("gallery/{c:?}"));
        }
        if self.view != View::CgGallery {
            return;
        }
        self.cg_gallery.picker = None;
        let s = &mut self.cg_gallery;
        match c {
            Control::Group(i) => s.select(i),
            Control::Frame(i) => {
                if !s.full {
                    s.playing = false;
                }
                s.select_frame(i);
            }
            Control::Step(d) => {
                if !s.full {
                    s.playing = false;
                }
                s.step(d);
            }
            Control::Rotate => {
                s.playing = !s.playing;
                s.elapsed = 0;
            }
            Control::Enlarge => {
                if s.visible_frames_of(s.group).is_empty() {
                    return;
                }
                s.full = true;
                s.last_frame = None;
                s.clear_compare();
                s.previous = None;
            }
            Control::Clean => {
                s.clean = !s.clean;
                s.clear_compare();
            }
            Control::Open(picker) => {
                s.clear_compare();
                let choice = match picker {
                    Picker::Scope => s.show_locked as usize,
                    Picker::Person => s
                        .people()
                        .iter()
                        .position(|(person, _)| *person == s.person)
                        .unwrap_or(0),
                    Picker::Version => s.original as usize,
                };
                s.picker = Some((picker, choice));
            }
            Control::Choose(Picker::Scope, all) => {
                if s.show_locked != all {
                    s.toggle_locked();
                }
            }
            Control::Choose(Picker::Version, original) => {
                if s.original != original {
                    self.toggle_gallery_original();
                }
            }
            Control::Choose(Picker::Person, _) => {}
            Control::OnlyFavorites => {
                s.only_favorites = !s.only_favorites;
                s.calibrate();
            }
            Control::Person(person) => {
                s.person = person;
                s.calibrate();
            }
            Control::Favorite => {
                if let Err(e) = s.toggle_favorite() {
                    self.notify(format!("无法保存 CG 收藏：{e}"));
                }
            }
            Control::ResetFilters => {
                s.only_favorites = false;
                s.person = None;
                s.calibrate();
            }
            Control::Dismiss => {}
        }
        if was_playing != self.cg_gallery.playing {
            self.accessibility_control_changed("gallery/Rotate".into());
        }
    }
    pub(super) fn gallery_wheel(&mut self, y: f32) {
        if self.cg_gallery.picker.is_some() {
            return;
        }
        let step = if y > 0. { -1 } else { 1 };
        if self.cg_gallery.full {
            self.gallery_control(Control::Step(step));
        } else if self.cursor.0 < layout::RAIL {
            self.cg_gallery.scroll(step * 3);
        }
    }
    pub(super) fn gallery_compare_press(&mut self) -> bool {
        let s = &mut self.cg_gallery;
        if self.view == View::CgGallery
            && s.full
            && s.picker.is_none()
            && !s.clean
            && s.last_frame.is_some()
            && contains(COMPARE, self.cursor)
        {
            s.compare_mouse = true;
            return true;
        }
        false
    }
    pub fn gallery_hit(&self, pointer: (f32, f32)) -> bool {
        self.view == View::CgGallery
            && self
                .buttons
                .iter()
                .any(|button| contains(button.rect, pointer))
    }
    pub fn release_gallery_space(&mut self) {
        self.cg_gallery.compare_key = false;
    }
    pub(super) fn gallery_key(&mut self, key: &Key) -> Option<Signal> {
        let Key::Named(k) = key else { return None };
        if let Some((picker, highlight)) = self.cg_gallery.picker {
            match k {
                NamedKey::Escape => self.cg_gallery.picker = None,
                NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight => {
                    let (n, step) = if picker == Picker::Person {
                        (self.cg_gallery.people().len(), 2)
                    } else {
                        (2, 1)
                    };
                    let delta = match k {
                        NamedKey::ArrowDown => step,
                        NamedKey::ArrowUp => -step,
                        NamedKey::ArrowLeft => -1,
                        _ => 1,
                    };
                    let next = (highlight as isize + delta).rem_euclid(n as isize) as usize;
                    self.cg_gallery.picker = Some((picker, next))
                }
                NamedKey::Enter | NamedKey::Space => {
                    if picker == Picker::Person {
                        if let Some(&(person, _)) = self.cg_gallery.people().get(highlight) {
                            self.gallery_control(Control::Person(person))
                        }
                    } else {
                        self.gallery_control(Control::Choose(picker, highlight != 0))
                    }
                }
                _ => {}
            }
            return Some(Signal::None);
        }
        let full = self.cg_gallery.full;
        let action = match k {
            NamedKey::Escape => return Some(self.perform(Action::Back)),
            NamedKey::Space if full => {
                self.cg_gallery.compare_key = self.cg_gallery.last_frame.is_some();
                return Some(Signal::None);
            }
            NamedKey::Space => Control::Rotate,
            NamedKey::Enter if full => Control::Clean,
            NamedKey::Enter => Control::Enlarge,
            NamedKey::ArrowLeft => Control::Step(-1),
            NamedKey::ArrowRight => Control::Step(1),
            NamedKey::ArrowDown if !full => match self.cg_gallery.group_by_delta(1) {
                Some(group) => Control::Group(group),
                None => return Some(Signal::None),
            },
            NamedKey::ArrowUp if !full => match self.cg_gallery.group_by_delta(-1) {
                Some(group) => Control::Group(group),
                None => return Some(Signal::None),
            },
            NamedKey::PageDown if !full => match self.cg_gallery.group_by_delta(VISIBLE as isize) {
                Some(group) => Control::Group(group),
                None => return Some(Signal::None),
            },
            NamedKey::PageUp if !full => {
                match self.cg_gallery.group_by_delta(-(VISIBLE as isize)) {
                    Some(group) => Control::Group(group),
                    None => return Some(Signal::None),
                }
            }
            NamedKey::Home if !full => match self.cg_gallery.first_visible_group() {
                Some(group) => Control::Group(group),
                None => return Some(Signal::None),
            },
            NamedKey::End if !full => match self.cg_gallery.last_visible_group() {
                Some(group) => Control::Group(group),
                None => return Some(Signal::None),
            },
            _ => return None,
        };
        self.gallery_control(action);
        Some(Signal::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::original_art::Pack;
    use std::{fs, sync::Arc, thread};

    fn temporary_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "cg-gallery-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    pub(super) fn gallery_ui(label: &str) -> (Ui, PathBuf) {
        let root = temporary_root(label);
        (Ui::new(root.clone()).unwrap(), root)
    }

    fn minimal_g00(path: &Path) {
        let mut header = [0u8; 5];
        header[1..3].copy_from_slice(&7u16.to_le_bytes());
        header[3..5].copy_from_slice(&5u16.to_le_bytes());
        fs::write(path, header).unwrap();
    }

    fn original_art_directory(root: &Path, names: &[&str]) -> PathBuf {
        let art = root.join("original-art");
        fs::create_dir_all(&art).unwrap();
        for name in names {
            minimal_g00(&art.join(format!("{name}.g00")));
        }
        art
    }

    fn mark_seen(ui: &mut Ui, ids: &[&'static str]) {
        ui.cg_gallery.seen.extend(ids.iter().copied());
        fs::create_dir_all(&ui.cg_gallery.folder).unwrap();
        for id in ids {
            fs::File::create(ui.cg_gallery.folder.join(id)).unwrap();
        }
    }

    #[test]
    fn true_credits_unlock_only_album_stills_at_their_original_times() {
        let path = temporary_root("credits");
        let mut gallery = State::load(&path);
        let mut expected = HashSet::new();
        for (time, id) in [
            (119_000, "ED2_01"),
            (138_000, "ED2_02"),
            (237_000, "ED4_01"),
            (259_000, "ED4_02"),
        ] {
            gallery.observe_true_credits(time - 1);
            assert_eq!(gallery.seen, expected);
            gallery.observe_true_credits(time);
            expected.insert(id);
            assert_eq!(gallery.seen, expected);
        }
        gallery.observe_true_credits(284_000);
        assert_eq!(State::load(&path).seen, expected);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn true_credits_skip_and_restore_stop_at_the_start_of_the_fade() {
        fn tick(ui: &mut Ui, delta: u64) {
            let cues = ui.director.tick(delta);
            ui.apply_cues(cues);
        }
        let (mut ui, root) = gallery_ui("tv-skip");
        ui.perform(Action::Jump("after-story.19140430".into()));
        ui.review_mode = false;
        ui.director.state.flags.insert("@オーラススタッフロール見た".into(), 1);
        let cues = ui.director.advance();
        ui.apply_cues(cues);
        tick(&mut ui, 137_999);
        assert_eq!(ui.cg_gallery.seen, HashSet::from(["ED2_01"]));
        let cues = ui.director.advance();
        ui.apply_cues(cues);
        tick(&mut ui, 1_000);
        assert_eq!(ui.director.true_credits_elapsed(), Some(137_999));
        ui.save(1);

        // Simulate a save from before timed unlocks, restored during the fade.
        fs::remove_file(ui.cg_gallery.folder.join("ED2_01")).unwrap();
        ui.cg_gallery = State::load(&ui.save_dir);
        ui.load(1);
        crate::ui::restore::wait_for_load(&mut ui);
        assert_eq!(ui.cg_gallery.seen, HashSet::from(["ED2_01"]));
        tick(&mut ui, 6_500);
        assert_eq!(ui.director.true_credits_elapsed(), None);
        assert_eq!(State::load(&ui.save_dir).seen, HashSet::from(["ED2_01"]));
        let records: serde_json::Value =
            serde_json::from_slice(&fs::read(ui.save_dir.join("achievements.json")).unwrap()).unwrap();
        assert!(records["unlocked"].get("16").is_some());
        assert_eq!(ui.story_progress.flags.get("@光"), Some(&13));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn true_credits_in_one_tick_respect_review_mode() {
        let (mut ui, root) = gallery_ui("tv-finish");
        for review in [true, false] {
            ui.perform(Action::Jump("after-story.19140430".into()));
            ui.review_mode = review;
            let cues = ui.director.advance();
            ui.apply_cues(cues);
            let cues = ui.director.tick(284_000);
            ui.apply_cues(cues);
            assert_eq!(ui.director.true_credits_elapsed(), None);
            let seen = State::load(&ui.save_dir).seen;
            if review {
                assert!(seen.is_empty());
            } else {
                assert_eq!(seen, HashSet::from(["ED2_01", "ED2_02", "ED4_01", "ED4_02"]));
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    fn wait_for_pack(ui: &mut Ui) {
        for _ in 0..500 {
            ui.poll_artwork();
            if ui.artwork.pack.is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("原版美术包未在测试时限内加载完成");
    }

    fn main_picture<'a>(frame: &'a Frame, id: &str) -> &'a crate::render::Quad {
        let texture = ALBUM.pictures[id].texture;
        frame
            .quads
            .iter()
            .find(|q| q.texture == texture)
            .expect("gallery main picture")
    }

    #[test]
    fn gallery_catalog_variations_browse_and_persist_only_story_sightings() {
        assert_eq!(ALBUM.groups.len(), 68);
        assert_eq!(ALBUM.pictures.len(), 174);
        assert_eq!(ALBUM.by_texture.len(), 174);
        assert_eq!(ALBUM.groups[10].frames, ["FGNG17B", "FGNG17A", "FGNG17D"]);
        assert_eq!(ALBUM.groups[38].frames, ["FGFU05", "FGFU06A", "FGFU06B"]);
        let path = std::env::temp_dir().join(format!(
            "cg-gallery-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut s = State::load(&path);
        // This test covers raw catalog navigation; the default hidden mode is
        // covered independently below.
        s.show_locked = true;
        s.enter(true);
        s.tick(INTERVAL, true);
        assert_eq!(s.frame, 1);
        s.full = true;
        s.select_frame(4);
        s.compare_key = true;
        assert_eq!(s.shown(), 1);
        s.clear_compare();
        assert_eq!(s.shown(), 4);
        s.clean = true;
        assert!(s.back());
        assert!(s.full);
        assert!(s.back());
        assert!(!s.full);
        s.select(67);
        s.scroll(500);
        assert_eq!(s.offset + VISIBLE, ALBUM.groups.len());
        s.tick(INTERVAL, true);
        assert_eq!(s.frame, 0);
        assert!(s.seen.is_empty());
        assert!(!s.folder.exists());
        let mut stage = Frame::default();
        stage.image([0., 0., 1280., 720.], ALBUM.pictures["FGNG01B"].texture, 1.);
        stage.rect([0., 0., 1280., 720.], [0., 0., 0., 1.]);
        s.observe_stage(&stage);
        assert!(s.seen.is_empty());
        stage.quads.pop();
        s.observe_stage(&stage);
        let mut restored = State::load(&path);
        assert_eq!(restored.seen, HashSet::from(["FGNG01B"]));
        fs::write(restored.folder.join("FGNG01A"), []).unwrap();
        restored.enter(false);
        assert!(restored.seen.contains("FGNG01B"));
        let start = Instant::now();
        while restored.refresh.is_some() {
            restored.tick(1, false);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(restored.seen.contains("FGNG01A"));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn background_refresh_selects_the_first_unlocked_frame() {
        let root = temporary_root("refresh-first");
        let mut s = State::load(&root);
        fs::create_dir_all(&s.folder).unwrap();
        fs::write(s.folder.join("FGNG17A"), []).unwrap();
        s.enter(false);
        let start = Instant::now();
        while s.refresh.is_some() {
            s.tick(1, false);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(s.visible_frame_id(), Some("FGNG17A"));
        assert_eq!(s.offset, 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hidden_gallery_projects_seen_frames_and_groups_without_misindexing() {
        let root = temporary_root("projection");
        fs::create_dir_all(&root).unwrap();
        let mut s = State::load(&root);
        assert!(!s.show_locked);
        assert!(s.visible_groups().is_empty());
        assert!(!s.has_content());
        s.enter(false);
        s.tick(INTERVAL, true);
        s.step(1);
        assert!(!s.has_content());
        s.toggle_locked();
        assert!(s.has_content());
        assert_eq!(s.visible_groups().len(), ALBUM.groups.len());

        let mut s = State::load(&root);
        s.seen.insert("FGNG01B");
        s.seen.insert("FGNG17B");
        s.enter(false);
        assert_eq!(s.visible_groups(), vec![0, 10]);
        assert_eq!(s.group, 0);
        assert_eq!(s.visible_frames_of(0), vec![1]);
        assert_eq!(s.frame, 1);
        assert_eq!(s.id(), "FGNG01B");
        s.step(1);
        assert_eq!(s.frame, 1);
        s.select(1);
        assert_eq!(s.group, 0, "groups without visible frames stay hidden");
        s.select(10);
        assert_eq!(s.group, 10);
        assert_eq!(s.visible_frames_of(10), vec![0]);
        s.toggle_locked();
        assert_eq!(s.visible_frames_of(10).len(), 3);
        s.select_frame(1);
        assert_eq!(s.frame, 1);
        s.toggle_locked();
        assert_eq!(
            s.frame, 0,
            "hiding again calibrates to the first visible frame"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hidden_gallery_keeps_dark_bits_on_raw_catalog_indices() {
        let root = temporary_root("dark-bits");
        fs::create_dir_all(&root).unwrap();
        let mut s = State::load(&root);
        s.seen.insert("FGKY11B");
        s.enter(false);
        assert_eq!(s.group, 22);
        assert_eq!(s.frame, 1);
        assert_eq!(s.visible_frames_of(22), vec![1]);
        assert_ne!(s.current().dark & (1 << s.shown()), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hidden_gallery_steps_and_calibrates_only_through_visible_variations() {
        let root = temporary_root("visible-steps");
        fs::create_dir_all(&root).unwrap();
        let mut s = State::load(&root);
        s.seen.insert("FGNG01B");
        s.seen.insert("FGNG01D");
        s.enter(false);
        assert_eq!(s.visible_frames_of(0), vec![1, 3]);
        assert_eq!(s.frame, 1);
        s.step(1);
        assert_eq!(s.frame, 3);
        s.step(1);
        assert_eq!(s.frame, 1, "wrapping skips unseen variations");
        s.select_frame(2);
        assert_eq!(s.frame, 1, "unseen frame buttons are rejected");
        s.toggle_locked();
        assert_eq!(s.visible_frames_of(0).len(), 5);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gallery_loads_original_art_without_changing_or_being_governed_by_the_global_setting() {
        let (mut ui, root) = gallery_ui("original-toggle");
        let art = original_art_directory(&root, &["BG011", "FGNG01A"]);
        ui.settings.original_art = false;
        ui.resume_artwork(Some(&art));
        ui.settings.no_window_animation = true;
        let saved_settings = serde_json::to_value(&ui.settings).unwrap();
        mark_seen(&mut ui, &["FGNG01A"]);
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();
        assert!(!ui.cg_gallery.original);

        ui.gallery_control(Control::Choose(Picker::Version, true));
        assert!(ui.cg_gallery.original);
        wait_for_pack(&mut ui);
        assert!(!ui.settings.original_art);
        assert_eq!(serde_json::to_value(&ui.settings).unwrap(), saved_settings);
        let frame = ui.frame();
        assert!(main_picture(&frame, "FGNG01A").original.is_some());

        ui.settings.original_art = true;
        ui.enter_cg_gallery();
        assert!(ui.cg_gallery.original);
        assert!(main_picture(&ui.frame(), "FGNG01A").original.is_some());
        ui.gallery_control(Control::Choose(Picker::Version, false));
        assert!(!ui.cg_gallery.original);
        assert!(
            ui.settings.original_art,
            "gallery toggling must not write the global setting"
        );
        assert!(main_picture(&ui.frame(), "FGNG01A").original.is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gallery_decode_failure_does_not_disable_story_artwork() {
        let (mut ui, root) = gallery_ui("original-decode-failure");
        let art = original_art_directory(&root, &["BG011", "FGNG01A"]);
        let pack = Arc::new(Pack::open(&art, &std::sync::atomic::AtomicBool::new(false)).unwrap());
        ui.artwork.pack = Some(pack.clone());
        ui.settings.original_art = true;
        ui.resume_artwork(Some(&art));
        let saved_settings = serde_json::to_value(&ui.settings).unwrap();
        mark_seen(&mut ui, &["FGNG01A"]);
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();
        assert!(ui.cg_gallery.original());
        *pack.failure.lock().unwrap() = Some("decode error".into());
        ui.poll_artwork();
        assert!(!ui.cg_gallery.original());
        assert!(ui.settings.original_art);
        assert_eq!(serde_json::to_value(&ui.settings).unwrap(), saved_settings);
        assert!(Arc::ptr_eq(ui.artwork.pack.as_ref().unwrap(), &pack));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gallery_missing_original_frame_falls_back_without_clearing_the_pack() {
        let (mut ui, root) = gallery_ui("missing-frame");
        let art = original_art_directory(&root, &["BG011", "FGNG01A"]);
        ui.artwork.pack = Some(Arc::new(
            Pack::open(&art, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
        ));
        ui.settings.original_art = true;
        ui.resume_artwork(Some(&art));
        ui.settings.no_window_animation = true;
        mark_seen(&mut ui, &["ED2_01"]);
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();
        assert!(ui.cg_gallery.original);
        assert_eq!(ui.cg_gallery.group, 64);

        let frame = ui.frame();
        assert!(main_picture(&frame, "ED2_01").original.is_none());
        assert!(
            ui.artwork
                .pack
                .as_ref()
                .unwrap()
                .failure
                .lock()
                .unwrap()
                .is_none()
        );
        ui.update();
        assert!(ui.artwork.pack.is_some());
        assert!(ui.cg_gallery.original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gallery_original_toggle_stays_clickable_and_reports_a_missing_directory() {
        let (mut ui, root) = gallery_ui("missing-directory");
        ui.settings.original_art = false;
        ui.resume_artwork(Some(&root.join("missing-original-directory")));
        ui.settings.no_window_animation = true;
        mark_seen(&mut ui, &["FGNG01A"]);
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();
        ui.gallery_control(Control::Open(Picker::Version));
        let frame = ui.frame();
        let button = ui
            .buttons
            .iter()
            .find(|button| {
                matches!(
                    button.action,
                    Action::Gallery(Control::Choose(Picker::Version, true))
                )
            })
            .expect("original art toggle stays registered");
        assert!(
            button.rect[1] >= 32.,
            "toggle must avoid the window drag band"
        );
        assert!(matches!(
            button.action,
            Action::Gallery(Control::Choose(Picker::Version, true))
        ));
        let center = (
            button.rect[0] + button.rect[2] * 0.5,
            button.rect[1] + button.rect[3] * 0.5,
        );
        assert!(ui.gallery_hit(center));
        assert!(frame.text.iter().any(|text| text.id == "album.original"));

        ui.gallery_control(Control::Choose(Picker::Version, true));
        assert!(!ui.cg_gallery.original);
        assert!(
            ui.toast
                .as_ref()
                .is_some_and(|(message, _)| message.contains("未选择原版目录"))
        );
        thread::sleep(Duration::from_millis(10));
        let frame = ui.frame();
        assert!(
            frame
                .text
                .iter()
                .any(|text| text.id == "toast" && text.value.contains("未选择原版目录"))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gallery_original_scan_failure_returns_to_redraw_without_touching_settings() {
        let (mut ui, root) = gallery_ui("invalid-directory");
        let art = root.join("not-original-art");
        fs::create_dir_all(&art).unwrap();
        ui.settings.original_art = false;
        ui.resume_artwork(Some(&art));
        ui.settings.no_window_animation = true;
        mark_seen(&mut ui, &["FGNG01A"]);
        ui.view = View::CgGallery;
        ui.enter_cg_gallery();

        ui.gallery_control(Control::Choose(Picker::Version, true));
        assert!(ui.cg_gallery.original());
        for _ in 0..500 {
            ui.poll_artwork();
            if !ui.cg_gallery.original() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!ui.cg_gallery.original());
        assert!(ui.artwork.pack.is_none());
        assert!(!ui.settings.original_art);
        assert!(
            ui.toast
                .as_ref()
                .is_some_and(|(message, _)| message.contains("无法读取原版 CG")
                    && message.contains("已恢复重绘"))
        );
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod collection_tests {
    use super::*;
    #[test]
    fn shared_picture_is_saved_once_and_filters_respect_unlocks() {
        let dir = std::env::temp_dir().join(format!("cg-filter-{}", std::process::id()));
        let mut s = State::load(&dir);
        for (_, ids) in PEOPLE.iter() {
            assert!(ids.iter().all(|id| ALBUM.pictures.contains_key(id)));
        }
        s.seen.extend(["FGKY04C", "FGKY04I"]);
        s.person = PEOPLE.iter().position(|p| p.0 == "藤林椋");
        s.calibrate();
        assert_eq!(s.visible_frame_id(), Some("FGKY04C"));
        s.step(1);
        assert_eq!(s.id(), "FGKY04C");
        s.toggle_favorite().unwrap();
        let mut s = State::load(&dir);
        s.only_favorites = true;
        s.calibrate();
        assert!(!s.has_content());
        s.toggle_locked();
        for name in ["藤林椋", "藤林杏"] {
            s.person = PEOPLE.iter().position(|p| p.0 == name);
            s.calibrate();
            assert_eq!(s.visible_frame_id(), Some("FGKY04C"));
            assert_eq!(s.visible_frames_of(s.group).len(), 1);
        }
        s.full = true;
        s.toggle_favorite().unwrap();
        assert!(!s.full && !s.has_content());
        assert!(State::load(&dir).favorites.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
