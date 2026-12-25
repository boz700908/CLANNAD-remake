//! One full-length recording per entry, in the order of the original music room.
use super::extras::{GREEN, MUTED_GREEN, ROMAN, SERIF, cover, label, smooth};
use super::settings_design::{color, line, rounded_all_corners};
use super::*;
use serde::Deserialize;
use std::{collections::BTreeSet, path::Path, sync::LazyLock};
use winit::keyboard::{Key, NamedKey};

#[derive(Deserialize)]
struct Track {
    title: &'static str,
    theme: &'static str,
    cover: &'static str,
    duration_ms: u64,
}
static TRACKS: LazyLock<Vec<Track>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/audio/music-room.json"))
        .expect("embedded music catalog")
});
const VISIBLE: usize = 9;
const SEEK: Rect = [150., 543., 418., 24.];
const VOLUME: Rect = [532., 598., 76., 24.];
const SCROLL: Rect = [1178., 211., 20., 423.];
const LIST: Rect = [680., 211., 520., 423.];
const CREAM: [u8; 3] = [237, 242, 221];
const SOFT: [u8; 3] = [194, 211, 194];

#[derive(Clone, Debug)]
pub enum Control {
    Track(usize),
    Toggle,
    Step(isize),
    Heard(bool),
    Mute,
    Seek(i64),
    Volume(f32),
}
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Seek,
    Volume,
    Scroll,
}

pub(super) struct State {
    heard: BTreeSet<String>,
    only_heard: bool,
    current: usize,
    previous: usize,
    change_ms: u64,
    pos: u64,
    playing: bool,
    started: bool,
    offset: usize,
    spin: f32,
    volume: f32,
    muted: bool,
    drag: Option<Drag>,
}
impl State {
    fn playback_status(&self) -> &'static str {
        if self.playing {
            "正在播放"
        } else if self.started {
            "已暂停"
        } else {
            "尚未播放"
        }
    }

    pub(super) fn load(dir: &Path) -> Self {
        let heard = crate::settings::read_json(&dir.join("heard-music.json"))
            .unwrap_or_else(|e| {
                eprintln!("无法读取音乐鉴赏记录：{e}");
                None
            })
            .unwrap_or_default();
        Self {
            heard,
            only_heard: false,
            current: 0,
            previous: 0,
            change_ms: 700,
            pos: 0,
            playing: false,
            started: false,
            offset: 0,
            spin: 0.,
            volume: 0.65,
            muted: false,
            drag: None,
        }
    }
    fn visible_tracks(&self) -> Vec<usize> {
        (0..TRACKS.len())
            .filter(|i| !self.only_heard || self.heard.contains(TRACKS[*i].theme))
            .collect()
    }
    fn reveal(&mut self) {
        let items = self.visible_tracks();
        if let Some(pos) = items.iter().position(|i| *i == self.current) {
            self.offset = self.offset.clamp(pos.saturating_sub(VISIBLE - 1), pos);
        }
        self.offset = self.offset.min(items.len().saturating_sub(VISIBLE));
    }
}
fn clock(ms: u64) -> String {
    format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
}

impl Ui {
    pub(super) fn accessibility_music_current(&self) -> usize {
        self.music_room.current
    }

