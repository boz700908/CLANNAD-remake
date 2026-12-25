//! Native layout and hit regions for the approved controller settings design.
use super::{Button, Control, Family, Pad, Ui, art};
use crate::render::{Frame, GAMEPAD_TEXTURE, Rect, TextStyle};
use crate::ui::settings_design::{ACCENT, INK, MUTED, color, line, rounded_all_corners};
use crate::ui::settings_input::SliderTarget;
use crate::ui::{Action, Button as Hit, contains};
use glyphon::Weight;
use std::time::Instant;

pub(super) fn binding_rect(index: usize) -> Rect {
    [710., 304. + index as f32 * 24., 435., 24.]
}
fn label(
    f: &mut Frame,
    id: impl Into<String>,
    value: impl Into<String>,
    rect: Rect,
    size: f32,
    bold: bool,
) {
    f.styled_text(
        id,
        value,
        rect,
        size,
        INK,
        TextStyle {
            weight: if bold {
                Weight::SEMIBOLD
            } else {
                Weight::NORMAL
            },
            ..Default::default()
        },
    );
}
fn description(action: Pad) -> &'static str {
    match action {
        Pad::Confirm => "显示本句全文，再按一次进入下一句。",
        Pad::Cancel => "返回上一层；剧情中打开暂停菜单。",
        Pad::Hide => "暂时收起对话框，欣赏当前画面。",
        Pad::Auto => "按语音和文字长度自动推进故事。",
        Pad::Backlog => "翻看已经读过的对话。",
        Pad::Replay => "再听一次当前角色的对白。",
        Pad::Rollback => "回到上一句对话。",
        Pad::Skip => "按住时快进，松开后恢复正常阅读。",
        Pad::Pause => "打开暂停菜单，进行存读档和设置。",
        Pad::QuickSave => "将当前进度保存到快速存档位。",
    }
}
fn key_bounds(key: &art::Key, family: Family) -> Rect {
    let mut bounds = key.sprite.bounds;
    let edge = if family == Family::PlayStation {
        20.
    } else {
        23.
    };
    match key.button {
        Button::LeftTrigger | Button::RightTrigger => {
            bounds[1] = -5.;
            bounds[3] = edge + 5.;
        }
        Button::LeftShoulder | Button::RightShoulder => {
            bounds[1] = edge;
            bounds[3] = 29.;
        }
        _ => {}
    }
    bounds
}
struct Placement {
    origin: [f32; 2],
    scale: f32,
}
impl Placement {
    fn new(bounds: Rect, area: Rect) -> Self {
        let scale = (area[2] / bounds[2]).min(area[3] / bounds[3]);
        Self {
            origin: [
                area[0] + (area[2] - bounds[2] * scale) / 2. - bounds[0] * scale,
                area[1] + (area[3] - bounds[3] * scale) / 2. - bounds[1] * scale,
            ],
            scale,
        }
    }
    fn rect(&self, [x, y, w, h]: Rect) -> Rect {
        [
            self.origin[0] + x * self.scale,
            self.origin[1] + y * self.scale,
            w * self.scale,
            h * self.scale,
        ]
    }
    fn image(&self, f: &mut Frame, sprite: art::Sprite, alpha: f32) {
        f.image(self.rect(sprite.bounds), GAMEPAD_TEXTURE, alpha);
        f.quads.last_mut().unwrap().uv = sprite.uv;
    }
}
impl Ui {
    pub(in crate::ui) fn draw_input_selector(&mut self, f: &mut Frame) {
        let unlocked = !self.controller_editing();
        rounded_all_corners(
            f,
            [754., 235., 148., 30.],
            color([246, 255, 239], 0.3),
            15.,
            0.,
        );
        for (id, text, x, pad) in [
            ("pc_keyboard", "键鼠", 758., false),
            ("pc_gamepad", "手柄", 831., true),
        ] {
            let rect = [x, 237., 67., 26.];
            let active = self.controller.system_pad == pad;
            if active {
                rounded_all_corners(f, rect, color([40, 119, 91], 1.), 13., 0.);
            }
            f.styled_text(
                id,
                text,
                [x, 241., 67., 21.],
                14.,
                if active { [250, 255, 243, 255] } else { INK },
                TextStyle {
                    centered: true,
                    weight: Weight::SEMIBOLD,
                    ..Default::default()
                },
            );
            if unlocked {
                self.buttons.push(Hit {
                    focusable: true,
                    enabled: true,
                    semantic: None,
                    rect,
                    action: Action::Controller(Control::Surface(pad)),
                });
            }
        }
        let auto = !self.controller.manual;
        rounded_all_corners(
            f,
            [917., 247., 5., 5.],
            color(if auto { [32, 121, 81] } else { [115, 145, 125] }, 1.),
            2.5,
            0.,
        );
        label(
            f,
            "pc_follow",
            if auto { "自动跟随" } else { "跟随输入" },
            [930., 242., 78., 23.],
            13.,
            false,
        );
        if unlocked {
            self.buttons.push(Hit {
                    focusable: true,
                enabled: true,
                semantic: None,
                rect: [910., 235., 98., 30.],
                action: Action::Controller(Control::Follow),
            });
        }
    }
    pub(in crate::ui) fn draw_gamepad_settings(&mut self, f: &mut Frame) {
        let family = self
            .settings
            .gamepad
            .icon_family
            .or_else(|| self.controller.active.as_ref().map(|d| d.family))
            .unwrap_or_default();
        let diagram = if family == Family::PlayStation {
            &art::PLAYSTATION
        } else {
            &art::XBOX
        };
        let placement = Placement::new(diagram.base.bounds, [125., 298., 548., 221.]);
        let pointer = if self.menu.pointer_ready() && self.panel.reset.is_none() {
            self.menu.local_point(false, self.cursor)
        } else {
            (-1., -1.)
        };
        let editing = self.controller.capture.is_some() || self.controller.pending.is_some();
        let hovered_key = diagram
            .keys
            .iter()
            .rev()
            .find(|key| contains(placement.rect(key_bounds(key, family)), pointer))
            .map(|key| key.button);
        let focused = Pad::ALL
            .into_iter()
            .enumerate()
            .find(|(i, _)| self.panel.focus == Some(binding_rect(*i)))
            .map(|(_, a)| a);
        let hovered = Pad::ALL
            .into_iter()
            .enumerate()
            .find(|(i, _)| contains(binding_rect(*i), pointer))
            .map(|(_, a)| a);
        if !editing {
            let hover_action =
                hovered.or_else(|| hovered_key.and_then(|key| self.settings.gamepad.owner(key)));
            if hover_action.is_some() && hover_action != self.controller.selected {
                self.audio.play_menu_hover();
            }
            if let Some(action) = hovered
                .or_else(|| hovered_key.and_then(|key| self.settings.gamepad.owner(key)))
                .or_else(|| {
                    self.controller
                        .presentation
                        .gamepad
                        .then_some(focused)
                        .flatten()
                })
            {
                self.controller.selected = Some(action);
            }
        }
        let now = Instant::now();
        let dt = self
            .controller
            .painted_at
            .replace(now)
            .map_or(1. / 60., |last| {
                now.duration_since(last).as_secs_f32().min(0.1)
            });
        let blend = if self.settings.no_window_animation {
            1.
        } else {
            1. - (-dt / 0.065).exp()
        };
        let selected = self
            .controller
            .capture
            .or(self.controller.selected)
            .map(|a| self.settings.gamepad.bindings[&a]);
        for (i, button) in Button::ALL.into_iter().enumerate() {
            let target = if selected == Some(button)
                || hovered_key == Some(button)
                || self.controller.pressed.contains(&button)
            {
                1.
            } else {
                0.
            };
            self.controller.highlights[i] += (target - self.controller.highlights[i]) * blend;
        }
        label(
            f,
            "pc_pad_heading",
            "手柄操作",
            [120., 235., 570., 35.],
            24.,
            true,
        );
        let device = self
            .controller
            .active
            .as_ref()
            .or_else(|| self.controller.devices.values().next());
        label(
            f,
            "pc_pad_device",
            device
                .map(|d| d.name.as_str())
                .unwrap_or("连接手柄后，按任意按键即可接管"),
            [120., 269., 548., 23.],
            13.,
            false,
        );
        let model = match family {
            Family::PlayStation => "DualShock 4",
            Family::Xbox => "Xbox",
            Family::Nintendo => "Nintendo",
            Family::Generic => "通用手柄",
        };
        label(
            f,
            "pc_pad_model",
            if self.settings.gamepad.icon_family.is_none() {
                format!("{model}（自动） ▾")
            } else {
                format!("{model}  ▾")
            },
            [125., 291., 180., 22.],
            13.,
            true,
        );
        if !editing {
            self.buttons.push(Hit {
                    focusable: true,
                enabled: true,
                semantic: None,
                rect: [120., 284., 190., 24.],
                action: Action::Controller(Control::Icons),
            });
        }
        line(f, [690., 286.], [690., 566.], color([61, 129, 81], 0.2));
        placement.image(f, diagram.base, 1.);
        for key in &diagram.keys {
            let i = Button::ALL.iter().position(|b| *b == key.button).unwrap();
            let amount = self.controller.highlights[i];
            if amount > 0.003 {
                placement.image(f, key.sprite, amount);
            }
            if let Some([x, y, size]) = key.label {
                let size = size * placement.scale;
                let width = if matches!(key.button, Button::Menu | Button::View) {
                    38.
                } else {
                    52.
                } * placement.scale;
                let ink = if matches!(key.button, Button::Menu | Button::View) {
                    INK
                } else {
                    std::array::from_fn(|i| {
                        if i == 3 {
                            255
                        } else {
                            (f32::from(INK[i]) + (250. - f32::from(INK[i])) * amount).round() as u8
                        }
                    })
                };
                f.styled_text(
                    format!("pc_pad_label_{:?}", key.button),
                    key.button.label(family),
                    [
                        placement.origin[0] + x * placement.scale - width / 2.,
                        placement.origin[1] + y * placement.scale - size * 0.65,
                        width,
                        size * 1.7,
                    ],
                    size,
                    ink,
                    TextStyle {
                        centered: true,
                        weight: Weight::SEMIBOLD,
                        ..Default::default()
                    },
                );
            }
        }
        if self.controller.pending.is_none() {
            self.buttons
                .extend(diagram.keys.iter().rev().map(|key| Hit {
                    focusable: true,
                    enabled: true,
                    semantic: None,
                    rect: placement.rect(key_bounds(key, family)),
                    action: Action::Controller(Control::Pick(key.button)),
                }));
        }
        let action = self.controller.capture.or(self.controller.selected);
        label(
            f,
            "pc_pad_action",
            action.map_or("选择一个按键", |a| a.title()),
            [147., 528., 523., 25.],
            18.,
            true,
        );
        label(
            f,
            "pc_pad_description",
            action.map_or("悬停查看功能，改键时可点选示意图。", description),
            [147., 553., 523., 20.],
            13.,
            false,
        );
        label(
            f,
            "pc_pad_caption_mark",
            "✦",
            [120., 530., 24., 25.],
            23.,
            false,
        );
        label(
            f,
            "pc_mapping_heading",
            "按键自定义",
            [718., 275., 300., 25.],
            17.,
            true,
        );
        f.text(
            "pc_mapping_note",
            "点选键位修改",
            [1020., 279., 125., 20.],
            12.,
            MUTED,
        );
        for (i, action) in Pad::ALL.into_iter().enumerate() {
            let rect = binding_rect(i);
            let selected =
                self.controller.selected == Some(action) || self.panel.focus == Some(rect);
            let capturing = self.controller.capture == Some(action);
            if selected || capturing {
                rounded_all_corners(
                    f,
                    rect,
                    color(
                        if capturing {
                            [245, 255, 227]
                        } else {
                            [76, 133, 90]
                        },
                        if capturing { 0.65 } else { 0.12 },
                    ),
                    4.,
                    0.,
                );
                f.rect(
                    [rect[0], rect[1] + 5., 2., rect[3] - 10.],
                    color([45, 115, 81], 0.8),
                );
            }
            let key = self.settings.gamepad.bindings[&action];
            let value = if capturing { "…" } else { key.label(family) };
            let width = if value.chars().count() > 2 { 64. } else { 26. };
            let key_rect = [1132. - width, rect[1] + 2., width, 20.];
            rounded_all_corners(
                f,
                key_rect,
                color([244, 255, 232], 0.4),
                if width == 26. { 10. } else { 4. },
                0.,
            );
            rounded_all_corners(
                f,
                key_rect,
                color([79, 133, 101], 0.65),
                if width == 26. { 10. } else { 4. },
                1.,
            );
            label(
                f,
                format!("pc_binding_{action:?}"),
                action.title(),
                [722., rect[1] + 3., 295., 22.],
                15.,
                true,
            );
            f.styled_text(
                format!("pc_binding_key_{action:?}"),
                value,
                [key_rect[0], rect[1] + 3., width, 21.],
                12.,
                ACCENT,
                TextStyle {
                    centered: true,
                    weight: Weight::SEMIBOLD,
                    ..Default::default()
                },
            );
            if self.controller.pending.is_none() {
                self.buttons.push(Hit {
                    focusable: true,
                    enabled: true,
                    semantic: None,
                    rect,
                    action: Action::Controller(Control::Capture(action)),
                });
            }
        }
        let hint = if let Some((action, button)) = self.controller.pending {
            format!(
                "{} 已有绑定，交换「{}」的按键？",
                button.label(family),
                action.title()
            )
        } else if self.controller.capture.is_some() {
            "请按下新按键，或点选左侧图示。".into()
        } else {
            "两套操作设置分别保存".into()
        };
        f.text("pc_pad_hint", hint, [718., 548., 427., 26.], 12., MUTED);
        line(f, [120., 572.], [1145., 572.], color([59, 128, 81], 0.2));
        if editing {
            let cancel = self.controller.pending.is_none();
            label(
                f,
                "pc_capture_tip",
                if cancel {
                    if cfg!(any(target_os = "android", target_os = "ios")) {
                        "轻点取消即可退出修改"
                    } else {
                        "Esc 取消修改"
                    }
                } else {
                    "交换后，两项功能都会保留可用的按键。"
                },
                [120., 586., 600., 22.],
                14.,
                false,
            );
            for (caption, rect, control) in [
                ("交换绑定", [890., 579., 130., 30.], Control::Swap),
                ("取消", [1040., 579., 105., 30.], Control::Cancel),
            ] {
                if cancel && matches!(control, Control::Swap) {
                    continue;
                }
                rounded_all_corners(f, rect, color([245, 255, 230], 0.38), 4., 0.);
                label(
                    f,
                    format!("pc_edit_{caption}"),
                    caption,
                    [rect[0] + 12., rect[1] + 7., rect[2] - 24., 23.],
                    14.,
                    true,
                );
                self.buttons.push(Hit {
                    focusable: true,
                    enabled: true,
                    semantic: None,
                    rect,
                    action: Action::Controller(control),
                });
            }
        } else {
            for (id, caption, x, target) in [
                (
                    "pc_deadzone",
                    "摇杆死区",
                    120.,
                    SliderTarget::GamepadDeadzone,
                ),
                (
                    "pc_scroll",
                    "列表滚动速度",
                    480.,
                    SliderTarget::GamepadScroll,
                ),
            ] {
                label(
                    f,
                    format!("{id}_heading"),
                    caption,
                    [x, 576., 340., 19.],
                    12.,
                    true,
                );
                self.settings_slider_presented(
                    f,
                    id,
                    [x, 589., 340., 23.],
                    target,
                    true,
                    self.slider_value(target),
                );
            }
            label(
                f,
                "pc_handoff",
                "拿起手柄即可接管",
                [894., 580., 250., 22.],
                13.,
                false,
            );
            f.text(
                "pc_edit_lock",
                "调整设置时保持当前页面",
                [894., 599., 250., 17.],
                11.,
                MUTED,
            );
        }
    }
}
