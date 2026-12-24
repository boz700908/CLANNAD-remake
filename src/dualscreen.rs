//! 副屏面板协议。
//!
//! 双屏版的边界很窄：上屏（display 1）仍然由 Rust 的 wgpu 渲染器独占，
//! 下屏（display 2）只需要「谁在说话、说了多少、下一步选什么」。
//! 因此这里只定义一份纯数据快照，由 Java 侧的 View 绘制，不参与任何游戏逻辑。
//!
//! 平台无关：桌面端同样可以构造并使用（`cargo test` 覆盖序列化），
//! 只有 `android` 子模块带 JNI。

use serde::Serialize;

#[derive(Clone, PartialEq, Debug, Serialize)]
pub struct AccessibleNode {
    pub id: u64,
    pub text: String,
    pub focused: bool,
}

/// 副屏当前该显示什么。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// 还没进游戏（启动、读盘、导入原版资源）
    #[default]
    Idle,
    Title,
    Story,
    Choice,
    /// 存档 / 设置 / 历史 等面板
    Menu,
}

impl Mode {
    pub fn is_story(self) -> bool {
        matches!(self, Mode::Story | Mode::Choice)
    }
}

/// 副屏所需的全部状态。
///
/// 字段名刻意写短：这份结构每秒要跨 JNI 复制 20 次，键名也算在拷贝开销里。
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
pub struct Panel {
    #[serde(rename = "a11yEnabled")]
    pub accessible: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub a11y: Vec<AccessibleNode>,
    /// 模式
    #[serde(rename = "m")]
    pub mode: Mode,
    /// 说话人（已解析 `＄名前＿渚` 一类占位符）
    #[serde(rename = "spk")]
    pub speaker: String,
    /// 正文（主语言，已解析占位符）
    #[serde(rename = "txt")]
    pub text: String,
    /// 已显示的字符数（grapheme 计）
    #[serde(rename = "rv")]
    pub reveal: usize,
    /// 正文总字符数
    #[serde(rename = "tt")]
    pub total: usize,
    /// 选项文本，仅 `Mode::Choice` 非空
    #[serde(rename = "ch")]
    pub choices: Vec<String>,
    /// 当前高亮的选项
    #[serde(rename = "sel")]
    pub selected: Option<usize>,
    /// 游戏内日期（如 `4月16日`），尊重上游「显示日期」开关。
    /// 不传背景资源号：`BG018` 对玩家没有意义，副屏不该显示它。
    #[serde(rename = "dt")]
    pub date: String,
    /// 章节标签：`date` 里 `·` 右边那一段（`4月24日 · 第十一章` → `第十一章`）。
    /// 上游没有独立章节字段，拆不出来就留空，副屏不许自己编一个「学园篇」。
    #[serde(rename = "cd", skip_serializing_if = "String::is_empty")]
    pub chapter: String,
    /// 上一句，格式 `说话人｜正文`。空表示这是本场第一句。
    #[serde(rename = "pv", skip_serializing_if = "String::is_empty")]
    pub previous: String,
    /// 副语言原句（日文）。中文模式下给双语用；上游没有日文源时留空。
    #[serde(rename = "ja", skip_serializing_if = "String::is_empty")]
    pub japanese: String,
    /// 当前剧情节点 id。副屏靠它判断「换行了」，用来重播入场动画。
    /// 不能拿正文比对：CLANNAD 里连续两句「……」太常见了。
    #[serde(rename = "ln")]
    pub line: String,
    /// 纸面取色方式（`auto` / `classic` / `night`）。原样透传，下屏自己解释。
    #[serde(rename = "th", skip_serializing_if = "String::is_empty")]
    pub theme: String,
    /// 当前场景主色相（0..360）。算不出来就不传，下屏沿用上一帧的颜色。
    #[serde(rename = "hu", skip_serializing_if = "Option::is_none")]
    pub hue: Option<f32>,
    /// 当前场景平均亮度（0..1）。「全跟随」与夜景判定用。
    #[serde(rename = "bl", skip_serializing_if = "Option::is_none")]
    pub luminance: Option<f32>,
    /// 当前场景的「本色浓度」（0..1）：最浓那两成的平均饱和度。
    /// 下屏拿它决定染多深——灰雨场不该被强行染成某个色相。
    ///
    /// 键是 `cr` 不是 `ch`：`ch` 已经被上面的 `choices` 占了。同一个结构体里
    /// 两个字段用同一个 serde 名，`to_string` **不报错**，只是在 JSON 里写出
    /// 两个同名键；`JSON.parse` 保留最后一个 ⇒ 选项数组会被这个浮点数顶掉，
    /// 下屏永远收到空选项，而选项区在上屏又已被副屏接管 ⇒ 两屏都没有选项。
    #[serde(rename = "cr", skip_serializing_if = "Option::is_none")]
    pub chroma: Option<f32>,
    /// 下屏的历史浮层该不该开着。
    ///
    /// 浮层画在 Java 那边（上屏继续演出），但**谁能开它**有两路：底栏触屏、
    /// 以及实体 SELECT 键。触屏直接改本地状态，实体的那条得从上屏发下来，
    /// 所以这里声明「期望状态」。配合下面的序号，两边不会互相打架。
    #[serde(rename = "hv")]
    pub history_open: bool,
    /// 每改一次浮层状态加一。Java 只在序号变了时才照做——
    /// 否则本地刚点开、下一份快照又说「关着」，就会闪一下。
    #[serde(rename = "hn")]
    pub history_seq: u32,
    /// 历史对白，**最新的在最前**。只放能一屏扫过去的量（16 条），
    /// 下屏自己滚动；再多就只是把跨 JNI 的字符串翻倍。
    #[serde(rename = "hs", skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistoryLine>,
    #[serde(rename = "sk")]
    pub skipping: bool,
    #[serde(rename = "au")]
    pub automatic: bool,
    #[serde(rename = "clean")]
    pub clean_reading: bool,
    #[serde(rename = "noAnim")]
    pub no_window_animation: bool,
}

