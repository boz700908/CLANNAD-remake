use super::*;

pub(super) fn directory(f: &mut Frame, b: &mut Vec<Button>, s: &Timeline, engine: &Engine) {
    if !s.directory {
        return;
    }
    let w = s.left();
    f.rect([0., 64., w, s.bottom() - 64.], color(PANEL, 1.));
    f.rect([w - 1., 64., 1., s.bottom() - 64.], color(RULE, 1.));
    if s.explore.listing() {
        discovery::results(f, b, s, engine);
        return;
    }
    label(
        f,
        "tl-dir-title",
        "故事线",
        [12., 75., 95., 32.],
        19.,
        ink(TEXT),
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
    control(
        f,
        b,
        "tl-all",
        "全部路线",
        [10., 111., w - 21., 30.],
        Control::Route(None),
        s.browsing.is_none(),
        true,
    );
    label(
        f,
        "tl-book",
        if s.after { "After Story" } else { "学园篇" },
        [14., 149., w - 21., 24.],
        13.,
        ink(QUIET),
    );
    label(
        f,
        "tl-scene-header",
        "场景",
        [125., 149., 34., 24.],
        13.,
        ink(QUIET),
    );
    label(
        f,
        "tl-answer-header",
        "选项",
        [169., 149., 34., 24.],
        13.,
        ink(QUIET),
    );
    let area = [0., 175., w, s.bottom() - 205.];
    let total_y = s.bottom() - 30.;
    f.rect([10., total_y, w - 21., 1.], color(RULE, 1.));
    label(
        f,
        "tl-progress",
        "全部进度",
        [14., total_y + 5., 92., 23.],
        14.,
        ink(ACTIVE),
    );
    discovery::progress(f, "total", total_y, [0., total_y, w, 30.], s.explore.total);
    let row = s.directory_row();
    for (j, &id) in MAP.directory[s.after as usize].iter().enumerate() {
        let route = &MAP.routes[id];
        let y = 175. + j as f32 * row - s.directory_offset;
        let r = [7., y, w - 16., row];
        let Some(clip) = intersect(area, r) else {
            continue;
        };
        if s.browsing == Some(id) {
            f.rect(clip, color(mix(PANEL, route.ink, 0.14), 1.));
        }
        if route.rank == 0 {
            for edge in [y, y + row - 1.] {
                if edge >= area[1] && edge < total_y {
                    f.rect([8., edge, w - 17., 1.], color([85, 79, 78], 1.));
                }
            }
        }
        if y + row * 0.5 >= area[1] && y + row * 0.5 < total_y {
            f.rect([14., y + row * 0.5 - 1.5, 12., 3.], color(route.ink, 1.));
        }
        let current = id == MAP.route_ids[s.current];
        let size = if route.name.chars().count() > 6 {
            11.
        } else {
            13.
        };
        label(
            f,
            format!("tl-dir-{id}"),
            &route.name,
            [29., y + 5., 86., 24.],
            size,
            ink(if current || route.rank == 0 {
                route.ink
            } else {
                TEXT
            }),
        );
        f.text.last_mut().unwrap().clip = Some(clip);
        if current {
            if let Some(mark) = intersect(area, [5., y + 4., 3., row - 8.]) {
                f.rect(mark, color(route.ink, 1.));
            }
        }
        discovery::progress(f, &id.to_string(), y, clip, s.explore.counts[id]);
        hit(b, r, area, Control::Route(Some(id)));
    }
    let total = s.directory_height();
    if total > area[3] {
        let thumb = area[3] * area[3] / total;
        f.rect(
            [
                w - 5.,
                175. + s.directory_offset / total * area[3],
                2.,
                thumb,
            ],
            color(RULE, 1.),
        );
    }
}

pub(super) fn library(
    f: &mut Frame,
    b: &mut Vec<Button>,
    engine: &Engine,
    s: &mut Timeline,
    v: Rect,
) {
    let top = v[1] + 49.;
    let clip = [v[0], top, v[2], s.bottom() - top];
    let cols = ((v[2] - 20.) / 300.).floor().max(1.) as usize;
    let pitch = (v[2] - 28.) / cols as f32;
    let mut y = top + 6. - s.library_scroll;
    let mut col = 0;
    let mut day = None;
    for (j, section) in MAP.sections.iter().enumerate() {
        let parts: Vec<_> = section
            .parts
            .iter()
            .map(|&k| &MAP.passages[k])
            .filter(|p| MAP.on_route(p.nodes[0], s.browsing))
            .collect();
        let Some(&part) = parts.first() else {
            continue;
        };
        let first = part.nodes[0];
        let group = MAP.points[first].group;
        if day != Some(group) {
            if col != 0 {
                y += 114.;
                col = 0;
            }
            if y >= top - 3. && y < s.bottom() {
                label(
                    f,
                    format!("tl-group-{group}"),
                    &MAP.days[group].name,
                    [v[0] + 14., y, v[2] - 24., 29.],
                    18.,
                    ink(TEXT),
                );
            }
            y += 32.;
            day = Some(group);
        }
        let r = [v[0] + 14. + col as f32 * pitch, y, pitch - 9., 104.];
        col += 1;
        if col == cols {
            col = 0;
            y += 114.;
        }
        if !overlaps(r, clip) {
            continue;
        }
        let [x, y, w, h] = r;
        f.rect(r, color(PANEL, 1.));
        outline(f, r, 1., RULE);
        still(f, engine, s, section.scene, [x, y, 90., h]);
        let fs = 15.;
        label(
            f,
            format!("tl-lib-{j}"),
            &short(
                if s.hidden(section.scene) {
                    "未探索场景"
                } else {
                    caption(&MAP.nodes[section.scene].title)
                },
                w - 106.,
                fs,
            ),
            [x + 97., y + 7., w - 101., 26.],
            fs,
            ink(TEXT),
        );
        let mut groups: [Vec<usize>; 3] = Default::default();
        for part in &parts {
            for (group, ids) in [
                (0, part.together.clone()),
                (1, part.incoming.iter().map(|&n| MAP.route_ids[n]).collect()),
                (2, part.outgoing.iter().map(|&n| MAP.route_ids[n]).collect()),
            ] {
                for id in ids {
                    if !groups[group].contains(&id)
                        && (group == 0
                            || part.together.is_empty()
                            || MAP.route_ids[part.nodes[0]] != id)
                    {
                        groups[group].push(id);
                    }
                }
            }
        }
        let count = if parts.len() > 1 {
            format!("{} 个共通入口", parts.len())
        } else if part.nodes.len() > 1 {
            format!("{} 个连续节点", part.nodes.len())
        } else {
            String::new()
        };
        label(
            f,
            format!("tl-lib-count-{j}"),
            &count,
            [x + 97., y + 27., w - 103., 17.],
            11.,
            ink(QUIET),
        );
        let mut line_y = y + 45.;
        for (k, ids) in groups.iter().enumerate().filter(|(_, ids)| !ids.is_empty()) {
            let names = ids
                .iter()
                .map(|&id| MAP.routes[id].name.as_str())
                .collect::<Vec<_>>()
                .join("、");
            let text = format!("{}　{names}", ["共有", "汇入", "通往"][k]);
            label(
                f,
                format!("tl-lib-routes-{j}-{k}"),
                &short(&text, w - 103., 12.),
                [x + 97., line_y, w - 103., 18.],
                12.,
                ink(QUIET),
            );
            line_y += 17.;
        }
        hit(b, r, clip, Control::Passage(first));
    }
    if day.is_none() {
        label(
            f,
            "tl-empty",
            "这条故事线没有共通段落",
            [v[0] + 20., top + 12., 420., 32.],
            16.,
            ink(QUIET),
        );
    }
    s.library_height =
        (y + if col > 0 { 114. } else { 0. } + s.library_scroll + 12. - s.bottom()).max(0.);
    s.library_scroll = s.library_scroll.min(s.library_height);
}

fn detail_button(
    f: &mut Frame,
    b: &mut Vec<Button>,
    key: &str,
    name: &str,
    r: Rect,
    c: Control,
    enabled: bool,
) {
    f.rect(r, color([230, 233, 223], 1.));
    outline(f, r, 1., [184, 193, 179]);
    control(f, b, key, name, r, c, false, enabled);
    f.text.last_mut().unwrap().color = ink(if enabled { PAPER_INK } else { [108, 117, 110] });
}

fn detail_text(
    f: &mut Frame,
    buttons: &mut Vec<Button>,
    key: &str,
    text: &str,
    rect: Rect,
    size: f32,
) {
    label(
        f,
        key,
        &short(text, rect[2], size),
        rect,
        size,
        ink(PAPER_INK),
    );
    if cfg!(feature = "accessibility") {
        buttons.push(Button::named(
            format!("timeline/details/text/{key}"),
            text,
            rect,
            Action::Ignore,
        ));
    }
}
pub(super) fn details(
    f: &mut Frame,
    b: &mut Vec<Button>,
    engine: &Engine,
    s: &mut Timeline,
    i: usize,
    audio: &Audio,
    pointer: (f32, f32),
) {
    let p = &MAP.points[i];
    let y = s.bottom();
    let dx = s.right() - 1280.;
    let route = &MAP.routes[MAP.route_ids[i]];
    f.rect([0., y, s.right(), s.footer() - y], color(PAPER, 1.));
    f.rect([0., y, s.right(), 1.], color(RULE, 1.));
    let line = s.explore.line();
    let hidden_scene = s.hidden(i);
    let masked = hidden_scene && line.is_none();
    let picture = [17., y + 10., 144., 83.];
    if let Some(l) = line
        && let Some(n) = engine.node_by_id(&l.message)
    {
        let mut quads = archive::scene_picture(n, &l.stage.state, l.stage.now_ms, picture, 0.5);
        for q in &mut quads {
            q.thumbnail = q.texture != 0;
        }
        f.quads.extend(quads);
    } else if hidden_scene {
        discovery::unread(f, picture, true);
    } else {
        still(f, engine, s, i, picture);
    }
    let action = if masked {
        "进入剧情"
    } else if line.is_some() {
        "从这句继续"
    } else if !p.rows.is_empty() {
        "查看选项"
    } else {
        "从这里阅读"
    };
    // Keep the lower strip free for branch links and the dialogue preview.
    let read = [dx + 1076., y + 13., 143., 38.];
    let hover = contains(read, pointer);
    let green = if hover { [39, 91, 68] } else { [55, 105, 81] };
    rounded_all_corners(f, read, color(green, 1.), 7., 0.);
    let white = [255, 254, 243];
    f.styled_text(
        "tl-read",
        action,
        [dx + 1084., y + 20., 103., 24.],
        15.,
        ink(white),
        TextStyle {
            centered: true,
            ..Default::default()
        },
    );
    f.icon(
        [
            if hover { dx + 1192. } else { dx + 1189. },
            y + 23.,
            18.,
            18.,
        ],
        UiIcon::Forward,
        color(white, 1.),
    );
    b.push(Button::named(
        "timeline/details/read",
        action,
        read,
        Action::Timeline(Control::Read),
    ));
    let close = [dx + 1230., y + 14., 36., 36.];
    if contains(close, pointer) {
        rounded_all_corners(f, close, color([223, 231, 219], 1.), 18., 0.);
    }
    f.icon(
        [dx + 1239., y + 23., 18., 18.],
        UiIcon::Close,
        color([86, 115, 98], 1.),
    );
    b.push(Button::named(
        "timeline/details/close",
        "关闭详情",
        close,
        Action::Timeline(Control::Blank),
    ));
    if masked {
        label(
            f,
            "tl-detail-meta",
            "防剧透已开启",
            [180., y + 4., 545., 21.],
            13.,
            ink(PAPER_INK),
        );
        label(
            f,
            "tl-detail-title",
            "未探索场景",
            [180., y + 24., 700., 32.],
            21.,
            ink(PAPER_INK),
        );
        label(
            f,
            "tl-hidden-detail",
            "阅读后显示场景内容",
            [180., y + 61., 700., 32.],
            16.,
            ink(PAPER_INK),
        );
        return;
    }
    let saved = s.explore.saved(i);
    let favorite = match (saved, line.is_some()) {
        (true, true) => "取消收藏台词",
        (false, true) => "收藏台词",
        (true, false) => "取消收藏场景",
        (false, false) => "收藏场景",
    };
    let star = [dx + 921., y + 13., 144., 38.];
    let hover = contains(star, pointer);
    if hover {
        rounded_all_corners(f, star, color([223, 231, 219], 1.), 7., 0.);
    }
    let x = if saved { dx + 931. } else { dx + 946. };
    let fill = if saved {
        Some([214, 156, 66])
    } else {
        hover.then_some([234, 202, 141])
    };
    discovery::star(f, [x, y + if hover { 21. } else { 23. }, 18., 18.], fill);
    f.text(
        "tl-favorite",
        favorite,
        [x + 24., y + 20., 109., 24.],
        15.,
        ink(if saved { [128, 88, 23] } else { PAPER_INK }),
    );
    b.push(Button::named(
        "timeline/details/favorite",
        favorite,
        star,
        Action::Timeline(Control::Favorite),
    ));
    let entry = engine.node_by_id(&MAP.nodes[i].entry_message);
    let voice = if let Some(l) = line {
        l.voice.as_ref()
    } else {
        entry.and_then(|n| n.voice.as_ref())
    };
    if let Some(id) = voice {
        let rect = [dx + 877., y + 15., 34., 34.];
        let playing = audio.previewing_clip(id);
        if playing || contains(rect, pointer) {
            rounded_all_corners(f, rect, color([212, 227, 213], 1.), 17., 0.);
        }
        rounded_all_corners(f, rect, color([172, 189, 174], 1.), 17., 1.);
        let icon = if playing {
            UiIcon::Stop
        } else {
            UiIcon::Listen
        };
        f.icon([dx + 885., y + 23., 18., 18.], icon, color(PAPER_INK, 1.));
        if crate::audio::voice_available(id).unwrap_or(false) {
            b.push(Button::named(
                "timeline/details/voice",
                if playing {
                    "停止语音"
                } else {
                    "播放语音"
                },
                rect,
                Action::HistoryVoice(id.clone()),
            ));
        } else if cfg!(feature = "accessibility") {
            b.push(Button::disabled("timeline/details/voice", "播放语音", rect));
        }
    }
    let status = if i == s.current {
        "当前位置"
    } else if s.bookmarks.contains_key(&i) {
        "已走过"
    } else {
        "未走过"
    };
    label(
        f,
        "tl-detail-meta",
        &format!(
            "{} · {} · {} · {status}",
            if route.after {
                "After Story"
            } else {
                "学园篇"
            },
            MAP.days[p.group].name,
            route.name
        ),
        [180., y + 4., 545., 21.],
        13.,
        ink(PAPER_INK),
    );
    detail_text(
        f,
        b,
        "tl-detail-title",
        if hidden_scene {
            "收藏台词"
        } else if MAP.nodes[i].accessible_title.is_empty() {
            &MAP.nodes[i].title
        } else {
            &MAP.nodes[i].accessible_title
        },
        [180., y + 24., 685., 32.],
        21.,
    );
    f.text
        .last_mut()
        .unwrap()
        .set_fixed_font(crate::ui::extras::SERIF);
    if let Some(l) = line {
        let (speaker, content) = l.caption(engine);
        detail_text(
            f,
            b,
            "tl-line-preview",
            &format!("{speaker}　{content}"),
            [180., y + 61., 1060., 32.],
            16.,
        );
        return;
    }
    let mut links: Vec<(String, Control)> = Vec::new();
    let mut add = |prefix: &str, target: usize| {
        links.push((
            format!(
                "{prefix}{} · {}",
                MAP.routes[MAP.route_ids[target]].name,
                if s.hidden(target) {
                    "未探索场景"
                } else {
                    caption(&MAP.nodes[target].accessible_title)
                }
            ),
            Control::Target(target),
        ));
    };
    if let Some((n, j)) = s.pinned.filter(|(n, _)| *n == i) {
        let row = &MAP.points[n].rows[j];
        for &t in &row.targets {
            add("去向 · ", t);
        }
        for &t in &row.returns {
            add("汇回 · ", t);
        }
    } else {
        for &t in &p.returns {
            add("从此汇入 · ", t);
        }
        for &t in &p.enters {
            add("分出自 · ", t);
        }
        if let Some(k) = p.passage {
            let part = &MAP.passages[k];
            for &t in &part.incoming {
                add("汇入 · ", t);
            }
            for &t in &part.outgoing {
                add("通往 · ", t);
            }
            for &t in &part.nodes {
                if t != i {
                    add("同段 · ", t);
                }
            }
            if let Some(section) = MAP.sections.iter().find(|s| s.parts.contains(&k)) {
                for &p in &section.parts {
                    if p != k {
                        add("共通入口 · ", MAP.passages[p].nodes[0]);
                    }
                }
            }
            if !part.together.is_empty() {
                let names = part
                    .together
                    .iter()
                    .map(|&r| MAP.routes[r].name.as_str())
                    .collect::<Vec<_>>()
                    .join("、");
                label(
                    f,
                    "tl-detail-shared",
                    &format!("共用 · {names}"),
                    [601., y + 4., 264., 22.],
                    13.,
                    ink(PAPER_INK),
                );
            }
        }
        for &t in &MAP.stops[p.stop].nodes {
            if t != i && s.visible[t] {
                add("同处入口 · ", t);
            }
        }
        for (j, row) in p.rows.iter().enumerate() {
            links.push((
                MAP.nodes[i].options[row.option].text.clone(),
                Control::Answer(i, j),
            ));
        }
    }
    if links.is_empty()
        && let Some(node) = entry
    {
        detail_text(
            f,
            b,
            "tl-scene-preview",
            &format!("{}　{}", node.speaker, node.text),
            [180., y + 61., 1060., 32.],
            16.,
        );
    }
    let pages = links.len().div_ceil(4).max(1);
    s.detail_page = s.detail_page.min(pages - 1);
    for (j, (text, c)) in links.iter().skip(s.detail_page * 4).take(4).enumerate() {
        detail_button(
            f,
            b,
            &format!("tl-detail-link-{j}"),
            &short(text, 205., 16.),
            [180. + j as f32 * 224., y + 62., 218., 31.],
            c.clone(),
            true,
        );
        if let Some(button) = b.last_mut() {
            button.semantic = Some((format!("timeline/details/link/{c:?}"), text.clone()));
        }
    }
    if pages > 1 {
        detail_button(
            f,
            b,
            "tl-detail-prev",
            "‹",
            [s.right() - 188., y + 62., 34., 31.],
            Control::DetailPage(-1),
            s.detail_page > 0,
        );
        label(
            f,
            "tl-detail-page",
            &format!("{} / {pages}", s.detail_page + 1),
            [s.right() - 148., y + 66., 70., 25.],
            13.,
            ink([82, 103, 90]),
        );
        detail_button(
            f,
            b,
            "tl-detail-next",
            "›",
            [s.right() - 72., y + 62., 34., 31.],
            Control::DetailPage(1),
            s.detail_page + 1 < pages,
        );
    }
}
