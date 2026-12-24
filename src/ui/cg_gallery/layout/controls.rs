//! Local controls for the scene directory and the current picture.
use super::*;

fn centered(f: &mut Frame, id: &str, value: &str, rect: Rect, size: f32, ink: [u8; 3]) {
    word(f, id, value, rect, size, ink);
    f.text.last_mut().unwrap().style.centered = true;
}

impl Picker {
    fn label(self, second: bool) -> &'static str {
        match (self, second) {
            (Self::Person, _) => "全部人物",
            (Self::Scope, false) => "已解锁",
            (Self::Scope, true) => "全部场景",
            (Self::Version, false) => "重绘",
            (Self::Version, true) => "原版",
        }
    }
    fn selected(self, s: &State) -> bool {
        match self {
            Self::Person => s.person.is_some(),
            Self::Scope => s.show_locked,
            Self::Version => s.original,
        }
    }
    fn bounds(self, s: &State, f: &Frame) -> Rect {
        match self {
            Self::Person => [12., 107., 132., 44.],
            Self::Scope => [132., 61., 125., 42.],
            Self::Version if s.full => [1016., 658., 88., 44.],
            Self::Version => {
                let units: f32 = s
                    .current()
                    .section
                    .chars()
                    .map(|c| if c.is_ascii() { 0.6 } else { 1. })
                    .sum();
                let x = 324.
                    + (units * 15. * f.fonts.size_scale(FontTarget::Ui).clamp(0.9, 1.2)).min(104.);
                [x, 658., 79., 39.]
            }
        }
    }
}
impl State {
    pub(super) fn controls(
        &self,
        f: &mut Frame,
        buttons: &mut Vec<Button>,
        p: &Palette,
        mouse: (f32, f32),
    ) {
        if self.clean {
            return;
        }
        if !self.full {
            f.rect([14., 106., 238., 1.], p.rule());
            self.favorite_button(f, buttons, p, mouse, true);
        }
        if self.has_content() {
            self.favorite_button(f, buttons, p, mouse, false);
        }
        for kind in [Picker::Scope, Picker::Person, Picker::Version] {
            if (self.full && kind == Picker::Person)
                || (!self.has_content() && kind == Picker::Version)
            {
                continue;
            }
            if self.full && kind == Picker::Scope {
                continue;
            }
            let rect = kind.bounds(self, f);
            let [x, y, w, h] = rect;
            let mid = y + h / 2.;
            let open = self.picker.is_some_and(|(k, _)| k == kind);
            let focus = open || contains(rect, mouse);
            let ink = if focus { p.accent } else { p.soft };
            let scope = kind != Picker::Version;
            if !scope {
                let divider = if self.full { x + w + 6. } else { x };
                f.rect([divider, mid - 9., 1., 18.], p.rule());
            }
            let id = if kind == Picker::Person {
                "album.person"
            } else if scope {
                "album.scope"
            } else {
                "album.original"
            };
            let label = if kind == Picker::Person {
                person_name(self.person)
            } else {
                kind.label(kind.selected(self))
            };
            let size = 15. * f.fonts.size_scale(FontTarget::Ui).min(1.4);
            word(
                f,
                id,
                label,
                [x + 5., mid - size * 0.75, w - 30., 32.],
                15.,
                ink,
            );
            f.text.last_mut().unwrap().style.right_aligned = kind != Picker::Person;
            let cx = if kind == Picker::Person {
                x + 16. + (label.chars().count() as f32 * size).min(w - 30.)
            } else {
                x + w - 13.
            };
            f.icon(
                [cx - 10., mid - 10., 20., 20.],
                crate::render::UiIcon::ChevronDown,
                color(ink, 1.),
            );
            if open == scope {
                let q = f.quads.last_mut().unwrap();
                q.rotation = std::f32::consts::PI;
                q.pivot = [cx, mid];
            }
            if focus {
                let width = label.chars().count() as f32 * size + 18.;
                f.rect(
                    [
                        if kind == Picker::Person {
                            x + 5.
                        } else {
                            x + w - 7. - width
                        },
                        y + h - 3.,
                        width,
                        1.,
                    ],
                    color(ink, 0.55),
                );
            }
            hot(buttons, rect, Control::Open(kind));
        }
        let Some((kind, highlight)) = self.picker else {
            return;
        };
        if kind == Picker::Person {
            self.people_menu(f, buttons, p, mouse, highlight);
            return;
        }
        let [x, y, w, h] = kind.bounds(self, f);
        let width = if kind == Picker::Scope { 139. } else { 110. };
        let left = if kind == Picker::Scope {
            x + w - width
        } else {
            x
        };
        let top = if kind == Picker::Scope {
            y + h + 2.
        } else {
            y - 94.
        };
        f.begin_modal();
        buttons.clear();
        // Consume the outside click so it cannot select a scene underneath.
        hot(buttons, SCREEN, Control::Dismiss);
        f.rect([left - 2., top + 2., width + 4., 95.], [0., 0., 0., 0.09]);
        f.rect([left - 1., top - 1., width + 2., 94.], color(p.soft, 0.3));
        f.rect([left, top, width, 92.], color(p.paper, 1.));
        for (i, second) in [false, true].into_iter().enumerate() {
            let row = [left + 4., top + 4. + 42. * i as f32, width - 8., 42.];
            let active = kind.selected(self) == second;
            if contains(row, mouse) || (highlight == i && !contains([left, top, width, 92.], mouse))
            {
                f.rect(row, color(p.accent, 0.11));
            }
            word(
                f,
                if second {
                    "album.option.second"
                } else {
                    "album.option.first"
                },
                kind.label(second),
                [left + 14., row[1] + 7., width - 41., 33.],
                16.,
                if active { p.accent } else { p.ink },
            );
            if active {
                let (x, y) = (left + width - 21., row[1] + 21.);
                line(f, [x - 5., y], [x - 1., y + 4.], color(p.accent, 1.));
                line(f, [x - 1., y + 4.], [x + 6., y - 5.], color(p.accent, 1.));
            }
            hot(buttons, row, Control::Choose(kind, second));
        }
    }