    pub(super) fn accessibility_music_targets(&self) -> Vec<accessibility::Target> {
        let s = &self.music_room;
        let mut targets: Vec<_> = s
            .visible_tracks()
            .iter()
            .enumerate()
            .map(|(position, &index)| accessibility::Target {
                id: format!("music/track/{index}"),
                name: format!(
                    "{}，{}，{}{}",
                    TRACKS[index].title,
                    clock(TRACKS[index].duration_ms),
                    if s.current == index {
                        "已选中"
                    } else {
                        "未选中"
                    },
                    if s.current == index {
                        format!("，{}", s.playback_status())
                    } else {
                        String::new()
                    }
                ),
                rect: [
                    687.,
                    LIST[1] + (position as f32 - s.offset as f32) * 47.,
                    489.,
                    47.,
                ],
                action: Action::Music(Control::Track(index)),
            })
            .collect();
        targets.push(accessibility::Target {
            id: "music/position".into(),
            name: format!(
                "播放进度，{}，共{}",
                clock(s.pos),
                clock(TRACKS[s.current].duration_ms)
            ),
            rect: SEEK,
            action: Action::Music(Control::Seek(0)),
        });
        targets.push(accessibility::Target {
            id: "music/volume".into(),
            name: format!(
                "音量，{}%",
                ((if s.muted { 0. } else { s.volume }) * 100.).round() as u32
            ),
            rect: VOLUME,
            action: Action::Music(Control::Volume(0.)),
        });
        targets
    }
    pub(super) fn accessibility_music_reveal(&mut self, index: usize) {
        let s = &mut self.music_room;
        if let Some(pos) = s.visible_tracks().iter().position(|&i| i == index) {
            s.offset = s.offset.clamp(pos.saturating_sub(VISIBLE - 1), pos);
        }
    }
    pub(super) fn enter_music_room(&mut self) {
        self.audio.enter_album();
        let s = &mut self.music_room;
        s.drag = None;
        s.pos = 0;
        s.started = false;
        s.playing = false;
        s.only_heard = false;
        s.reveal();
        self.audio.album_volume(if s.muted { 0. } else { s.volume });
    }
    pub(super) fn leave_music_room(&mut self) {
        self.music_room.drag = None;
        self.audio.leave_album();
    }
    pub(super) fn heard_music(&mut self, theme: &str) {
        let theme = if theme == clannad_remake::movies::TV_ENDING {
            "BGM34"
        } else {
            theme
        };
        if TRACKS.iter().any(|t| t.theme == theme)
            && self.music_room.heard.insert(theme.into())
            && let Err(e) = crate::settings::write_json(
                &self.save_dir.join("heard-music.json"),
                &self.music_room.heard,
            )
        {
            eprintln!("无法保存音乐鉴赏记录：{e}");
        }
    }
    fn start_track(&mut self, index: usize) {
        let s = &mut self.music_room;
        if s.current != index {
            if s.change_ms >= 350 {
                s.previous = s.current;
            }
            s.current = index;
            s.change_ms = 0;
            s.pos = 0;
        }
        s.drag = None;
        s.reveal();
        match self.audio.album_start(TRACKS[index].theme, s.pos) {
            Ok(()) => {
                s.playing = true;
                s.started = true;
                self.heard_music(TRACKS[index].theme);
            }
            Err(e) => {
                s.playing = false;
                s.started = false;
                self.notify(format!("无法播放《{}》：{e}", TRACKS[index].title));
            }
        }
    }
    pub(super) fn music_control(&mut self, control: Control) {
        let before = (
            self.music_room.playing,
            self.music_room.muted || self.music_room.volume == 0.,
        );
        let report_track = matches!(control, Control::Track(i) if i < TRACKS.len())
            || matches!(control, Control::Step(_));
        match control {
            Control::Toggle | Control::Mute => {
                self.accessibility_control_changed(format!("music/transport/{control:?}"))
            }
            Control::Heard(only) => {
                self.accessibility_control_changed(format!("music/filter/{only}"))
            }
            _ => {}
        }
        if self.view != View::MusicRoom {
            return;
        }
        let s = &mut self.music_room;
        match control {
            Control::Seek(delta) => {
                s.pos = s
                    .pos
                    .saturating_add_signed(delta)
                    .min(TRACKS[s.current].duration_ms.saturating_sub(1));
                if let Err(e) = self.audio.album_seek(s.pos) {
                    self.notify(format!("无法调整进度：{e}"));
                }
            }
            Control::Volume(delta) => {
                s.volume = ((if s.muted { 0. } else { s.volume }) + delta).clamp(0., 1.);
                s.muted = false;
                self.audio.album_volume(s.volume);
            }
            Control::Track(i) if i == s.current => self.music_control(Control::Toggle),
            Control::Track(i) if i < TRACKS.len() => self.start_track(i),
            Control::Track(_) => {}
            Control::Toggle => {
                if s.started {
                    self.audio.album_toggle();
                    s.playing = !s.playing;
                } else {
                    let i = s.current;
                    self.start_track(i);
                }
            }
            Control::Step(d) => {
                let items = s.visible_tracks();
                if items.is_empty() {
                    return;
                }
                let pos = items.iter().position(|i| *i == s.current);
                let next = pos.map_or(if d > 0 { 0 } else { items.len() - 1 }, |p| {
                    (p as isize + d).rem_euclid(items.len() as isize) as usize
                });
                s.pos = 0;
                self.start_track(items[next]);
            }
            Control::Heard(only) => {
                s.only_heard = only;
                s.offset = 0;
                s.reveal();
            }
            Control::Mute => {
                if s.volume == 0. {
                    s.volume = 0.65;
                    s.muted = false;
                } else {
                    s.muted = !s.muted;
                }
                self.audio.album_volume(if s.muted { 0. } else { s.volume });
            }
        }
        if report_track {
            self.accessibility_control_replaced(
                "music/transport/Toggle",
                format!("music/track/{}", self.music_room.current),
            );
        } else if before.0 != self.music_room.playing {
            self.accessibility_control_changed("music/transport/Toggle".into());
        }
        if before.1 != (self.music_room.muted || self.music_room.volume == 0.) {
            self.accessibility_control_changed("music/transport/Mute".into());
        }
    }
    pub(super) fn scroll_music(&mut self, delta: isize) {
        let s = &mut self.music_room;
        s.offset = s
            .offset
            .saturating_add_signed(delta)
            .min(s.visible_tracks().len().saturating_sub(VISIBLE));
    }
    pub(super) fn music_key(&mut self, key: &Key) -> Option<Signal> {
        let control = match key {
            Key::Named(NamedKey::Space | NamedKey::Enter) => Control::Toggle,
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight) => Control::Step(1),
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => Control::Step(-1),
            Key::Named(NamedKey::PageUp | NamedKey::PageDown) => {
                self.scroll_music(if matches!(key, Key::Named(NamedKey::PageUp)) {
                    -(VISIBLE as isize)
                } else {
                    VISIBLE as isize
                });
                return Some(Signal::None);
            }
            _ => return None,
        };
        Some(self.perform(Action::Music(control)))
    }
    pub(super) fn start_music_drag(&mut self) -> bool {
        if self.view != View::MusicRoom {
            return false;
        }
        self.music_room.drag = [
            (SEEK, Drag::Seek),
            (VOLUME, Drag::Volume),
            (SCROLL, Drag::Scroll),
        ]
        .into_iter()
        .find(|(r, _)| contains(*r, self.cursor))
        .map(|(_, d)| d);
        self.music_drag(self.cursor);
        self.music_room.drag.is_some()
    }
    pub(super) fn music_drag(&mut self, p: (f32, f32)) {
        let s = &mut self.music_room;
        if p == (-1., -1.) {
            return;
        }
        let fraction = |r: Rect| ((p.0 - r[0]) / r[2]).clamp(0., 1.);
        match s.drag {
            Some(Drag::Seek) => {
                s.pos =
                    (fraction(SEEK) * TRACKS[s.current].duration_ms.saturating_sub(1) as f32) as u64
            }
            Some(Drag::Volume) => {
                s.volume = fraction(VOLUME);
                s.muted = false;
                self.audio.album_volume(s.volume);
            }
            Some(Drag::Scroll) => {
                let max = s.visible_tracks().len().saturating_sub(VISIBLE);
                s.offset =
                    (((p.1 - SCROLL[1]) / SCROLL[3]).clamp(0., 1.) * max as f32).round() as usize;
            }
            None => {}
        }
    }
    pub(super) fn cancel_music_drag(&mut self) {
        if self.music_room.drag.take() == Some(Drag::Seek) {
            // Seeking is deferred until release. A cancelled contact must
            // restore the preview from the player without submitting a seek.
            self.music_room.pos = self.audio.album_status().map_or(0, |(pos, _, _)|
                pos.min(TRACKS[self.music_room.current].duration_ms));
        }
    }
    pub(super) fn end_music_drag(&mut self) -> bool {
        let drag = self.music_room.drag.take();
        if drag == Some(Drag::Seek)
            && let Err(e) = self.audio.album_seek(self.music_room.pos)
        {
            self.notify(format!("无法定位曲目：{e}"));
        }
        drag.is_some()
    }
    pub(super) fn tick_music_room(&mut self, delta: u64) {
        let s = &mut self.music_room;
        s.change_ms = if self.settings.no_window_animation {
            700
        } else {
            (s.change_ms + delta).min(700)
        };
        if let Some((pos, playing, ended)) = self.audio.album_status() {
            if s.drag != Some(Drag::Seek) {
                s.pos = pos.min(TRACKS[s.current].duration_ms);
            }
            s.playing = playing;
            if playing && !self.settings.no_window_animation {
                s.spin = (s.spin + delta as f32 / 15000. * std::f32::consts::TAU)
                    % std::f32::consts::TAU;
            }
            if ended {
                self.music_control(Control::Step(1));
            }
        }
    }
    pub(super) fn draw_music_room(&mut self, f: &mut Frame) {
        let s = &self.music_room;
        let current = &TRACKS[s.current];
        let old = &TRACKS[s.previous];
        let blend = smooth(s.change_ms as f32 / 700.);
        cover(f, "grove", [0., 0., 1280., 720.], 0.5, 1.);
        f.rect([0., 0., 1280., 720.], color([233, 240, 225], 0.9));
        label(
            f,
            "album.header",
            "音乐鉴赏室",
            [64., 29., 230., 61.],
            34.,
            SERIF,
            GREEN,
            1.,
        );
        label(
            f,
            "album.en",
            "Music Room",
            [267., 39., 245., 51.],
            32.,
            ROMAN,
            MUTED_GREEN,
            1.,
        );
        let back_caption = "←  返回特别收录";
        label(
            f,
            "album.back",
            back_caption,
            [1080., 43., 174., 42.],
            16.,
            SERIF,
            MUTED_GREEN,
            1.,
        );
        self.buttons
            .push(Button::named("back", back_caption, [1065., 29., 162., 52.], Action::Back));
        cover(f, "grove", [62., 96., 593., 561.], 0.45, 1.);
        f.vertical_gradient(
            [62., 96., 593., 561.],
            color([35, 68, 60], 0.78),
            color([24, 51, 47], 1.),
        );
        f.horizontal_gradient(
            [655., 96., 562., 561.],
            color([237, 241, 229], 1.),
            color([250, 250, 240], 1.),
        );
        f.rect([285., 146., 286., 286.], color(CREAM, 1.));
        let disc = f.quads.last_mut().unwrap();
        disc.shape = 18.;
        disc.rounding[0] = s.spin;
        let start = f.quads.len();
        let sleeve = [134., 134., 293., 293.];
        f.rect([137., 139., 295., 295.], color([12, 36, 31], 0.45));
        if blend < 1. {
            cover(f, old.cover, sleeve, 0.5, 1.);
        }
        cover(f, current.cover, sleeve, 0.5, blend);
        f.vertical_gradient(
            [134., 250., 293., 177.],
            color([17, 40, 36], 0.),
            color([17, 40, 36], 0.89),
        );
        rounded_all_corners(f, [139., 139., 283., 283.], color(CREAM, 0.55), 1., 1.);
        f.image(
            [160., 340., 219., 50.],
            crate::render::TITLE_WORDMARK_TEXTURE,
            1.,
        );
        let logo = f.quads.last_mut().unwrap();
        logo.overlay_tint = color(CREAM, 1.);
        logo.bottom_overlay_tint = logo.overlay_tint;
        for q in &mut f.quads[start..] {
            q.rotation = -3_f32.to_radians();
            q.pivot = [280., 280.];
        }
        label(
            f,
            "album.print",
            "Original Soundtrack",
            [163., 388., 238., 34.],
            20.,
            ROMAN,
            CREAM,
            1.,
        );
        label(
            f,
            "album.number",
            &format!("Track {:02} / {}", s.current + 1, TRACKS.len()),
            [111., 450., 275., 40.],
            20.,
            ROMAN,
            SOFT,
            1.,
        );
        let status = if s.playing {
            "播放中"
        } else if s.started {
            "已暂停"
        } else {
            "待播放"
        };
        label(
            f,
            "album.status",
            status,
            [534., 455., 80., 34.],
            15.,
            SERIF,
            SOFT,
            1.,
        );
        let fade = smooth(s.change_ms as f32 / 210.);
        for (id, track, alpha, y) in [
            ("album.old", old, 1. - fade, 482. - 8. * fade),
            ("album.now", current, fade, 482. + 8. * (1. - fade)),
        ] {
            if alpha > 0. {
                let size = if track.title.chars().count() > 16 {
                    24.
                } else if track.title.chars().count() > 9 {
                    28.
                } else {
                    36.
                };
                label(
                    f,
                    id,
                    track.title,
                    [110., y, 510., 62.],
                    size,
                    SERIF,
                    CREAM,
                    alpha,
                );
            }
        }
        label(
            f,
            "album.elapsed",
            &clock(s.pos),
            [105., 544., 50., 26.],
            14.,
            ROMAN,
            SOFT,
            1.,
        );
        label(
            f,
            "album.duration",
            &clock(current.duration_ms),
            [579., 544., 53., 26.],
            14.,
            ROMAN,
            SOFT,
            1.,
        );
        slider(f, SEEK, s.pos as f32 / current.duration_ms as f32);
        let volume = if s.muted { 0. } else { s.volume };
        slider(f, VOLUME, volume);
        let play_rect = [160., 582., 52., 52.];
        rounded_all_corners(f, play_rect, color(CREAM, 1.), 26., 0.);
        transport(
            f,
            186.,
            608.,
            if s.playing {
                Transport::Pause
            } else {
                Transport::Play
            },
            GREEN,
        );
        transport(f, 126., 608., Transport::Previous, CREAM);
        transport(f, 247., 608., Transport::Next, CREAM);
        label(
            f,
            "album.speaker",
            if volume == 0. { "静音" } else { "音量" },
            [476., 598., 56., 30.],
            15.,
            SERIF,
            CREAM,
            1.,
        );
        for (rect, c) in [
            (play_rect, Control::Toggle),
            ([101., 585., 46., 46.], Control::Step(-1)),
            ([223., 585., 48., 46.], Control::Step(1)),
            ([467., 584., 61., 49.], Control::Mute),
        ] {
            let name = match c {
                Control::Toggle => {
                    if s.playing {
                        "暂停"
                    } else {
                        "播放"
                    }
                }
                Control::Step(d) => {
                    if d < 0 {
                        "上一曲"
                    } else {
                        "下一曲"
                    }
                }
                _ => {
                    if volume == 0. {
                        "取消静音"
                    } else {
                        "静音"
                    }
                }
            };
            let name = match c {
                Control::Toggle => format!("{name}，{}", s.playback_status()),
                Control::Mute => format!(
                    "{name}，静音{}",
                    if volume == 0. {
                        "已开启"
                    } else {
                        "已关闭"
                    }
                ),
                _ => name.into(),
            };
            self.buttons.push(Button::named(
                format!("music/transport/{c:?}"),
                name,
                rect,
                Action::Music(c),
            ));
        }
        let items = s.visible_tracks();
        label(
            f,
            "album.catalog",
            "曲目目录",
            [687., 119., 265., 52.],
            27.,
            SERIF,
            GREEN,
            1.,
        );
        label(
            f,
            "album.count",
            &format!("{} 首", items.len()),
            [1137., 130., 65., 33.],
            15.,
            SERIF,
            MUTED_GREEN,
            1.,
        );
        for (i, (name, only)) in [
            ("全部曲目".to_owned(), false),
            (format!("已听 {}", s.heard.len()), true),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 687. + i as f32 * 93.;
            label(
                f,
                &format!("album.filter{i}"),
                &name,
                [x, 172., 93., 34.],
                15.,
                SERIF,
                GREEN,
                1.,
            );
            if only == s.only_heard {
                f.rect([x, 204., 65., 2.], color(GREEN, 0.8));
            }
            self.buttons.push(Button::named(
                format!("music/filter/{only}"),
                format!(
                    "{name}，{}",
                    if only == s.only_heard {
                        "已选中"
                    } else {
                        "未选中"
                    }
                ),
                [x - 4., 166., 87., 40.],
                Action::Music(Control::Heard(only)),
            ));
        }
        f.rect([687., 205., 498., 1.], color(MUTED_GREEN, 0.3));
        for (row, &i) in items.iter().skip(s.offset).take(VISIBLE).enumerate() {
            let y = LIST[1] + row as f32 * 47.;
            let rect = [687., y, 489., 47.];
            if i == s.current {
                f.rect(rect, color([219, 232, 213], 1.));
                f.rect([687., y, 3., 47.], color([88, 132, 104], 1.));
            } else if contains(rect, self.cursor) {
                f.rect(rect, color([230, 237, 223], 1.));
            }
            let number = if i == s.current && s.playing {
                // U+266B is missing from the console font; a filled dot marks playback.
                if cfg!(target_os = "horizon") {
                    "●".into()
                } else {
                    "♫".into()
                }
            } else {
                format!("{:02}", i + 1)
            };
            label(
                f,
                &format!("album.row.n{row}"),
                &number,
                [700., y + 13., 38., 35.],
                17.,
                ROMAN,
                MUTED_GREEN,
                1.,
            );
            let track = &TRACKS[i];
            label(
                f,
                &format!("album.row.t{row}"),
                track.title,
                [742., y + 9., 378., 40.],
                if track.title.chars().count() > 19 {
                    16.
                } else {
                    18.
                },
                SERIF,
                GREEN,
                1.,
            );
            label(
                f,
                &format!("album.row.d{row}"),
                &clock(track.duration_ms),
                [1128., y + 14., 47., 31.],
                15.,
                ROMAN,
                MUTED_GREEN,
                1.,
            );
            f.rect([687., y + 46., 489., 1.], color(MUTED_GREEN, 0.16));
            self.buttons
                .push(Button::new(rect, Action::Music(Control::Track(i))));
        }
        if items.is_empty() {
            label(
                f,
                "album.empty",
                "播放一首曲子后，就能在这里找到它。",
                [699., 239., 480., 45.],
                18.,
                SERIF,
                MUTED_GREEN,
                1.,
            );
        }
        if items.len() > VISIBLE {
            let h = SCROLL[3] * VISIBLE as f32 / items.len() as f32;
            let y = SCROLL[1] + (SCROLL[3] - h) * s.offset as f32 / (items.len() - VISIBLE) as f32;
            rounded_all_corners(f, [1183., y, 5., h], color([149, 171, 146], 1.), 2., 0.);
        }
    }
}
fn slider(f: &mut Frame, r: Rect, fraction: f32) {
    let width = r[2] * fraction.clamp(0., 1.);
    let y = r[1] + r[3] / 2.;
    f.rect([r[0], y - 1.5, r[2], 3.], color(SOFT, 0.35));
    f.rect([r[0], y - 1.5, width, 3.], color(CREAM, 1.));
    rounded_all_corners(
        f,
        [r[0] + width - 4., y - 4., 8., 8.],
        color(CREAM, 1.),
        4.,
        0.,
    );
}
#[derive(PartialEq)]
enum Transport {
    Play,
    Pause,
    Next,
    Previous,
}
fn transport(f: &mut Frame, x: f32, y: f32, kind: Transport, rgb: [u8; 3]) {
    let tint = color(rgb, 1.);
    if kind == Transport::Pause {
        for d in [-5., 2.] {
            f.rect([x + d, y - 8., 3., 16.], tint);
        }
    } else {
        let sign = if kind == Transport::Previous { -1. } else { 1. };
        for i in 0..12 {
            let h = 16. * (1. - i as f32 / 12.);
            f.rect([x + sign * (i as f32 - 5.), y - h / 2., 1.2, h], tint);
        }
        if kind != Transport::Play {
            line(f, [x + sign * 9., y - 8.], [x + sign * 9., y + 8.], tint);
        }
    }
}

