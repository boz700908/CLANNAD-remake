//! Reading order and text ownership for the controls the game actually draws.
use super::*;

pub(super) fn foreground_text(frame: &Frame, start: usize) -> impl Iterator<Item = &crate::render::Text> {
    frame.text.iter().skip(start).filter(|text| !text.id.starts_with("menu_outgoing_"))
}

/// Only the captions actually used as page/section headings are announced on
/// entry. A suffix such as `.subtitle` is not a semantic role for arbitrary text.
pub(super) fn heading_level(view: View, id: &str) -> Option<u8> {
    if id == "panel_heading" {
        return Some(0);
    }
    let level = match view {
        View::Settings | View::Fonts => match id {
            "settings_subtitle" | "audition_heading" | "voice_heading" | "touch_heading"
            | "system_heading" | "pc_pad_heading" | "pc_mapping_heading" => 1,
            "color_heading" => 0,
            _ => return None,
        },
        View::LegacyImport => match id {
            "import.heading" | "import.review" | "transfer.heading" => 0,
            _ => return None,
        },
        View::Extras if id == "extras.heading" => 0,
        View::Timeline if id == "tl-title" => 0,
        View::MusicRoom if matches!(id, "album.header" | "album.en") => 0,
        View::CgGallery if id == "album.name" => 0,
        View::Achievements if matches!(id, "ach.title" | "ach.title.english") => 0,
        View::Credits => match id {
            "staff_Staff" | "staff_制作人员" => 0,
            "staff_原作主创" | "staff_简体中文翻译" => 1,
            _ => return None,
        },
        _ => return None,
    };
    Some(level)
}

pub(super) fn screen_order(targets: &mut [Target], visible_list_top: Option<f32>) {
    // Virtual lists keep their model order while scrolling. Sorting their
    // offscreen rows among unrelated controls would move headings between rows.
    let history_row = |target: &Target| {
        let mut pieces = target.id.split('/');
        (pieces.next() == Some("history"))
            .then(|| pieces.next()?.parse::<usize>().ok())
            .flatten()
            .filter(|_| {
                target.id.ends_with("/text")
                    || target.id.ends_with("/voice")
                    || target.id.ends_with("/jump")
                    || target.id.ends_with("/favorite")
            })
    };
    let list = |target: &Target| match &target.action {
        Action::Gallery(cg_gallery::Control::Group(_)) => Some(0u8),
        Action::Music(music_room::Control::Track(_)) => Some(1),
        Action::Achievement(achievements::Control::Pick(_)) => Some(2),
        Action::SelectVoice(_) => Some(3),
        _ if history_row(target).is_some() => Some(4u8),
        _ => None,
    };
    let mut blocks: Vec<(Option<u8>, Rect, Vec<Target>)> = Vec::new();
    for target in targets.iter() {
        let kind = list(target);
        if let Some(block) =
            kind.and_then(|kind| blocks.iter_mut().find(|block| block.0 == Some(kind)))
        {
            block.2.push(target.clone());
        } else {
            blocks.push((kind, target.rect, vec![target.clone()]));
        }
    }
    for (kind, rect, _) in &mut blocks {
        if kind.is_some()
            && let Some(top) = visible_list_top
        {
            rect[1] = top;
        }
    }
    for (kind, _, items) in &mut blocks {
        if *kind == Some(3) {
            items.sort_by_key(|target| {
                if let Action::SelectVoice(index) = target.action {
                    index
                } else {
                    usize::MAX
                }
            });
        }
        if *kind == Some(4) {
            items.sort_by_key(|target| {
                let mut pieces = target.id.split('/');
                let index = pieces
                    .nth(1)
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(usize::MAX);
                let rank = if target.id.ends_with("/text") {
                    0
                } else if target.id.ends_with("/voice") {
                    1
                } else if target.id.ends_with("/jump") {
                    2
                } else {
                    3
                };
                (index, rank)
            });
        }
    }
    blocks.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]).then(a.1[0].total_cmp(&b.1[0])));
    let mut row = 0;
    while row < blocks.len() {
        let end = (row + 1..blocks.len())
            .find(|&index| blocks[index].1[1] - blocks[row].1[1] > 18.)
            .unwrap_or(blocks.len());
        blocks[row..end].sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        row = end;
    }
    for (target, ordered) in targets
        .iter_mut()
        .zip(blocks.into_iter().flat_map(|block| block.2))
    {
        *target = ordered;
    }
}