    pub(super) fn empty(&self, f: &mut Frame, buttons: &mut Vec<Button>, mouse: (f32, f32)) {
        f.image(SCREEN, crate::render::TITLE_BACKGROUND_TEXTURE, 1.);
        f.background_glow([342., 14., 980., 648.], color([255, 255, 247], 0.64), false);
        for i in 0..12 {
            let n = i as f32;
            let t = self.clock as f32 / 1000.;
            let x = (47. + 317. * n + 18. * (0.15 * t + 2.4 * n).sin()).rem_euclid(1270.);
            let y = (750. + 137. * n - t * (4. + (i % 4) as f32)).rem_euclid(765.) - 21.;
            let r = 6. + (i % 5) as f32 * 2.;
            f.background_glow(
                [x - r, y - r, r * 2., r * 2.],
                color([255, 251, 202], 0.86),
                false,
            );
        }
        let cx = 832.;
        let line_color = color([94, 140, 125], 0.58);
        let clear = color([94, 140, 125], 0.);
        f.horizontal_gradient([cx - 180., 323., 160., 1.], clear, line_color);
        f.horizontal_gradient([cx + 20., 323., 160., 1.], line_color, clear);
        f.rect([cx - 5., 318., 10., 10.], line_color);
        let q = f.quads.last_mut().unwrap();
        q.pivot = [cx, 323.];
        q.rotation = std::f32::consts::FRAC_PI_4;
        f.rect([cx - 4., 319., 8., 8.], color([255, 255, 249], 1.));
        let q = f.quads.last_mut().unwrap();
        q.pivot = [cx, 323.];
        q.rotation = std::f32::consts::FRAC_PI_4;
        centered(
            f,
            "album.empty",
            "目前还没有解锁任何 CG。",
            [cx - 265., 264., 530., 51.],
            23.,
            [35, 63, 57],
        );
        let button = [cx - 121., 341., 242., 54.];
        let hover = contains(button, mouse);
        let ink = if hover { [17, 71, 53] } else { [40, 84, 70] };
        if hover {
            let tint = color([219, 242, 224], 0.65);
            f.horizontal_gradient([cx - 120., 341., 120., 54.], clear, tint);
            f.horizontal_gradient([cx, 341., 120., 54.], tint, clear);
        }
        centered(
            f,
            "album.browse",
            "查看全部 CG",
            [cx - 105., 351., 210., 44.],
            21.,
            ink,
        );
        for dir in [-1., 1.] {
            let x = cx + dir * if hover { 99. } else { 104. };
            line(f, [x + dir * 5., 363.], [x, 368.], color(ink, 1.));
            line(f, [x, 368.], [x + dir * 5., 373.], color(ink, 1.));
        }
        hot(buttons, button, Control::Choose(Picker::Scope, true));
        centered(
            f,
            "album.spoilers",
            "含未解锁的剧情画面",
            [cx - 200., 395., 400., 36.],
            15.,
            [73, 93, 84],
        );
    }
}

