use super::*;
use explore::{Filter, Progress, RESULT_HEIGHT};

const JADE: [u8; 3] = [55, 118, 94];
const GOLD: [u8; 3] = [150, 106, 45];
const HOVER: [u8; 3] = [223, 231, 219];

pub(super) fn unread(f: &mut Frame, [x, y, w, h]: Rect, paper: bool) {
    let (bg, book, ribbon) = if paper {
        ([223, 229, 219], [81, 110, 103], [174, 128, 53])
    } else {
        ([53, 59, 77], [187, 201, 223], [239, 208, 153])
    };
    f.rect([x, y, w, h], color(bg, 1.));
    let size = (h * 0.62).min(w * 0.4).min(72.);
    let r = [x + (w - size) / 2., y + (h - size) / 2., size, size];
    f.icon(r, UiIcon::Book, color(book, 1.));
    f.icon(r, UiIcon::Ribbon, color(ribbon, 1.));
}

pub(super) fn star(f: &mut Frame, r: Rect, fill: Option<[u8; 3]>) {
    if let Some(rgb) = fill {
        f.icon(r, UiIcon::StarFill, color(rgb, 1.));
    }
    f.icon(r, UiIcon::Star, color(GOLD, 1.));
}

fn search_field(f: &mut Frame, b: &mut Vec<Button>, s: &Timeline, pointer: (f32, f32)) {
    let e = &s.explore;
    let r = e.search_rect();
    let [x, y, w, h] = r;
    let trigger = [x, y, h, h];
    let hover = contains(trigger, pointer);
    let open = w > h;
    if open {
        let edge = if e.focused { JADE } else { [170, 184, 169] };
        rounded_all_corners(
            f,
            r,
            color([255, 254, 249], if e.focused { 1. } else { 0.65 }),
            h / 2.,
            0.,
        );
        rounded_all_corners(
            f,
            r,
            color(edge, 1.),
            h / 2.,
            if e.focused { 1.5 } else { 1. },
        );
        b.push(Button::named(
            "timeline/search",
            "搜索场景、人物或台词",
            r,
            Action::Timeline(Control::Search),
        ));
    } else if hover {
        rounded_all_corners(f, trigger, color(HOVER, 1.), h / 2., 0.);
    }
    let d = if hover && !open { 22. } else { 20. };
    let pad = (h - d) / 2.;
    f.icon(
        [x + pad, y + pad, d, d],
        UiIcon::Search,
        color(if hover || open { JADE } else { PAPER_INK }, 1.),
    );
    b.push(Button::named(
        "timeline/search",
        "搜索场景、人物或台词",
        trigger,
        Action::Timeline(Control::SearchIcon),
    ));
    if w < 82. {
        return;
    }
    let placeholder = e.query.is_empty() && e.composing.is_empty();
    let value = if placeholder {
        "搜索场景、人物或台词".to_owned()
    } else {
        let mut value = if e.select_all && !e.composing.is_empty() {
            String::new()
        } else {
            e.query.clone()
        };
        value.push_str(&e.composing);
        if e.focused && !e.select_all {
            value.push('│');
        }
        // Keep the caret and IME preedit visible, even at the 80 character limit.
        let limit = 18;
        value
            .chars()
            .skip(value.chars().count().saturating_sub(limit))
            .collect()
    };
    let clip = [
        x + h,
        y + 7.,
        w - h - if e.query.is_empty() { 10. } else { 36. },
        24.,
    ];
    if e.select_all && e.composing.is_empty() {
        rounded_all_corners(f, clip, color([205, 229, 213], 1.), 3., 0.);
    }
    if placeholder && e.focused {
        f.rect([x + h - 2., y + 10., 1., 17.], color(JADE, 1.));
    }
    // Clip the full line during the slide instead of rewrapping every frame.
    f.text(
        "tl-search",
        &value,
        [clip[0], clip[1], 320., clip[3]],
        15.,
        ink(if placeholder {
            [99, 117, 105]
        } else {
            PAPER_INK
        }),
    );
    f.text.last_mut().unwrap().clip = Some(clip);
    if !e.query.is_empty() {
        let erase = [x + w - h, y, h, h];
        let bg = if contains(erase, pointer) {
            [210, 224, 210]
        } else {
            [224, 232, 220]
        };
        rounded_all_corners(
            f,
            [erase[0] + 8., y + 8., 21., 21.],
            color(bg, 1.),
            10.5,
            0.,
        );
        f.icon(
            [erase[0] + 11.5, y + 11.5, 14., 14.],
            UiIcon::Close,
            color(PAPER_INK, 1.),
        );
        b.push(Button::named(
            "timeline/search/erase",
            "清除搜索",
            erase,
            Action::Timeline(Control::EraseQuery),
        ));
    }
}

