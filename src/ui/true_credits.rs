//! Full-screen episode 22 excerpt synchronized to the ending script's master clock.
use crate::{
    fonts::FontTarget,
    render::{Frame, TV_ENDING_TEXTURE, TextStyle},
};
use clannad_remake::{direction::StageEffects, movies::TV_FILM};

pub(super) fn draw(f: &mut Frame, effects: &StageEffects, now: u64) {
    let Some(start) = effects.true_credits else {
        return;
    };
    let screen = [0., 0., 1280., 720.];
    if TV_FILM.pictures.is_empty() {
        f.rect(screen, [0.04, 0.06, 0.10, 1.]);
        f.text(
            "ending.index_error",
            "片尾画面损坏，将继续播放声音与字幕。请重新安装完整游戏包。",
            [64., 330., 1152., 52.],
            22.,
            [211, 221, 236, 255],
        );
    } else {
        let picture = TV_FILM.picture_at(now.saturating_sub(start));
        #[cfg(not(target_os = "horizon"))]
        f.image(screen, TV_ENDING_TEXTURE + picture, 1.);
        #[cfg(target_os = "horizon")]
        match clannad_remake::movies::tv_shown(picture) {
            Some(picture) => f.image(screen, TV_ENDING_TEXTURE + picture, 1.),
            None => f.rect(screen, [0., 0., 0., 1.]),
        }
    }
    let alpha = skip_fade(effects, now);
    if alpha > 0. {
        f.rect(screen, [1., 1., 1., alpha]);
    }
}