fn person_name(person: Option<usize>) -> &'static str {
    person.map_or("全部人物", |i| PEOPLE[i].0)
}
pub(super) fn star(f: &mut Frame, r: Rect, active: bool, p: &Palette) {
    use crate::render::UiIcon;
    let gold = if p.paper[0] > 128 {
        [157, 98, 35]
    } else {
        [255, 207, 135]
    };
    f.icon(
        r,
        if active {
            UiIcon::StarFill
        } else {
            UiIcon::Star
        },
        color(if active { gold } else { p.soft }, 1.),
    );
}
impl State {
    fn favorite_button(
        &self,
        f: &mut Frame,
        b: &mut Vec<Button>,
        p: &Palette,
        mouse: (f32, f32),
        filter: bool,
    ) {
        let (r, active, action) = if filter {
            (
                [151., 107., 103., 44.],
                self.only_favorites,
                Control::OnlyFavorites,
            )
        } else {
            (
                [if self.full { 919. } else { 1018. }, 655., 78., 46.],
                self.favorites.contains(self.id()),
                Control::Favorite,
            )
        };
        let [x, y, w, h] = r;
        if contains(r, mouse) {
            f.rect(r, color(p.accent, 0.1));
        }
        if filter && active {
            f.rect([x, y + h - 2., w, 2.], color(p.accent, 1.));
        }
        star(f, [x + 3., y + h / 2. - 10., 20., 20.], active, p);
        centered(
            f,
            if filter { "album.only" } else { "album.star" },
            if filter {
                "只看收藏"
            } else if active {
                "已收藏"
            } else {
                "收藏"
            },
            [x + 23., y + 10., w - 24., 26.],
            15.,
            p.soft,
        );
        let caption = f.text.last().unwrap().value.clone();
        let status = if filter {
            if active { "已开启" } else { "已关闭" }
        } else if active {
            "已收藏"
        } else {
            "未收藏"
        };
        let name = if caption.contains(status) {
            caption
        } else {
            format!("{caption}，{status}")
        };
        b.push(Button::named(
            format!("gallery/{action:?}"),
            name,
            r,
            Action::Gallery(action),
        ));
    }
    fn people_menu(
        &self,
        f: &mut Frame,
        b: &mut Vec<Button>,
        p: &Palette,
        mouse: (f32, f32),
        highlight: usize,
    ) {
        let options = self.people();
        let h = options.len().div_ceil(2) as f32 * 42. + 12.;
        let panel = [13., 152., 336., h];
        f.begin_modal();
        b.clear();
        hot(b, SCREEN, Control::Dismiss);
        f.rect([11., 151., 340., h + 5.], color(p.soft, 0.22));
        f.rect(panel, color(p.paper, 1.));
        for (i, (person, n)) in options.into_iter().enumerate() {
            let x = 19. + (i % 2) as f32 * 162.;
            let y = 158. + (i / 2) as f32 * 42.;
            let row = [x, y, 162., 42.];
            let active = self.person == person;
            if active || contains(row, mouse) || (i == highlight && !contains(panel, mouse)) {
                f.rect(row, color(p.accent, if active { 0.14 } else { 0.08 }));
            }
            word(
                f,
                &format!("album.person.{i}"),
                person_name(person),
                [x + 9., y + 7., 109., 30.],
                16.,
                if active { p.accent } else { p.ink },
            );
            word(
                f,
                &format!("album.number.{i}"),
                &n.to_string(),
                [x + 118., y + 10., 34., 24.],
                13.,
                p.soft,
            );
            f.text.last_mut().unwrap().style.right_aligned = true;
            hot(b, row, Control::Person(person));
        }
    }
    pub(super) fn no_matches(
        &self,
        f: &mut Frame,
        b: &mut Vec<Button>,
        p: &Palette,
        mouse: (f32, f32),
    ) {
        star(f, [757., 268., 34., 34.], true, p);
        centered(
            f,
            "album.no_matches",
            if self.only_favorites {
                "还没有符合条件的收藏"
            } else {
                "当前范围没有可查看的 CG"
            },
            [490., 323., 568., 48.],
            22.,
            p.ink,
        );
        centered(
            f,
            "album.help",
            if self.only_favorites {
                "点击差分旁的星标，单独收藏喜欢的画面。"
            } else {
                "试试其他人物，或切换至全部场景。"
            },
            [450., 375., 648., 38.],
            16.,
            p.soft,
        );
        let r = [674., 431., 200., 48.];
        if contains(r, mouse) {
            f.rect(r, color(p.accent, 0.1));
        }
        centered(
            f,
            "album.clear",
            "清除筛选",
            [674., 439., 200., 32.],
            17.,
            p.accent,
        );
        f.rect([711., 475., 126., 1.], p.rule());
        hot(b, r, Control::ResetFilters);
    }
}
