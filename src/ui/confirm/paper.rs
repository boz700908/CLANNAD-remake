//! Drawing shared by menu, settings and resource confirmations.
use super::{Frame, Layout, Rect};
use crate::fonts::{DEFAULT_FAMILY, FontTarget};
use crate::render::{CONFIRM_TEXTURE, TextStyle};
use crate::ui::settings_design::{color, rounded_all_corners as rounded};
use glyphon::Weight;

type Rgb = [u8; 3];

pub(in crate::ui) struct Paper {
    pub dark: bool,
    pub ink: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    line: Rgb,
    star: Rgb,
}

impl Paper {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                ink: [252, 249, 243],
                muted: [210, 227, 237],
                accent: [191, 235, 231],
                line: [127, 166, 188],
                star: [242, 218, 177],
            }
        } else {
            Self {
                dark,
                ink: [35, 75, 80],
                muted: [71, 100, 97],
                accent: [54, 117, 101],
                line: [131, 180, 170],
                star: [104, 161, 149],
            }
        }
    }

    pub fn draw(&self, frame: &mut Frame, layout: &Layout) {
        let [x, y, w, h] = layout.card;
        let (top, bottom, rim) = if self.dark {
            ([45, 70, 100], [30, 52, 80], [187, 216, 231])
        } else {
            ([255, 255, 253], [225, 247, 241], [255; 3])
        };
        for (spread, alpha) in [(10., 0.035), (5., 0.055), (1., 0.08)] {
            rounded(
                frame,
                [
                    x - spread,
                    y + 6. - spread,
                    w + 2. * spread,
                    h + 2. * spread,
                ],
                color([15, 44, 58], alpha),
                20. + spread,
                0.,
            );
        }
        rounded(frame, layout.card, color(top, 0.97), 20., 0.);
        frame.quads.last_mut().unwrap().bottom_tint = color(bottom, 0.94);
        rounded(frame, layout.card, color(rim, 0.85), 20., 1.);
        rounded(
            frame,
            [x + 6., y + 6., w - 12., h - 12.],
            color(self.line, 0.64),
            15.,
            1.,
        );
        ornament(
            frame,
            [x - 17., y - 16., 114., 82.],
            [0., 0., 192., 138.],
            [255; 3],
        );
        ornament(
            frame,
            [x + w - 67., y + h - 45., 78., 54.],
            [200., 0., 134., 92.],
            [255; 3],
        );

        let cx = x + w * 0.5;
        let cy = layout.cancel[1] - 20.;
        let span = (w - 60.) * 0.31;
        let clear = color(self.star, 0.);
        let tint = color(self.star, 0.8);
        frame.horizontal_gradient([cx - 26. - span, cy, span, 1.], clear, tint);
        frame.horizontal_gradient([cx + 26., cy, span, 1.], tint, clear);
        ornament(
            frame,
            [cx - 19., cy - 8., 38., 17.],
            [201., 104., 54., 24.],
            self.star,
        );
    }

    pub fn button(
        &self,
        f: &mut Frame,
        rect: Rect,
        label: &str,
        accept: bool,
        danger: bool,
        selected: bool,
    ) {
        let [x, y, w, h] = rect;
        let (foreground, border, base, left, right) = match (self.dark, danger) {
            (false, false) => (
                self.accent,
                [134, 187, 171],
                [255; 3],
                [57, 126, 118],
                [74, 148, 132],
            ),
            (false, true) => (
                [164, 77, 92],
                [214, 153, 158],
                [255, 246, 246],
                [171, 82, 99],
                [190, 105, 117],
            ),
            (true, false) => (
                self.accent,
                [136, 204, 204],
                [51, 82, 109],
                [168, 220, 216],
                [208, 238, 229],
            ),
            (true, true) => (
                [255, 213, 217],
                [207, 150, 159],
                [73, 66, 91],
                [242, 180, 191],
                [255, 218, 225],
            ),
        };
        let radius = h / 2.;
        let ink = if selected {
            rounded(
                f,
                [x - 1., y + 2., w + 2., h + 2.],
                color(border, 0.27),
                radius + 1.,
                0.,
            );
            f.horizontal_gradient(rect, color(left, 1.), color(right, 1.));
            let q = f.quads.last_mut().unwrap();
            q.shape = 4.;
            q.rounding = [radius, 0.];
            rounded(
                f,
                [x + 1.5, y + 1.5, w - 3., h - 3.],
                color([255; 3], 0.25),
                radius - 1.5,
                1.,
            );
            let text = if self.dark { [22, 63, 74] } else { [255; 3] };
            for sx in [x + 15., x + w - 15.] {
                ornament(
                    f,
                    [sx - 3.5, y + 15., 7., 10.],
                    [273., 106., 14., 20.],
                    text,
                );
            }
            text
        } else {
            rounded(f, rect, color(base, 0.87), radius, 0.);
            rounded(f, rect, color(border, 0.96), radius, 1.);
            foreground
        };
        let id = if accept {
            "confirm_accept"
        } else {
            "confirm_cancel"
        };
        label_at(
            f,
            id,
            label,
            [x + 21., y + 6., w - 42., 28.],
            18.,
            ink,
            true,
        );
    }

    pub fn rule(&self, f: &mut Frame, rect: Rect) {
        f.rect(rect, color(self.line, 0.52));
    }
}

// Source rectangles use the SVG viewBox, independent of the atlas resolution.
fn ornament(f: &mut Frame, dest: Rect, [x, y, w, h]: Rect, tint: Rgb) {
    f.image(dest, CONFIRM_TEXTURE, 1.);
    let quad = f.quads.last_mut().unwrap();
    quad.uv = [x / 384., y / 144., w / 384., h / 144.];
    quad.tint = color(tint, 1.);
    quad.bottom_tint = quad.tint;
}

pub(in crate::ui) fn label_at(
    f: &mut Frame,
    id: impl Into<String>,
    value: impl Into<String>,
    rect: Rect,
    size: f32,
    [r, g, b]: Rgb,
    strong: bool,
) {
    f.styled_text(
        id,
        value,
        rect,
        size,
        [r, g, b, 255],
        TextStyle {
            centered: true,
            weight: if strong {
                Weight::SEMIBOLD
            } else {
                Weight::NORMAL
            },
            tracking: if strong { 0.045 } else { 0. },
            ..Default::default()
        },
    );
    // Use the preview's serif with default preferences, respecting custom UI families.
    if f.fonts.family(FontTarget::Ui) == DEFAULT_FAMILY {
        f.text
            .last_mut()
            .unwrap()
            .set_family_override("Noto Serif CJK SC", FontTarget::Ui);
    }
}