/// 一条历史对白。键名压到一个字母——40 条乘两个键，也够跨 20 Hz 的 JNI 了。
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct HistoryLine {
    /// 说话人；旁白为空。
    #[serde(rename = "w")]
    pub who: String,
    #[serde(rename = "t")]
    pub text: String,
}

impl Panel {
    /// 编成单行 JSON。失败时返回空对象，副屏宁可空白也不能让游戏崩。
    pub fn encode(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned());
        debug_assert!(
            !has_duplicate_keys(&json),
            "Panel 里有两个字段用了同一个 serde 名：{json}"
        );
        json
    }
}

/// 顶层键里有没有重名。
///
/// serde 允许两个字段取同一个序列化名，`to_string` 一声不吭地写出两个同名键，
/// 而解析方（`org.json`）只保留最后一个。这种错在真机上的表现是「某个字段
/// 永远是空/默认值」，没有任何日志，只能靠这条断言在开发期揪出来。
///
/// 只认**第一层**的键：`history` 里每一条都有 `w`/`t`，按名字去重会误报。
fn has_duplicate_keys(json: &str) -> bool {
    let bytes = json.as_bytes();
    let mut seen = std::collections::HashSet::new();
    let mut depth = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() {
                    match bytes[end] {
                        b'\\' => end += 2,
                        b'"' => break,
                        _ => end += 1,
                    }
                }
                // 第一层里「字符串后面紧跟冒号」就是键。
                if depth == 1
                    && bytes.get(end + 1) == Some(&b':')
                    && !seen.insert(&json[start..end])
                {
                    return true;
                }
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    false
}

/// 副屏可以主动拉起的面板。上游的 `Action` 有几十个分支，
/// 副屏只覆盖阅读时最常用的几个；其余仍走手柄。
///
/// 历史不在这里：它画在下屏自己身上（见 [`Cmd::History`]），
/// 打开上屏的 `View::History` 会把演出盖掉，那不是双屏该做的事。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Pause,
    Save,
    Load,
}

/// 副屏回传给游戏的指令。
///
/// 这里刻意不复用 `ui::View`：`dualscreen` 与 `ui` 是两个模块，
/// 让协议层反过来依赖 UI 枚举会把依赖绕成环。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Advance,
    Rollback,
    /// 十字键。菜单 / 选项 / 存档页的上下移动靠它，不走 Action：
    /// 那几页的光标本来就是键盘方向键驱动的，另开一套只会和键盘分叉。
    Up,
    Down,
    Left,
    Right,
    Choose(usize),
    ToggleAuto,
    ToggleSkip,
    /// 重听当前这句（重播语音，不推进剧情）。
    Replay,
    /// 关掉上屏打开的面板，回到剧情。下屏在面板态只需要这一个键。
    Back,
    /// 换纸面主题。设置里那个开关就是这个指令的持久化结果。
    Theme(crate::settings::SubscreenTheme),
    /// 开关下屏的历史浮层。**不**打开上屏的 `View::History`——
    /// 双屏的意义是上面继续演、下面往回翻，两处行为必须同一个。
    History(bool),
    Open(Target),
}