pub(super) fn owns_text(target: &Target, text: &crate::render::Text) -> bool {
    if text.id.starts_with("menu_outgoing_") { return false; }
    if let Some(owner) = &text.accessible_owner {
        return owner == &target.id;
    }
    match &target.action {
        Action::FontDropdown(font) => return text.id == "font_family_label"
            || text.id == format!("font_selector{}", font.index())
            || text.id == "font_arrow",
        Action::SelectFont(..) => return ["label", "alias", "sample"].iter()
            .any(|suffix| text.id == format!("{}/{suffix}", target.id)),
        Action::OpenFontColor(_) => return text.id == target.id,
        Action::FontScope(all) => return text.id == format!("font_scope{all}")
            || (*all && text.id == "font_search_all"),
        Action::FontSearch => return text.id == "font_search",
        Action::ReviewSearch => return text.id == "review_query",
        Action::ReturnFromSettings => return matches!(text.id.as_str(), "settings_return" | "settings_return_key"),
        Action::RequestReset(scope) => {
            use settings_input::ResetScope;
            return text.id == match scope {
                ResetScope::Page(_) => "settings_page_reset",
                ResetScope::All => "settings_reset",
                ResetScope::Character(_) => "voice_restore",
                ResetScope::Bindings => "reset_bindings",
            };
        }
        _ => {}
    }
    if target.id == "back" {
        return text.id == "album.back" || text.id == "back";
    }
    if let Some(index) = target
        .id
        .strip_prefix("history/")
        .and_then(|tail| tail.split('/').next())
        .and_then(|index| index.parse::<usize>().ok())
    {
        // Only a row's text stop owns its speaker and its two language lines.
        // Geometric overlap must never put a speaker on a voice/jump button.
        return target.id.ends_with("/text")
            && (text.id == format!("history_name{index}")
                || text.id == format!("history_text{index}")
                || text.id == format!("history_text{index}.secondary"));
    }
    if target.id == "play/body" {
        // The speaker badge is the first line of the same正文 control. Keep it
        // out of generic screen-text sorting during touch exploration.
        return text.id == "speaker" || text.id.starts_with("dialogue");
    }
    if let Some(index) = target.id.strip_prefix("timeline/result/") {
        return text.id == format!("tl-meta-{index}") || text.id == format!("tl-result-{index}");
    }
    if let Some(id) = target.id.strip_prefix("timeline/details/text/") {
        return text.id == id;
    }
    if target.id.starts_with("timeline/details/link/") {
        return text.id.starts_with("tl-detail-link-")
            && contains(
                target.rect,
                (
                    text.rect[0] + text.rect[2] * 0.5,
                    text.rect[1] + text.rect[3] * 0.5,
                ),
            );
    }
    if target.id.starts_with("timeline/graph/") {
        if target.id == "timeline/graph/status" {
            return matches!(text.id.as_str(), "tl-count" | "tl-node-word" | "tl-visited");
        }
        let Some(key) = target.id.strip_prefix("timeline/graph/") else {
            return false;
        };
        if let Some((index, row)) = key.split_once("/answer/") {
            return [
                format!("tl-answer-{index}-{row}"),
                format!("tl-dest-{index}-{row}"),
                format!("tl-picked-{index}-{row}"),
            ]
            .contains(&text.id);
        }
        if key.ends_with("/fold") {
            return false;
        }
        if key.ends_with("/focus") {
            return false;
        }
        let option_text = ["tl-answer-", "tl-dest-", "tl-picked-"]
            .iter()
            .any(|prefix| text.id.starts_with(prefix));
        // Option rows have their own actions inside a scene card. Keep their
        // text with that row instead of also appending it to the parent card.
        return (!option_text || target.id.contains("/answer/"))
            && [
                "tl-card-",
                "tl-line-",
                "tl-question-",
                "tl-shared-",
                "tl-lib-",
            ]
            .iter()
            .any(|prefix| text.id.starts_with(prefix))
            && contains(
                target.rect,
                (
                    text.rect[0] + text.rect[2] * 0.5,
                    text.rect[1] + text.rect[3] * 0.5,
                ),
            );
    }
    if let Action::SettingsShortcut(index) = target.action {
        return text.id == format!("shortcut_title{index}")
            || text.id == format!("shortcut_empty{index}");
    }
    if let Some(slot) = target.id.strip_prefix("archive/slot/") {
        // Slot numbers, dates, previews and timestamps belong to that one card.
        return text.id.starts_with(&format!("slot_{slot}_"));
    }
    if let Action::Achievement(achievements::Control::Pick(id)) = target.action {
        return text.id == format!("ach.row.{id}")
            || text.id.starts_with(&format!("ach.row.{id}."));
    }
    if target.id == "achievement/details" {
        return text.id.starts_with("ach.detail.");
    }
    if target.id == "timeline/search" && text.id == "tl-search" {
        return true;
    }
    if matches!(target.action, Action::Music(music_room::Control::Track(_)))
        && !text.id.starts_with("album.row.")
    {
        return false;
    }
    if matches!(
        target.action,
        Action::Gallery(cg_gallery::Control::Group(_))
    ) && !(text.id.starts_with("album.g") || text.id.starts_with("album.s"))
    {
        return false;
    }
    let widget = target
        .id
        .strip_prefix("settings/choice/")
        .unwrap_or(&target.id);
    let related_label = text.id == Ui::settings_control_label_id(widget);
    target.id == text.id
        || target.id.strip_suffix("_slider") == Some(text.id.as_str())
        || text.id.strip_suffix("_value") == Some(widget)
        || text.id.strip_suffix("_label") == Some(widget)
        || text.id.strip_suffix("_heading") == Some(widget)
        || related_label
        || (matches!(
            target.action,
            Action::Slider(settings_input::SliderTarget::FontSize(_))
        ) && matches!(
            text.id.as_str(),
            "font_size_label" | "font_size_default" | "font_size_min" | "font_size_max"
        ))
        || (target.id == "review/weekdays" && text.id.starts_with("review_weekday"))
        || (target.id.starts_with("fonts/choose/") && text.id == "font_family_label")
        || (target.id == "import/source"
            && matches!(text.id.as_str(), "import.source" | "import.path"))
        || (!matches!(
            target.action,
            Action::Ignore | Action::Slider(_) | Action::Timeline(_)
        ) && target.rect[2] > 0.
            && target.rect[3] > 0.
            && contains(
                target.rect,
                (
                    text.rect[0] + text.rect[2] * 0.5,
                    text.rect[1] + text.rect[3] * 0.5,
                ),
            ))
        || (text.id == "archive_shortcut"
            && contains(
                target.rect,
                (
                    text.rect[0] + text.rect[2] * 0.5,
                    text.rect[1] + text.rect[3] * 0.5,
                ),
            ))
}

