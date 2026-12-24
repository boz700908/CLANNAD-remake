//! Controls for the artwork sheet, in the same logical coordinates as the pause menu.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Export,
    Replace,
    Restore,
    Layers,
    Folder,
    AddImage,
    Expand,
    Brush,
    Pair,
    Split,
    Grip,
    Back,
    Info,
    Lock,
}

impl Canvas<'_> {
    pub(super) fn icon(&mut self, icon: Icon, cx: f32, cy: f32, size: f32, ink: Rgb) {
        use Icon::*;
        let scale = size / 20.;
        let point = |[x, y]: [f32; 2]| [cx + (x - 10.) * scale, cy + (y - 10.) * scale];
        let tint = color(ink, 1.);
        let mut stroke = |points: &[[f32; 2]]| {
            for edge in points.windows(2) {
                line(self.f, point(edge[0]), point(edge[1]), tint);
            }
        };
        match icon {
            Export => {
                stroke(&[[10., 1.], [10., 12.]]);
                stroke(&[[6., 8.], [10., 12.], [14., 8.]]);
                stroke(&[[2., 12.], [2., 17.], [18., 17.], [18., 12.]]);
            }
            Replace | Restore | Lock => {
                let (start, end, radius) = match icon {
                    Replace => (200., 340., 8.),
                    Restore => (-150., 140., 8.),
                    _ => (180., 360., 4.5),
                };
                let mut arc = [[0.; 2]; 17];
                for turn in 0..if matches!(icon, Replace) { 2 } else { 1 } {
                    for (i, p) in arc.iter_mut().enumerate() {
                        let angle = (start + (end - start) * i as f32 / 16. + turn as f32 * 180.)
                            .to_radians();
                        *p = [10. + radius * angle.cos(), 10. + radius * angle.sin()];
                    }
                    stroke(&arc);
                }
                match icon {
                    Replace => {
                        stroke(&[[18., 3.], [18., 7.5], [13.5, 7.5]]);
                        stroke(&[[2., 17.], [2., 12.5], [6.5, 12.5]]);
                    }
                    Restore => stroke(&[[2., 2.], [2., 7.], [7., 7.]]),
                    _ => {
                        stroke(&[[10., 12.], [10., 15.]]);
                        rounded(
                            self.f,
                            [
                                cx - size * 0.33,
                                cy - size * 0.035,
                                size * 0.66,
                                size * 0.45,
                            ],
                            tint,
                            2.,
                            1.4,
                        );
                    }
                }
            }
            Layers => {
                stroke(&[[1., 6.], [10., 1.5], [19., 6.], [10., 10.5], [1., 6.]]);
                for y in [10., 14.] {
                    stroke(&[[1., y], [10., y + 4.5], [19., y]]);
                }
            }
            AddImage => {
                stroke(&[[11., 16.], [1., 16.], [1., 2.], [17., 2.], [17., 10.]]);
                stroke(&[[1., 13.], [6., 8.], [11., 13.]]);
                stroke(&[[13., 15.], [20., 15.]]);
                stroke(&[[16.5, 11.5], [16.5, 18.5]]);
                let [x, y] = point([12., 6.]);
                rounded(self.f, [x - 2., y - 2., 4., 4.], tint, 2., 1.2);
            }
            Folder => stroke(&[
                [1., 16.],
                [1., 3.],
                [7., 3.],
                [9., 5.5],
                [17., 5.5],
                [17., 9.],
                [5., 9.],
                [1., 16.],
                [15., 16.],
                [19., 9.],
                [17., 9.],
            ]),
            Expand => {
                for x in [2., 18.] {
                    for y in [2., 18.] {
                        stroke(&[[(x + 10.) * 0.5, y], [x, y], [x, (y + 10.) * 0.5]]);
                    }
                }
            }
            Brush => {
                stroke(&[
                    [7., 12.],
                    [14., 3.],
                    [17., 2.],
                    [18., 4.],
                    [17., 6.],
                    [10., 13.],
                    [7., 12.],
                ]);
                stroke(&[
                    [7., 12.],
                    [5., 13.],
                    [2., 18.],
                    [7., 18.],
                    [10., 16.],
                    [10., 13.],
                ]);
            }
            Pair | Split => {
                if matches!(icon, Split) {
                    stroke(&[[10., 0.], [10., 20.]]);
                    stroke(&[[7., 3.], [2., 3.], [2., 17.], [7., 17.]]);
                    stroke(&[[13., 3.], [18., 3.], [18., 17.], [13., 17.]]);
                } else {
                    for x in [1.5, 11.5] {
                        rounded(
                            self.f,
                            [point([x, 0.])[0], cy - 7. * scale, 7. * scale, 14. * scale],
                            tint,
                            1.5,
                            1.4,
                        );
                    }
                }
            }
            Grip => {
                stroke(&[[7., 6.], [3., 10.], [7., 14.]]);
                stroke(&[[13., 6.], [17., 10.], [13., 14.]]);
            }
            Back => {
                stroke(&[[19., 10.], [2., 10.]]);
                stroke(&[[9., 3.], [2., 10.], [9., 17.]]);
            }
            Info => {
                stroke(&[[10., 9.], [10., 15.]]);
                stroke(&[[10., 5.], [10., 6.5]]);
                rounded(
                    self.f,
                    [cx - size * 0.45, cy - size * 0.45, size * 0.9, size * 0.9],
                    tint,
                    size * 0.45,
                    1.3,
                );
            }
        }
    }

    pub(super) fn diamond(&mut self, x: f32, y: f32, size: f32, ink: Rgb, hollow: bool) {
        rounded(
            self.f,
            [x - size / 2., y - size / 2., size, size],
            color(ink, 1.),
            0.35,
            if hollow { 1. } else { 0. },
        );
        let quad = self.f.quads.last_mut().unwrap();
        quad.pivot = [x, y];
        quad.rotation = std::f32::consts::FRAC_PI_4;
    }

    pub(super) fn rule(&mut self, x: f32, y: f32, end: f32) {
        if end - x < 22. {
            return;
        }
        let ink = [192, 161, 141];
        self.f
            .horizontal_gradient([x, y, end - x, 1.], color(ink, 0.55), color(PINE, 0.));
        self.diamond(x, y + 0.5, 5., ink, false);
    }

    pub(super) fn circle(&mut self, x: f32, y: f32, r: f32, ink: Rgb, alpha: f32) {
        rounded(
            self.f,
            [x - r, y - r, 2. * r, 2. * r],
            color(ink, alpha),
            r,
            0.,
        );
    }

    pub(super) fn arrow(&mut self, x: f32, y: f32, delta: i32, floating: bool) {
        let t = self.target([x - 21., y - 21., 42., 42.], Control::Step(delta));
        if floating {
            self.circle(x, y + 1., 22., INK, 0.09);
            self.circle(x, y, 21., PAPER, 1.);
        }
        self.circle(x, y, 21., PINE, 0.1 * t);
        self.chevron(x, y, delta, INK);
    }

    pub(super) fn chevron(&mut self, x: f32, y: f32, delta: i32, ink: Rgb) {
        self.f.icon(
            [x - 9., y - 9., 18., 18.],
            UiIcon::ChevronDown,
            color(ink, 1.),
        );
        let q = self.f.quads.last_mut().unwrap();
        q.pivot = [x, y];
        q.rotation = -std::f32::consts::FRAC_PI_2 * delta as f32;
    }

    pub(super) fn heading(&mut self, card: Rect, s: &str, ornament: bool) {
        let [x, y, w, _] = card;
        let t = self.target([x + 10., y + 12., 42., 42.], Control::Back);
        self.circle(x + 31., y + 33., 21., PINE, 0.10 * t);
        self.icon(Icon::Back, x + 31. - 2. * t, y + 33., 21., INK);
        let end = x + 57. + s.chars().count() as f32 * 22.;
        self.text([x + 57., y + 12., end - x - 51., 42.], s, 20., INK, true);
        self.f.text.last_mut().unwrap().accessible_heading = Some(0);
        self.rule(
            end + 15.,
            y + 33.,
            if ornament { x + w - 82. } else { x + 224. },
        );
        if ornament {
            self.image(
                [x + w - 75., y + 16., 50., 34.],
                CONFIRM_TEXTURE,
                [200. / 384., 0., 134. / 384., 92. / 144.],
            );
        }
    }

    fn underline(&mut self, [x, y, w, h]: Rect, t: f32, ink: Rgb) {
        if t > 0. {
            self.f.rect(
                [
                    x + w * 0.5 - (w - 16.) * 0.5 * t,
                    y + h - 5.,
                    (w - 16.) * t,
                    1.,
                ],
                color(ink, t),
            );
        }
    }

    pub(super) fn link(&mut self, r: Rect, c: Control, s: &str, icon: Option<Icon>, active: bool) {
        let t = self.target(r, c);
        let [x, y, w, h] = r;
        let ink = if matches!(c, Control::Export(_)) {
            [64, 91, 96]
        } else if matches!(c, Control::Inspect(_)) && !active {
            MUTED
        } else {
            PINE
        };
        if t > 0. {
            rounded(self.f, r, color(PINE, 0.075 * t), 4., 0.);
        }
        self.underline(r, if active { 1. } else { t }, ink);
        let rect = if let Some(icon) = icon {
            self.icon(icon, x + 19., y + h * 0.5 - t, 19., ink);
            [x + 36., y, w - 39., h]
        } else {
            r
        };
        self.text(rect, s, 16., ink, icon.is_some());
        self.bind_caption(c);
    }

    pub(super) fn commands(&mut self, right: f32, y: f32, short: bool) {
        let w = if short { 78. } else { 110. };
        self.link(
            [right - 2. * w - 18., y, w, 43.],
            Control::Export(false),
            if short { "导出" } else { "导出图片" },
            Some(Icon::Export),
            false,
        );
        self.f
            .rect([right - w - 9., y + 12., 1., 19.], color(PINE, 0.26));
        self.link(
            [right - w, y, w, 43.],
            Control::Import(false),
            if short { "替换" } else { "替换图片" },
            Some(Icon::Replace),
            false,
        );
    }

    // Fade to paper at both ends, including the two fine horizontal rules.
    fn wash(&mut self, [x, y, w, h]: Rect, ink: Rgb, alpha: f32) {
        let clear = color(ink, 0.);
        let solid = color(ink, alpha);
        let edge = w * 0.32;
        self.f.horizontal_gradient([x, y, edge, h], clear, solid);
        self.f.rect([x + edge, y, w - edge * 2., h], solid);
        self.f
            .horizontal_gradient([x + w - edge, y, edge, h], solid, clear);
    }
    pub(super) fn decision(&mut self, right: f32, y: f32, label: &str, restore: bool) {
        let (ink, accent, mark) = if restore {
            ([134, 69, 76], [181, 99, 105], [183, 117, 117])
        } else {
            ([32, 94, 80], [63, 142, 120], [87, 144, 128])
        };
        let w = if label.chars().count() > 4 {
            200.
        } else {
            132.
        };
        let x = right - w;
        let cancel = [x - 88., y, 74., 42.];
        let t = self.target(cancel, Control::Cancel);
        self.text(cancel, "取消", 16., if t > 0. { INK } else { MUTED }, false);
        self.bind_caption(Control::Cancel);
        self.underline(cancel, t, INK);
        let r = [x, y, w, 42.];
        let t = self.target(r, Control::Apply);
        self.wash(r, accent, 0.11 + 0.11 * t);
        let inset = w * 0.07 * (1. - t);
        for top in [y, y + 41.] {
            self.wash([x + inset, top, w - 2. * inset, 1.], accent, 0.48);
        }
        let dx = 13. - 3. * t;
        for cx in [x + dx, right - dx] {
            self.diamond(cx, y + 21., 5., mark, false);
        }
        self.text([x + 20., y, w - 40., 42.], label, 17., ink, false);
        self.bind_caption(Control::Apply);
        let style = &mut self.f.text.last_mut().unwrap().style;
        style.tracking = 0.08;
        style.weight = glyphon::Weight::SEMIBOLD;
    }
}
