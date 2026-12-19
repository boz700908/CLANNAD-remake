//! Timeline pages use the whole surface, including space outside the 16:9 scene.
use super::*;
use crate::render::layout::Placement;

impl Timeline {
    pub(super) fn right(&self) -> f32 {
        self.screen_bounds[2]
    }

    pub(super) fn footer(&self) -> f32 {
        self.screen_bounds[3] - 40.
    }

    /// Runtime input uses authored UI coordinates; the page lays out from its own top left.
    pub(in crate::ui) fn local(&self, point: (f32, f32)) -> (f32, f32) {
        if point == (-1., -1.) {
            return point;
        }
        (
            point.0 - self.screen_bounds[0],
            point.1 - self.screen_bounds[1],
        )
    }

    pub(in crate::ui) fn set_screen_bounds(&mut self, bounds: Rect) {
        if self.screen_bounds == bounds {
            return;
        }
        let fit = self.zoom <= self.min_zoom() + f32::EPSILON;
        let old = self.screen_bounds;
        self.screen_bounds = bounds;
        if fit {
            self.fit();
        } else {
            self.x += (bounds[2] - old[2]) * 0.5;
            self.y += (bounds[3] - old[3]) * 0.5;
            self.clamp_pan();
        }
        self.scroll_directory(0.);
        self.cards.clear();
        self.drag = None;
        self.dragged = false;
        self.mini_drag = None;
        self.last_click = None;
        self.node_word_pressed = false;
        self.last_node_word_click = None;
    }

    /// Keep drawing, clip rectangles and hit targets in the same screen coordinates.
    pub(super) fn place_frame(&self, frame: &mut Frame, buttons: &mut [Button]) {
        let [x, y, _, _] = self.screen_bounds;
        let shift = |r: &mut Rect| {
            r[0] += x;
            r[1] += y;
        };
        for quad in &mut frame.quads {
            shift(&mut quad.rect);
            quad.pivot[0] += x;
            quad.pivot[1] += y;
            quad.placement = Placement::Ui;
        }
        for text in &mut frame.text {
            shift(&mut text.rect);
            if let Some(clip) = &mut text.clip {
                shift(clip);
            }
            text.placement = Placement::Ui;
        }
        if let Some(clip) = &mut frame.underlay_clip {
            shift(clip);
        }
        for button in buttons {
            shift(&mut button.rect);
        }
    }
}