#[cfg(test)]
mod touch_cancel_tests {
    use super::*;

    #[test]
    fn native_touch_cancel_drops_music_seek_but_release_keeps_the_requested_position() {
        let (mut ui, path) = super::super::tests::temporary_ui("music-touch-cancel");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::MusicRoom));
        let story = ui.director.snapshot();
        assert!(ui.audio.album_status().is_none(), "fixture must not play any audio");
        ui.cursor = (SEEK[0] + SEEK[2] * 0.75, SEEK[1] + SEEK[3] * 0.5);
        assert!(ui.start_music_drag());
        assert!(ui.music_room.pos > 0);
        ui.cancel_pointer_input();
        assert!(ui.music_room.drag.is_none());
        assert_eq!(ui.music_room.pos, 0,
            "cancel committed the pending seek instead of restoring the unstarted player");
        assert!(!ui.end_music_drag(), "a cancelled drag remained eligible for release");
        assert!(ui.start_music_drag());
        let requested = ui.music_room.pos;
        assert!(requested > 0 && ui.end_music_drag());
        assert_eq!(ui.music_room.pos, requested, "normal release lost its seek");
        assert_eq!(ui.director.snapshot(), story);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn native_touch_cancel_keeps_music_controls_that_already_apply_during_drag() {
        let (mut ui, path) = super::super::tests::temporary_ui("music-live-drag-cancel");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::MusicRoom));
        ui.cursor = (VOLUME[0] + VOLUME[2] * 0.75, VOLUME[1] + VOLUME[3] * 0.5);
        assert!(ui.start_music_drag());
        let volume = ui.music_room.volume;
        ui.cancel_pointer_input();
        assert!(ui.music_room.drag.is_none());
        assert_eq!(ui.music_room.volume, volume);
        ui.cursor = (SCROLL[0] + SCROLL[2] * 0.5, SCROLL[1] + SCROLL[3] * 0.75);
        assert!(ui.start_music_drag());
        let offset = ui.music_room.offset;
        ui.cancel_pointer_input();
        assert!(ui.music_room.drag.is_none());
        assert_eq!(ui.music_room.offset, offset);
        assert!(ui.audio.album_status().is_none());
        std::fs::remove_dir_all(path).unwrap();
    }
}
