//! Extras and its subpages have different clipping, text and blur layers.
//! Dissolve their finished compositions, keeping controls on the live page.
use super::{Frame, Renderer, Vertex};
use anyhow::Result;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CollectionPage {
    Index,
    Detail,
}

#[derive(Default)]
pub(super) struct Transition {
    last: Option<Frame>,
    snapshot: Option<Snapshot>,
}

pub(super) struct Snapshot {
    pub(super) group: wgpu::BindGroup,
    started: Option<Instant>,
    opacity: [f32; 2],
}

// Lead with the right edge on entry, and the left edge on return.
fn opacity(page: CollectionPage, ms: f32) -> [f32; 2] {
    let duration = if page == CollectionPage::Detail {
        280.
    } else {
        230.
    };
    let t = (ms / duration).clamp(0., 1.);
    let fade = |x: f32| {
        let x = x.clamp(0., 1.);
        1. - x * x * (3. - 2. * x)
    };
    let early = fade(t / 0.82);
    let late = fade((t - 0.18) / 0.82);
    if page == CollectionPage::Detail {
        [late, early]
    } else {
        [early, late]
    }
}

impl Snapshot {
    pub(super) fn append_vertices(&self, vertices: &mut Vec<Vertex>) {
        for (x, y) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
            let uv = [x as f32, y as f32];
            vertices.push(Vertex {
                position: [2. * uv[0] - 1., 1. - 2. * uv[1]],
                uv,
                color: [1., 1., 1., self.opacity[x]],
                ..bytemuck::Zeroable::zeroed()
            });
        }
    }
}

impl Renderer {
    // Replay the last successfully presented page only once. This needs no
    // swapchain readback or COPY_SRC support on mobile. During a quick reversal,
    // include the partially dissolved page still visible on the previous frame.
    fn capture_page(&mut self, last: &Frame, prior: Option<&Snapshot>) -> Result<Option<Snapshot>> {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Extras outgoing page"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        if !self.paint(last, Some(&view), prior)? {
            return Ok(None);
        }
        Ok(Some(Snapshot {
            group: self.textures.bind_snapshot(&self.device, &texture),
            started: None,
            opacity: [1.; 2],
        }))
    }

    pub fn draw(&mut self, frame: Frame) -> Result<bool> {
        let Some(page) = frame.collection_page else {
            self.collection = Transition::default();
            return self.paint(&frame, None, None);
        };
        let mut snapshot = self.collection.snapshot.take();
        if let Some(last) = self
            .collection
            .last
            .take_if(|old| old.collection_page != Some(page))
        {
            snapshot = self.capture_page(&last, snapshot.as_ref())?;
        }
        if let Some(image) = &mut snapshot
            && let Some(start) = image.started
        {
            image.opacity = opacity(page, start.elapsed().as_secs_f32() * 1000.);
            if image.opacity == [0.; 2] {
                snapshot = None;
            }
        }
        let drawn = self.paint(&frame, None, snapshot.as_ref())?;
        if drawn {
            // First-time texture uploads must not consume the animation.
            if let Some(image) = &mut snapshot {
                image.started.get_or_insert_with(Instant::now);
            }
            self.collection.last = Some(frame);
        }
        self.collection.snapshot = snapshot;
        Ok(drawn)
    }
}

#[test]
fn outgoing_page_fades_progressively_in_opposite_directions() {
    for (page, duration) in [(CollectionPage::Detail, 280), (CollectionPage::Index, 230)] {
        let mut prev = opacity(page, 0.);
        assert_eq!(prev, [1.; 2]);
        for ms in 1..=duration {
            let next = opacity(page, ms as f32);
            assert!(next[0] <= prev[0] && next[1] <= prev[1]);
            prev = next;
        }
        assert_eq!(prev, [0.; 2]);
        let [left, right] = opacity(page, duration as f32 * 0.5);
        assert_eq!(left > right, page == CollectionPage::Detail);
        assert!((left + right - 1.).abs() < 0.001);
    }
}