pub(super) fn toolbar(
    f: &mut Frame,
    b: &mut Vec<Button>,
    s: &Timeline,
    pointer: (f32, f32),
    back: &str,
) {
    search_field(f, b, s, pointer);
    let e = &s.explore;
    for (key, text, x, width, active, action) in [
        (
            "tl-unfinished",
            "未选完",
            820.,
            90.,
            e.filter == Filter::Unfinished,
            Control::Unfinished,
        ),
        (
            "tl-favorites",
            "收藏",
            924.,
            76.,
            e.filter == Filter::Favorites,
            Control::Favorites,
        ),
    ] {
        let rect = [x, 13., width, 38.];
        let hover = contains(rect, pointer);
        let icon = [x + 10., if hover { 21. } else { 23. }, 18., 18.];
        if matches!(action, Control::Unfinished) {
            f.icon(icon, UiIcon::Fork, color(JADE, 1.));
        } else {
            star(f, icon, (active || hover).then_some([234, 202, 141]));
        }
        f.text(
            key,
            text,
            [x + 34., 20., width - 36., 24.],
            15.,
            ink(if active || hover { JADE } else { PAPER_INK }),
        );
        b.push(Button::named(
            key,
            format!("{text}，{}", if active { "开启" } else { "关闭" }),
            rect,
            Action::Timeline(action),
        ));
        let mid = x + width / 2.;
        if active || hover {
            let half = (width / 2. - 9.) * if active { 1. } else { 0.62 };
            f.rect(
                [mid - half, 49., half * 2., 2.],
                color(JADE, if active { 1. } else { 0.5 }),
            );
        }
        if active {
            for (a, rgb) in [(5., PAPER), (3., JADE)] {
                f.rect([mid - a, 50. - a, a * 2., a * 2.], color(rgb, 1.));
                let q = f.quads.last_mut().unwrap();
                q.rotation = std::f32::consts::FRAC_PI_4;
                q.pivot = [mid, 50.];
            }
        }
    }
    let shield = [1014., 13., 111., 38.];
    let hover = contains(shield, pointer);
    f.text(
        "tl-shield",
        "防剧透",
        [1026., 20., 51., 24.],
        15.,
        ink(if hover { JADE } else { PAPER_INK }),
    );
    if hover {
        rounded_all_corners(f, [1077., 19., 40., 25.], color(JADE, 0.10), 12.5, 0.);
    }
    let t = crate::ui::extras::smooth(e.shield_phase);
    let track = mix([152, 169, 157], [82, 139, 112], t);
    rounded_all_corners(f, [1080.5, 22.5, 33., 18.], color(track, 1.), 9., 0.);
    rounded_all_corners(
        f,
        [1083.5 + 15. * t, 25.5, 12., 12.],
        color([255, 251, 233], 1.),
        6.,
        0.,
    );
    b.push(Button::named(
        "timeline/shield",
        format!("防剧透，{}", if e.shield { "开启" } else { "关闭" }),
        shield,
        Action::Timeline(Control::Shield),
    ));

    let exit = [1130., 12., 146., 40.];
    let hover = contains(exit, pointer);
    let rgb = if hover { JADE } else { PAPER_INK };
    let start = 1244. - back.chars().count() as f32 * 12.;
    f.rect(
        [(start - 51.).max(1130.), 23., 1., 17.],
        color([170, 183, 169], 1.),
    );
    let cx = start - if hover { 19. } else { 16. };
    f.icon([cx - 8., 23.5, 16., 16.], UiIcon::Forward, color(rgb, 1.));
    let q = f.quads.last_mut().unwrap();
    q.rotation = std::f32::consts::PI;
    q.pivot = [cx, 31.5];
    label(
        f,
        "tl-back",
        back,
        [start, 19., 1280. - start, 26.],
        16.,
        ink(rgb),
    );
    b.push(Button::named(
        "timeline/back",
        back,
        exit,
        Action::Timeline(Control::Exit),
    ));
}

pub(super) fn progress(f: &mut Frame, id: &str, y: f32, clip: Rect, count: Progress) {
    let options = if count.options == 0 {
        "—".into()
    } else {
        format!("{}/{}", count.tried, count.options)
    };
    for (j, (x, width, text)) in [
        (111., 53., format!("{}/{}", count.seen, count.scenes)),
        (164., 37., options),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = [x, y + 7., width, 19.];
        let size = (width / (text.len() as f32 * 0.59)).clamp(9., 12.);
        f.styled_text(
            format!("tl-count-{id}-{j}"),
            &text,
            rect,
            size,
            ink(ACTIVE),
            TextStyle {
                centered: true,
                ..Default::default()
            },
        );
        f.text.last_mut().unwrap().clip = Some(clip);
    }
}