fn skip_fade(effects: &StageEffects, now: u64) -> f32 {
    effects
        .true_credits_skip_fade
        .map_or(0., |(start, duration)| {
            (now.saturating_sub(start) as f32 / duration.max(1) as f32).min(1.)
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptionStyle {
    Dialogue,
    TopLyric,
    BottomLyric,
}

// Relative to the first frame of the excerpt, across both movie parts.
const CAPTIONS: &[(u64, u64, CaptionStyle, &str)] = {
    use CaptionStyle::*;
    &[
        (2740, 7420, Dialogue, "团子 团子 团子 团子"),
        (7420, 12110, Dialogue, "团子 团子大家族"),
        (12230, 17100, Dialogue, "团子 团子 团子 团子"),
        (17100, 20820, Dialogue, "团子大家族"),
        (22960, 29450, Dialogue, "如果小镇也像人一样有自己的意识和心"),
        (
            30050,
            36760,
            Dialogue,
            "然后也有希望让住在这里的人都获得幸福的想法的话…",
        ),
        (
            37520,
            41150,
            Dialogue,
            "那么这样的奇迹说不定就是这个小镇所引发的",
        ),
        (41240, 58810, TopLyric, "远方的稻穗之海 随着风儿轻轻摇摆"),
        (43070, 46500, Dialogue, "但这应该也不是什么奇迹吧"),
        (47550, 50450, Dialogue, "热爱小镇的人们住在小镇里"),
        (50630, 53690, Dialogue, "热爱人们的小镇爱着所有的人"),
        (54750, 58840, Dialogue, "这是随处可见的理所当然的事情"),
        (60330, 78170, TopLyric, "扬起风帆 我们启程前往回忆的深处"),
        (
            60450,
            65280,
            Dialogue,
            "我们爱着这个小镇 同时被这个小镇所抚育着",
        ),
        (66900, 69300, Dialogue, "小镇就是个大家族吗"),
        (70150, 73190, Dialogue, "是的 就是团子大家族"),
        (74010, 75020, Dialogue, "说的是啊"),
        (77000, 79250, Dialogue, "我觉得我也终于明白了"),
        (79550, 93530, BottomLyric, "曾经的一幕幕悲伤"),
        (93620, 100350, BottomLyric, "依然历历在目？ 或是早已淡忘？"),
        (
            121550,
            130860,
            BottomLyric,
            "那只小手不知何时有了能超越我们的坚强",
        ),
        (
            131200,
            140680,
            BottomLyric,
            "穿过满是葡萄的长廊 告别充满泪水的时光",
        ),
        (
            140760,
            150070,
            BottomLyric,
            "即使不再牵着那只小手 我们也会沿着这条道路前行",
        ),
        (
            150490,
            160180,
            BottomLyric,
            "总有一天 会成为一段最珍贵的回忆",
        ),
        (161180, 178710, BottomLyric, "季节变迁 那曾经刺骨的寒风"),
        (180370, 197170, BottomLyric, "已在春天的歌声中 沉入梦乡"),
        (
            198690,
            207920,
            BottomLyric,
            "那只小手不知何时有了能超越我们的坚强",
        ),
        (
            208230,
            217580,
            BottomLyric,
            "满是泪水的脸颊 又会映出多灿烂的笑容",
        ),
        (
            217900,
            227090,
            BottomLyric,
            "即使不再牵着那只小手 我们也会沿着这条道路前行",
        ),
        (
            227500,
            236950,
            BottomLyric,
            "然后在那一天 成为了属于我们的回忆",
        ),
        (237030, 246450, BottomLyric, "那只小手不知何时已将我们超越"),
        (
            246700,
            259260,
            BottomLyric,
            "在随后的日子 我们迎来了崭新的季节",
        ),
    ]
};

/// Emit starts crossed by a frame. A seek/resume without a previous clock only
/// emits captions still visible, never the whole elapsed movie transcript.
pub(super) fn accessible_captions(
    effects: &StageEffects,
    now: u64,
    mode: crate::fonts::TextMode,
    previous: Option<u64>,
) -> Vec<(String, String)> {
    let Some(start) = effects.true_credits else {
        return vec![];
    };
    if !mode.languages().contains(&FontTarget::Game) {
        return vec![];
    }
    let elapsed = now.saturating_sub(start);
    CAPTIONS
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.0 <= elapsed
                && previous
                    .filter(|&time| time <= now)
                    .map_or(elapsed < c.1, |time| start.saturating_add(c.0) > time)
        })
        .map(|(i, c)| (format!("tv/{start}/{i}"), c.3.to_owned()))
        .collect()
}

#[cfg(test)]
mod accessible_tests {
    use super::*;
    #[test]
    fn accessibility_movie_catches_crossed_starts_without_replaying_before_a_seek() {
        let mut effects = StageEffects::default();
        effects.true_credits = Some(1000);
        let mode = crate::fonts::TextMode::Chinese;
        let crossed = accessible_captions(&effects, 19000, mode, Some(1000));
        assert_eq!(crossed.len(), 4);
        let restored = accessible_captions(&effects, 19000, mode, None);
        assert_eq!(restored.len(), 1);
        assert!(restored[0].0.ends_with("/3"));
        assert!(accessible_captions(&effects, 19000, mode, Some(19000)).is_empty());
    }
}

pub(super) fn draw_subtitles(f: &mut Frame, effects: &StageEffects, now: u64) {
    let Some(start) = effects.true_credits else {
        return;
    };
    if !f.text_mode.languages().contains(&FontTarget::Game) {
        return;
    }
    let elapsed = now.saturating_sub(start);
    let visibility = 1. - skip_fade(effects, now);
    for &(from, until, style, value) in CAPTIONS {
        if !(from..until).contains(&elapsed) {
            continue;
        }
        let opacity = visibility
            * match style {
                CaptionStyle::Dialogue => 1.,
                _ => ((elapsed - from).min(until - elapsed) as f32 / 200.).min(1.),
            };
        let top = style == CaptionStyle::TopLyric;
        let size = if top { 29. } else { 33. };
        let y = if top { 18. } else { 720. - 24. - size * 1.5 };
        f.styled_text(
            if top {
                "tv.subtitles.top"
            } else {
                "tv.subtitles.bottom"
            },
            value,
            [48., y, 1184., size * 1.5],
            size,
            [255, 255, 255, (255. * opacity) as u8],
            TextStyle {
                centered: true,
                ..Default::default()
            },
        );
        f.text.last_mut().unwrap().font = FontTarget::Game;
    }
}