pub(super) fn merge_text(target: &mut Target, text: &crate::render::Text) {
    let name = clannad_remake::accessibility::speech::clean(&text.value);
    target.name = clannad_remake::accessibility::speech::clean(&target.name);
    let shortened = (name.ends_with('…') || name.ends_with("..."))
        && target.name.contains(name.trim_end_matches(['…', '.', ' ']));
    let fragments = name
        .split(['，', '·', '、'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let already_present = target.id.starts_with("timeline/")
        && !fragments.is_empty()
        && fragments.iter().all(|fragment| {
            target
                .name
                .contains(fragment.trim_end_matches(['…', '.', ' ']))
        });
    let letters = |value: &str| {
        value
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect::<String>()
    };
    if !name.is_empty()
        && name.chars().any(char::is_alphanumeric)
        && !target.name.contains(&name)
        && !shortened
        && !already_present
        && !letters(&target.name).contains(&letters(&name))
    {
        if !target.name.is_empty() {
            target.name.push('，');
        }
        target.name.push_str(&name);
    }
    let [x, y, w, h] = target.rect;
    let left = x.min(text.rect[0]);
    let top = y.min(text.rect[1]);
    target.rect = [
        left,
        top,
        (x + w).max(text.rect[0] + text.rect[2]) - left,
        (y + h).max(text.rect[1] + text.rect[3]) - top,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_caption_owner_survives_animation_and_excludes_overlapping_widgets() {
        let target = Target {
            id: "updates/Check".into(), name: "检查更新".into(),
            rect: [100., 100., 200., 80.], action: Action::Back,
        };
        let mut frame = Frame::default();
        frame.text("caption", "检查更新", [700., 600., 100., 30.], 18., [255; 4]);
        frame.text[0].accessible_owner = Some(target.id.clone());
        assert!(owns_text(&target, &frame.text[0]));
        frame.text[0].rect = [110., 110., 100., 30.];
        frame.text[0].accessible_owner = Some("updates/Other".into());
        assert!(!owns_text(&target, &frame.text[0]));
    }
    #[test]
    fn screen_rows_keep_cards_together_and_controls_follow_their_visible_positions() {
        let mut targets = vec![
            Target {
                id: "footer".into(),
                name: "返回".into(),
                rect: [100., 606., 80., 42.],
                action: Action::Back,
            },
            Target {
                id: "second".into(),
                name: "第二张卡片".into(),
                rect: [374., 144., 258., 209.],
                action: Action::Ignore,
            },
            Target {
                id: "first".into(),
                name: "第一张卡片".into(),
                rect: [100., 144., 258., 209.],
                action: Action::Ignore,
            },
            Target {
                id: "page".into(),
                name: "第1页".into(),
                rect: [762., 80., 40., 50.],
                action: Action::Ignore,
            },
            Target {
                id: "hint".into(),
                name: "提示".into(),
                rect: [312., 79., 395., 28.],
                action: Action::Ignore,
            },
        ];
        screen_order(&mut targets, None);
        assert_eq!(
            targets.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["hint", "page", "first", "second", "footer"]
        );
    }
    #[test]
    fn same_text_on_another_card_is_not_owned_by_this_card() {
        let target = Target {
            id: "archive/slot/1".into(),
            name: "存档01".into(),
            rect: [100., 144., 258., 209.],
            action: Action::Save(1),
        };
        let mut frame = Frame::default();
        frame.text("slot_1_number", "01", [116., 145., 32., 27.], 16., [255; 4]);
        frame.text("slot_2_number", "02", [390., 145., 32., 27.], 16., [255; 4]);
        assert!(owns_text(&target, &frame.text[0]));
        assert!(!owns_text(&target, &frame.text[1]));
    }
}