pub(super) fn results(f: &mut Frame, b: &mut Vec<Button>, s: &Timeline, engine: &Engine) {
    let e = &s.explore;
    let w = s.left();
    let title = match e.filter {
        Filter::All => "搜索结果",
        Filter::Favorites => "我的收藏",
        Filter::Unfinished => "未选完的分支",
    };
    control(
        f,
        b,
        "tl-results-back",
        "←",
        [5., 73., 29., 30.],
        Control::ClearSearch,
        false,
        true,
    );
    label(f, "tl-results", title, [36., 76., 98., 26.], 15., ink(TEXT));
    label(
        f,
        "tl-results-count",
        &e.results.len().to_string(),
        [137., 78., 36., 24.],
        12.,
        ink(ACTIVE),
    );
    control(
        f,
        b,
        "tl-hide-directory",
        "‹",
        [w - 34., 75., 25., 26.],
        Control::Directory,
        false,
        true,
    );
    let area = s.results_rect();
    if e.shield {
        let top = area[1] + area[3];
        f.rect([0., top, w - 1., 1.], color(RULE, 1.));
        label(
            f,
            "tl-shield-note",
            "已隐藏未探索的剧情",
            [14., top + 11., w - 24., 22.],
            13.,
            ink(QUIET),
        );
    }
    let start = (e.scroll / RESULT_HEIGHT) as usize;
    for (index, hit_info) in e.results.iter().enumerate().skip(start) {
        let i = hit_info.node;
        let y = area[1] + index as f32 * RESULT_HEIGHT - e.scroll;
        let r = [5., y, w - 11., RESULT_HEIGHT];
        let Some(clip) = intersect(area, r) else {
            break;
        };
        if e.highlight == Some(index) {
            f.rect(clip, color([61, 74, 91], 1.));
            f.rect([clip[0], clip[1], 2., clip[3]], color(ACTIVE, 1.));
        }
        if let Some(border) = intersect(area, [10., y + r[3] - 1., w - 21., 1.]) {
            f.rect(border, color(RULE, 1.));
        }
        let date = &MAP.days[MAP.points[i].group].name;
        let route = &MAP.routes[MAP.route_ids[i]];
        let (meta, title) = if let Some(line) = hit_info.line.and_then(|j| e.line_at(j)) {
            let (speaker, text) = line.caption(engine);
            (format!("{date} · 台词 · {speaker}"), text)
        } else if s.hidden(i) {
            ("防剧透".into(), "未探索场景".into())
        } else {
            let tag = match e.filter {
                Filter::Unfinished => format!("剩余 {} 项", e.remaining(i)),
                Filter::Favorites => "场景".to_string(),
                _ => route.name.clone(),
            };
            (format!("{date} · {tag}"), MAP.nodes[i].title.clone())
        };
        label(
            f,
            format!("tl-meta-{index}"),
            &short(&meta, 177., 12.),
            [13., y + 5., 179., 19.],
            12.,
            ink(QUIET),
        );
        f.text.last_mut().unwrap().clip = Some(clip);
        label(
            f,
            format!("tl-result-{index}"),
            &short(&title, 177., 15.),
            [13., y + 23., 179., 26.],
            15.,
            ink(TEXT),
        );
        f.text.last_mut().unwrap().clip = Some(clip);
        if let Some(rect) = intersect(r, area) {
            b.push(Button::named(
                format!("timeline/result/{index}"),
                format!("{meta}，{title}"),
                rect,
                Action::Timeline(Control::Result(index)),
            ));
        }
    }
    let height = RESULT_HEIGHT * e.results.len() as f32;
    if height > area[3] {
        let thumb = (area[3] * area[3] / height).max(18.);
        let pos = e.scroll / (height - area[3]) * (area[3] - thumb);
        f.rect([w - 5., area[1] + pos, 2., thumb], color(QUIET, 0.72));
    }
    if e.results.is_empty() {
        let message = if !e.query.trim().is_empty() {
            "没有匹配的场景"
        } else if e.filter == Filter::Favorites {
            "还没有收藏"
        } else {
            "所有分支均已选完"
        };
        label(
            f,
            "tl-empty-results",
            message,
            [15., 127., 180., 27.],
            15.,
            ink(QUIET),
        );
    }
}