impl Cmd {
    /// 解析副屏发来的指令。索引合法性留给主线程判定——
    /// JNI 回调线程拿不到 `Ui`，在这里猜选项数量只会猜错。
    pub fn parse(raw: &str) -> Option<Self> {
        use crate::settings::SubscreenTheme;
        let raw = raw.trim();
        if let Some(index) = raw.strip_prefix("choice:") {
            return index.parse().ok().map(Cmd::Choose);
        }
        if let Some(name) = raw.strip_prefix("theme:") {
            return match name {
                "auto" => Some(Cmd::Theme(SubscreenTheme::Auto)),
                "classic" => Some(Cmd::Theme(SubscreenTheme::Classic)),
                "night" => Some(Cmd::Theme(SubscreenTheme::Night)),
                _ => None,
            };
        }
        match raw {
            "advance" => Some(Cmd::Advance),
            "rollback" => Some(Cmd::Rollback),
            "up" => Some(Cmd::Up),
            "down" => Some(Cmd::Down),
            "left" => Some(Cmd::Left),
            "right" => Some(Cmd::Right),
            "auto" => Some(Cmd::ToggleAuto),
            "skip" => Some(Cmd::ToggleSkip),
            "replay" => Some(Cmd::Replay),
            "back" => Some(Cmd::Back),
            "history" | "history:open" => Some(Cmd::History(true)),
            "history:close" => Some(Cmd::History(false)),
            "menu" => Some(Cmd::Open(Target::Pause)),
            "save" => Some(Cmd::Open(Target::Save)),
            "load" => Some(Cmd::Open(Target::Load)),
            _ => None,
        }
    }

    /// 十字键翻成逻辑键，交给 `Ui::key_pressed`——和实体键盘同一个入口。
    pub fn arrow(self) -> Option<winit::keyboard::Key> {
        use winit::keyboard::{Key, NamedKey};
        Some(match self {
            Cmd::Up => Key::Named(NamedKey::ArrowUp),
            Cmd::Down => Key::Named(NamedKey::ArrowDown),
            Cmd::Left => Key::Named(NamedKey::ArrowLeft),
            Cmd::Right => Key::Named(NamedKey::ArrowRight),
            _ => return None,
        })
    }
}

// Matches Subscreen.java. A window being attached is not proof that it can
// display a frame, and a story frame is not proof that the choices were drawn.
const OFF: i32 = 0;
const WAITING: i32 = 1;
const READING: i32 = 2;
const CHOICES: i32 = 3;

fn state() -> i32 {
    #[cfg(target_os = "android")]
    {
        android::STATE.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(not(target_os = "android"))]
    {
        OFF
    }
}

pub fn attached() -> bool {
    state() != OFF
}
pub fn ready() -> bool {
    matches!(state(), READING | CHOICES)
}
pub fn choices_drawn() -> bool {
    state() == CHOICES
}

#[cfg(target_os = "android")]
pub(crate) mod android {
    use super::{Cmd, Panel};
    use anyhow::{Context, Result};
    use jni::objects::JValue;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI32, Ordering};

    /// 副屏指令队列。JNI 回调线程写，事件循环线程读。
    static PENDING: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());

    pub(super) static STATE: AtomicI32 = AtomicI32::new(super::OFF);

    pub(crate) fn set_state(value: i32) {
        let value = match value {
            super::WAITING | super::READING | super::CHOICES => value,
            _ => super::OFF,
        };
        if STATE.swap(value, Ordering::AcqRel) != value {
            if !super::ready() {
                drop(take());
            }
            crate::runtime::wake_android();
        }
    }

    /// 把面板推给 Java 侧。调用方不关心失败——副屏是可选输出，
    /// 一次失败不能让主线崩溃，只会让下屏停在上一帧。
    pub(crate) fn send(panel: &Panel) -> Result<()> {
        let payload = panel.encode();
        crate::android_bridge::with_env(|env, activity| {
            let value = env
                .new_string(&payload)
                .context("allocate subscreen payload")?;
            env.call_method(
                activity,
                "updateSubscreen",
                "(Ljava/lang/String;)V",
                &[JValue::from(&value)],
            )
            .context("GameActivity.updateSubscreen")?;
            Ok(())
        })
    }

    pub(crate) fn push(cmd: Cmd) {
        if let Ok(mut queue) = PENDING.lock() {
            // 副屏连点不该积压成一次翻十页。超过 4 条就丢，跟触屏的防抖一致。
            if queue.len() < 4 {
                queue.push(cmd);
            }
        }
        crate::runtime::wake_android();
    }

    /// 让下屏的历史浮层滚一格。
    ///
    /// 浮层画在 Java 那边，上屏只知道「现在开着」；实体十字键要滚它，
    /// 就得有一条上屏 → 下屏的通道。不能塞进 `Panel`：那份快照 20 Hz 会被合并，
    /// 连按两下只会滚一下。所以单独开一个直呼方法。
    pub(crate) fn nudge(delta: f32) {
        let _ = crate::android_bridge::with_env(|env, activity| {
            let value = env
                .new_string(format!("{delta}"))
                .context("allocate nudge payload")?;
            env.call_method(
                activity,
                "nudgeSubscreen",
                "(Ljava/lang/String;)V",
                &[JValue::from(&value)],
            )
            .context("GameActivity.nudgeSubscreen")?;
            Ok(())
        });
    }

    pub(crate) fn take() -> Vec<Cmd> {
        PENDING
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }
}
