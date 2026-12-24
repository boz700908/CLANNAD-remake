//! 把 `Ui` 的内部状态压成一份副屏能独立绘制的快照。
//!
//! 不复用 `frame()`：`Frame` 是喂给 wgpu 的绘制列表（坐标 + 颜色），
//! 副屏要的是「文本 + 进度」，抽象层级不同，硬转只会把渲染细节漏到副屏。

use super::{Ui, View};
use crate::dualscreen::{HistoryLine, Mode, Panel};
use crate::fonts::FontTarget;
use unicode_segmentation::UnicodeSegmentation;

/// 下屏历史列表一次推多少条。面板高 960px 时一屏约 7 条，
/// 十六条足够往回翻两屏；再多只是把跨 JNI 的字符串翻倍。
const HISTORY_LINES: usize = 16;

impl Ui {
    #[cfg(not(target_os = "android"))]
    pub(crate) fn accessibility_panel(&self) -> Vec<crate::dualscreen::AccessibleNode> {
        vec![]
    }
    pub(crate) fn dualscreen_panel(&self) -> Panel {
        let node = self.engine.node();
        let japanese = self.settings.text_mode.primary() == FontTarget::Japanese;
        let options = self.director.choice_options();
        let mode = match self.view {
            View::Title => Mode::Title,
            View::Play if self.hidden && (options.is_empty() || self.settings.clean_reading) => Mode::Idle,
            View::Play if options.is_empty() => Mode::Story,
            View::Play => Mode::Choice,
            _ => Mode::Menu,
        };
        let tint = self.stage_tint();
        // 主题与色相在**所有**模式都要带上：标题、面板、甚至读盘期，
        // 下屏都该保持同一张纸，不能因为切了个 View 就闪回默认蓝。
        let mut panel = Panel {
            accessible: cfg!(feature = "accessibility"),
            a11y: self.accessibility_panel(),
            mode,
            theme: self.settings.subscreen_theme.key().to_owned(),
            hue: tint.map(|tint| tint.hue),
            luminance: tint.map(|tint| tint.lum),
            chroma: tint.map(|tint| tint.chroma),
            history_open: self.subscreen_history,
            history_seq: self.subscreen_history_seq,
            skipping: self.skipping,
            automatic: self.automatic,
            clean_reading: self.settings.clean_reading,
            no_window_animation: self.settings.no_window_animation,
            ..Panel::default()
        };
        if !mode.is_story() {
            return panel;
        }
        let text = self.resolve_node_names(
            node,
            if japanese {
                node.japanese()
            } else {
                &node.text
            },
            japanese,
        );
        let total = text.graphemes(true).count();
        let reveal = if mode == Mode::Choice {
            total
        } else if self.director.state.effects.message_clear {
            0
        } else if self.complete() {
            total
        } else {
            // 与 `frame()` 里的可见字数同源，副屏不会比上屏多露出一个字。
            ((self.message_seconds() * self.speed) as usize).min(total)
        };
        // 副语言原句：`Node::japanese()` 在没有日文源时回落到正文，
        // 推过去会让副屏把中文当「日文副文本」再画一遍，所以比对后丢弃。
        let secondary = if japanese || node.japanese() == node.text {
            String::new()
        } else {
            self.resolve_node_names(node, node.japanese(), true)
        };
        let date = self.reading_date().unwrap_or_default();
        // 上游把日期和章节塞在同一串里（`4月24日 · 第十一章`、
        // `After Story · 六月的故事`）；副屏顶栏要左右两栏，在这里拆开。
        let (date, chapter) = split_date(date);
        panel.speaker = self.dialogue_speaker(node);
        panel.text = text;
        panel.reveal = reveal;
        panel.total = total;
        panel.choices = options
            .iter()
            .map(|option| {
                let suffix = option.level_suffix(&self.director.state.flags);
                let japanese_text = self
                    .engine
                    .japanese_choice(option.text_id)
                    .unwrap_or(option.text.as_str());
                let base = if japanese {
                    japanese_text
                } else {
                    option.text.as_str()
                };
                self.resolve_node_names(node, &format!("{base}{suffix}"), japanese)
            })
            .collect();
        panel.selected = self.choices.focused(self.cursor);
        panel.date = date;
        panel.chapter = chapter;
        panel.previous = self.previous_line();
        panel.japanese = secondary;
        panel.line = node.id.clone();
        panel.history = self.history_lines();
        panel
    }

    /// 当前背景的主色相与平均亮度。
    ///
    /// 指纹在贴图首次上传时由渲染层顺带算好，这里只是查一次表——不读图、
    /// 不解码、没有每帧成本。查不到（还没画过这张背景）就返回 `None`，
    /// 下屏沿用上一帧的颜色，不闪。
    ///
    /// 真正在屏上的是 `state.resource`；`effects.background_name` 只在转场
    /// 期间指向目标图，作为兜底，免得淡入淡出时下屏一直不变色。
    fn stage_tint(&self) -> Option<crate::render::textures::SceneTint> {
        let resource = self.director.state.resource.as_str();
        if let Some(tint) = resource_tint(resource) {
            return Some(tint);
        }
        self.director
            .state
            .effects
            .background_name
            .as_deref()
            .and_then(resource_tint)
    }

    /// 上一句，格式 `说话人｜正文`。空表示本场还没说过话。
    ///
    /// 直接取引擎历史的最后一条——那是**当前这句之前**的那句，
    /// 不用自己维护环形缓冲，回滚、回溯之后也自动对齐。
    fn previous_line(&self) -> String {
        let Some(node) = self.engine.history_nodes().last() else {
            return String::new();
        };
        let text = self.resolve_node_names(node, &node.text, false);
        if text.is_empty() {
            return String::new();
        }
        let speaker = self.resolve_node_names(node, &node.speaker, false);
        if speaker.is_empty() {
            text
        } else {
            format!("{speaker}｜{text}")
        }
    }

    /// 历史列表，**最新的在最前**，最多 [`HISTORY_LINES`] 条。
    ///
    /// 复用引擎自己的历史：回滚、回溯、读档之后自动对齐，不需要另存一份。
    fn history_lines(&self) -> Vec<HistoryLine> {
        let mut lines = Vec::new();
        for node in self.engine.history_nodes().rev().take(HISTORY_LINES) {
            let text = self.resolve_node_names(node, &node.text, false);
            if text.is_empty() {
                continue;
            }
            lines.push(HistoryLine {
                who: self.resolve_node_names(node, &node.speaker, false),
                text,
            });
        }
        lines
    }
}

/// 资源名 → 色相指纹。`CURRENT`、空串、以及影片之类的非静态图直接跳过。
fn resource_tint(name: &str) -> Option<crate::render::textures::SceneTint> {
    if name.is_empty() || name.eq_ignore_ascii_case("CURRENT") {
        return None;
    }
    crate::render::textures::scene_tint(name)
}

/// 日期串拆成「左日期 / 右章节」。拆不出来就把整串放左边，章节留空——
/// 副屏宁可少一栏，也不能像原型那样写死一个「学园篇」。
pub(crate) fn split_date(value: &str) -> (String, String) {
    match value.split_once('·') {
        Some((left, right)) => (left.trim().to_owned(), right.trim().to_owned()),
        None => (value.trim().to_owned(), String::new()),
    }
}
