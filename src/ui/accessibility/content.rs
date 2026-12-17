//! Once-only semantic content events; never infer speech from rendered glyphs.
use super::*;
pub(super) fn events(ui: &Ui) -> Vec<(String, String)> {
    let state = &ui.director.state;
    let fx = &state.effects;
    let now = ui.director.now_ms;
    let mode = ui.settings.text_mode;
    let bilingual = |zh: &str, ja: &str| {
        text::speech_languages(mode)
            .iter()
            .map(|target| {
                if *target == FontTarget::Japanese {
                    ja
                } else {
                    zh
                }
            })
            .filter(|s| !s.trim().is_empty() && !s.contains("@db:"))
            .collect::<Vec<_>>()
            .join("，")
    };
    let mut result =
        true_credits::accessible_captions(fx, now, mode, ui.accessibility.content_clock);
    if let Some(calendar) = &state.calendar
        && calendar.parts_started_ms.is_some()
    {
        result.push((
            format!("calendar/{}/{}", calendar.id, calendar.started_ms),
            calendar.label.clone(),
        ));
    }
    for caption in &fx.graphic_captions {
        if caption.clearing_ms.is_some() {
            continue;
        }
        let delay = match caption.resource.as_str() {
            "SPAPA10" => 1700,
            "SZZD00" => 500,
            "SZZD10" => 1800,
            "NAGISA_EC" => 400,
            _ => 0,
        };
        if now < caption.started_ms.saturating_add(delay) {
            continue;
        }
        let text = if let Some(value) = clannad_remake::captions::get(&caption.resource) {
            bilingual(&value.chinese, &value.japanese)
        } else {
            match caption.resource.as_str() {
                "KOTOMI_CARD" => bilingual(
                    "大家送给琴美，声音比以前更动听♪",
                    "みんなよりことみへ，前よりいい音♪",
                ),
                "NAGISA_EC" | "NAGISA_EC_INTRO" => "CLANNAD，クラナド".into(),
                _ => String::new(),
            }
        };
        if !text.is_empty() {
            result.push((
                format!(
                    "graphic/{}/{}/{}",
                    caption.resource, caption.started_ms, caption.index
                ),
                text,
            ));
        }
    }
    if let Some(title) = &fx.fantasy_title
        && title.text_started_ms.is_some()
    {
        result.push((
            format!("fantasy/{}", title.started_ms),
            format!("幻想世界，{}", title.number),
        ));
    }
    if let Some(skill) = &fx.skill_master {
        result.push((
            format!("skill/{}", skill.started_ms),
            bilingual(&skill.text, &skill.japanese),
        ));
    }
    if let Some(title) = &fx.fuko_teaser {
        result.push((
            format!("teaser/{}", title.started_ms),
            bilingual(&title.text, &title.japanese),
        ));
    }
    if let Some(student) = &fx.transfer_student {
        let node = ui.engine.node();
        let text = bilingual(
            &ui.resolve_node_names(node, &student.text, false),
            &ui.resolve_node_names(node, &student.japanese, true),
        );
        result.push((format!("transfer/{}", student.started_ms), text));
    }
    if fx.combo.visible && !fx.combo.text.is_empty() {
        result.push((
            format!("combo/{}", fx.combo.started_ms),
            fx.combo.text.clone(),
        ));
    }
    if let Some(start) = fx.death_title {
        result.push((format!("death/{start}"), "You Are Dead!".into()));
    }
    result
}
