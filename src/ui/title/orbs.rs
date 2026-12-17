//! Lights in grove coordinates, independent of window size and frame rate.
use std::f32::consts::TAU;

// Centers in the original 1280 × 960 grove, in collection order. Each atlas cell
// contains only the light so the repainted grass remains visible through its halo.
const ORB_CENTERS: [(u16, u16); 13] = [
    (274, 759),
    (367, 776),
    (261, 836),
    (227, 651),
    (367, 847),
    (448, 902),
    (162, 740),
    (411, 719),
    (430, 785),
    (311, 659),
    (250, 899),
    (165, 647),
    (361, 687),
];
pub(super) const COUNT: usize = ORB_CENTERS.len();

// Third row, first cell of lights.png: a soft round halo without star rays.
pub(super) const SOFT_GLOW_UV: [f32; 4] = [0., 0.5, 0.25, 0.25];
const RADIUS: f32 = 48.;

// All 13 anchors plus 60 units on each side for the halo and drift.
// Fit this fixed patch once, so unlocking another light never moves earlier ones.
const PATCH: [f32; 4] = [126., 403., 335., 312.];

pub(super) fn rects(
    count: usize,
    ms: u64,
    animated: bool,
    visible: [f32; 4],
) -> impl Iterator<Item = [f32; 4]> {
    let [left, top, width, height] = visible;
    let [x, y, w, h] = PATCH;
    let scale = 1_f32.min(width / w).min(height / h);
    let dx = (x * scale).min(left + width - w * scale).max(left) - x * scale;
    let dy = (y * scale).min(top + height - h * scale).max(top) - y * scale;

    ORB_CENTERS
        .iter()
        .take(count)
        .enumerate()
        .map(move |(i, &(x, y))| {
            let mut cx = 65. + f32::from(x) * 0.75;
            let mut cy = -22. + f32::from(y) * 0.75;
            if animated {
                // Each axis drifts independently. Wrap before converting to f32.
                let wave = |period: u64, phase: f32| {
                    (TAU * ((ms % period) as f32 / period as f32 + phase)).sin()
                };
                let seed = i as f32;
                cx += 3.8 * wave(24_600 + 813 * i as u64, seed * 0.37);
                cy += 6.5 * wave(16_800 + 579 * i as u64, seed * 0.61 + 0.2);
            }
            let size = 2. * RADIUS * scale;
            [
                dx + (cx - RADIUS) * scale,
                dy + (cy - RADIUS) * scale,
                size,
                size,
            ]
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: [f32; 4] = [0., 0., 1280., 720.];

    #[test]
    fn unlocking_does_not_reposition_lights_and_reduced_motion_is_static() {
        for visible in [FULL, [0., 72., 1280., 576.], [260., 0., 760., 720.]] {
            let all = rects(COUNT, 0, false, visible).collect::<Vec<_>>();
            for count in 0..=COUNT {
                assert_eq!(
                    rects(count, 5217, false, visible).collect::<Vec<_>>(),
                    all[..count]
                );
            }
        }
        assert_eq!(
            rects(1, 0, false, FULL).next().unwrap(),
            [222.5, 499.25, 96., 96.]
        );
    }

    #[test]
    fn drift_is_slow_and_collecting_the_last_light_does_not_change_it() {
        let at = |ms| rects(COUNT, ms, true, FULL).collect::<Vec<_>>();
        assert_ne!(at(0), at(4000));
        for ms in (0..36_000).step_by(500) {
            let now = at(ms);
            assert_eq!(
                rects(COUNT - 1, ms, true, FULL).collect::<Vec<_>>(),
                now[..COUNT - 1]
            );
            for ([x, y, w, h], next) in now.into_iter().zip(at(ms + 1000)) {
                assert_eq!([w, h], [96., 96.]);
                assert!((x - next[0]).hypot(y - next[1]) < 2.7);
            }
        }
    }
}
