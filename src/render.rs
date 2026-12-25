mod frost;
mod collection;
pub(crate) use collection::CollectionPage;
pub(crate) mod layout;
pub(crate) mod hd_art;
pub(crate) mod original_art;
mod textures;
use crate::fonts::{self, FontPreferences, FontTarget, TextMode};
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use clannad_remake::story::Scene;
use glyphon::cosmic_text::{Align, Wrap};
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight,
};
use std::{collections::HashMap, sync::Arc};
use wgpu::util::DeviceExt;
use winit::{event_loop::ActiveEventLoop, window::Window};

#[cfg(not(target_os = "android"))]
const MOUSE_GUIDE_SHADER: &str = include_str!("render/mouse_guide.wgsl");
// Android hides the keyboard/mouse settings page. Adreno's older shader compiler
// crashes on its nested curve loops even when the guide is never drawn.
#[cfg(target_os = "android")]
const MOUSE_GUIDE_SHADER: &str = "
fn mouse_shell(uv: vec2<f32>, size: vec2<f32>, part: f32, tint: vec4<f32>, stroke: f32) -> vec4<f32> {
    return vec4<f32>(0.0);
}";

pub use layout::{H, W};
use layout::{Layout, Placement};
pub const KEY_PRESENTED_TEXTURE: usize = 10;
pub const KEY_PRESENTED_ASSET: &str = "g00/SPSCKEY10.g00";
pub const KEY_PRESENTED_SIZE: [f32; 2] = [480., 141.];
pub const TITLE_BACKGROUND_TEXTURE: usize = 11;
pub const TITLE_WORDMARK_TEXTURE: usize = 12;
pub const TITLE_RUBY_TEXTURE: usize = 13;
pub const TITLE_COPYRIGHT_TEXTURE: usize = 14;
pub const TITLE_BACKGROUND_ASSET: &str = "assets/art/title-v1/grove.png";
// Keep UI art after the generated chapter and opening sequence indices.
pub const STAFF_ALBUM_TEXTURE: usize = 17
    + clannad_remake::assets::CHAPTER_ART.len()
    + clannad_remake::movies::SLOTS
    + clannad_remake::credits::PHOTO_COUNT;
pub const STAFF_ORNAMENTS_TEXTURE: usize = STAFF_ALBUM_TEXTURE + 1;
pub const STAFF_DEDICATION_TEXTURE: usize = STAFF_ALBUM_TEXTURE + 2;
pub const TITLE_LETTERS_TEXTURE: usize = STAFF_DEDICATION_TEXTURE + 1;
pub const TITLE_LIGHTS_TEXTURE: usize = TITLE_LETTERS_TEXTURE + 1;
pub const CG_THUMBNAILS_TEXTURE: usize = TITLE_LIGHTS_TEXTURE + 1;
pub const ACHIEVEMENT_ICONS_TEXTURE: usize = CG_THUMBNAILS_TEXTURE + 1;
pub const TIMELINE_NAV_TEXTURE: usize = ACHIEVEMENT_ICONS_TEXTURE + 1;
pub const UI_ICONS_TEXTURE: usize = TIMELINE_NAV_TEXTURE + 3;
pub const GAMEPAD_TEXTURE: usize = UI_ICONS_TEXTURE + 1;
pub const CONFIRM_TEXTURE: usize = GAMEPAD_TEXTURE + 1;
pub const HILL_ENVIRONMENT_TEXTURE: usize = CONFIRM_TEXTURE + 1;
pub(crate) const EDIT_PREVIEW_TEXTURE: usize = HILL_ENVIRONMENT_TEXTURE + 1;
pub(crate) const SAVE_BOOKS_TEXTURE: usize = EDIT_PREVIEW_TEXTURE + 1;
pub const TV_ENDING_TEXTURE: usize = SAVE_BOOKS_TEXTURE + 1;
#[derive(Clone, Copy)]
pub enum UiIcon {
    Reset = 0,
    Selected = 1,
    Folder = 3,
    Spinner = 4,
    ChevronDown = 2,
    ImportSaves = 5,
    Search,
    Fork,
    Star,
    StarFill,
    Book,
    Ribbon,
    Forward,
    Close,
    Listen,
    Stop,
}

pub type Rect = [f32; 4];

// Opening bindings have descriptive filenames instead of chapter IDs.
pub(crate) const OPENING_ART: &[(&str, Scene)] = &[
    ("BG300", Scene::Snow),
    ("BG031", Scene::Road),
    ("BG033", Scene::Gate),
    ("BG080", Scene::Sky),
    ("BG011", Scene::Uphill),
    ("FGNG01A", Scene::NagisaA),
    ("FGNG01B", Scene::NagisaB),
    ("FGNG01C", Scene::NagisaC),
    ("FGNG01D", Scene::NagisaD),
    ("FGNG01E", Scene::NagisaE),
];

pub fn scene_texture(scene: Scene) -> usize {
    match scene {
        Scene::Black | Scene::White | Scene::Chapter => 0,
        Scene::Hill => 1,
        Scene::Snow => 2,
        Scene::Road => 3,
        Scene::Gate => 4,
        Scene::Sky => 5,
        Scene::NagisaA => 6,
        Scene::NagisaB => 7,
        Scene::NagisaC => 8,
        Scene::NagisaD => 9,
        Scene::NagisaE => 15,
        Scene::Uphill => 16,
    }
}
#[derive(Clone)]
pub struct Quad {
    pub original: Option<original_art::Key>,
    pub rect: Rect,
    pub placement: Placement,
    pub texture: usize,
    /// Save and chapter previews use the bundled artwork.
    pub standard_art: bool,
    /// Timeline and save previews decode asynchronously into a small texture cache.
    pub thumbnail: bool,
    /// Keep logical viewport coordinates during menu transitions while fading with the layer.
    pub fixed_in_menu: bool,
    pub tint: [f32; 4],
    pub bottom_tint: [f32; 4],
    /// Mix the surface artwork with this color before applying its animated alpha.
    pub overlay_tint: [f32; 4],
    pub bottom_overlay_tint: [f32; 4],
    horizontal_gradient: bool,
    pub additive: bool,
    pub shape: f32,
    pub rotation: f32,
    pub pivot: [f32; 2],
    pub uv: Rect,
    pub rounding: [f32; 2],
}
#[derive(Clone)]
pub struct Text {
    pub id: String,
    pub value: String,
    /// The widget that supplied this caption, before layout or animation.
    pub(crate) accessible_owner: Option<String>,
    pub(crate) accessible_heading: Option<u8>,
    pub rect: Rect,
    pub placement: Placement,
    pub size: f32,
    pub color: [u8; 4],
    pub style: TextStyle,
    pub font: FontTarget,
    /// Flow layout has already applied the player's size to this text and its bounds.
    pub font_size_is_final: bool,
    /// Whole-surface animation scale, applied after shaping around the text origin.
    pub presentation_scale: f32,
    /// Logical viewport, transformed together with the containing menu.
    pub clip: Option<Rect>,
    family_override: Option<FontOverride>,
    /// UTF-8 byte offset and text size of a trailing caption.
    caption: Option<(usize, f32)>,
}
#[derive(Clone)]
enum FontOverride {
    Sample(String, FontTarget),
    Fixed(&'static str),
}
impl Text {
    pub(crate) fn effective_size(&self, fonts: &FontPreferences) -> f32 {
        if self.font_size_is_final || matches!(self.family_override, Some(FontOverride::Fixed(_))) {
            return self.size;
        }
        let preferred = self.size * fonts.size_scale(self.font);
        if self.font != FontTarget::Ui || preferred <= self.size {
            return preferred;
        }
        // Keep menu labels inside their authored cells. The window transform still
        // applies afterwards, so resizing and pointer coordinates share one scale.
        let width = self.rect[2].max(1.);
        let lines: f32 = self
            .value
            .split('\n')
            .map(|line| {
                let units: f32 = line
                    .chars()
                    .map(|c| if c.is_ascii() { 0.6 } else { 1. })
                    .sum();
                (units * preferred / width).ceil().max(1.)
            })
            .sum();
        preferred.min((self.rect[3] / (lines * 1.5)).max(self.size))
    }
    fn effective_color(&self, fonts: &FontPreferences) -> [u8; 4] {
        if matches!(self.family_override, Some(FontOverride::Fixed(_))) {
            return self.color;
        }
        fonts
            .text_color(self.font)
            .map_or(self.color, |[r, g, b]| [r, g, b, self.color[3]])
    }
    pub fn set_family_override(&mut self, family: &str, target: FontTarget) {
        self.family_override = Some(FontOverride::Sample(family.to_owned(), target));
    }
    /// Use the authored family, color and effects for this label.
    pub fn set_fixed_font(&mut self, family: &'static str) {
        self.family_override = Some(FontOverride::Fixed(family));
    }
    fn effective_family<'a>(&'a self, fonts: &'a FontPreferences) -> &'a str {
        match &self.family_override {
            Some(FontOverride::Fixed(name)) => name,
            Some(FontOverride::Sample(name, _)) => name,
            None => fonts.family(self.font),
        }
    }
    fn uses_bold(&self, fonts: &FontPreferences) -> bool {
        match &self.family_override {
            Some(FontOverride::Fixed(_)) => false,
            Some(FontOverride::Sample(_, target)) => fonts.bold(*target),
            None => fonts.bold(self.font),
        }
    }
    pub fn append_caption(&mut self, caption: &str, size: f32) {
        self.value.push(' '); // An en space at the heading size.
        self.caption = Some((self.value.len(), size));
        self.value.push_str(caption);
    }
    /// Resolve user typography per role without changing authored title treatments.
    fn effective_style(&self, fonts: &FontPreferences) -> TextStyle {
        let mut style = self.style;
        if matches!(self.family_override, Some(FontOverride::Fixed(_))) {
            return style;
        }
        if self.uses_bold(fonts) {
            style.weight = Weight::BOLD;
        }
        if fonts.outline(self.font) && style.outline.is_none() {
            let [r, g, b, a] = self.effective_color(fonts);
            let brightness = u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722;
            let contrast = if brightness >= 128 * 10000 { 0 } else { 255 };
            let [r, g, b] = fonts.outline_color(self.font).unwrap_or([contrast; 3]);
            style.outline = Some(([r, g, b, a], 0.7));
        }
        if fonts.shadow(self.font) && style.shadow.is_none() {
            let [r, g, b] = fonts.color(self.font, crate::fonts::FontColor::Shadow);
            style.shadow = Some((
                [r, g, b, (u16::from(self.color[3]) * 3 / 4) as u8],
                [2., 2.],
            ));
        }
        style
    }
}
#[derive(Clone, Copy)]
pub struct TextStyle {
    pub italic: bool,
    pub weight: Weight,
    pub centered: bool,
    pub right_aligned: bool,
    pub tracking: f32,
    pub scale: f32,
    /// Color and radius in logical pixels. The fill is drawn after the outline.
    pub outline: Option<([u8; 4], f32)>,
    pub shadow: Option<([u8; 4], [f32; 2])>,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            weight: Weight::NORMAL,
            italic: false,
            centered: false,
            right_aligned: false,
            tracking: 0.,
            scale: 1.,
            outline: None,
            shadow: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ArtKey {
    Bundled(usize),
    Original(original_art::Key),
}

#[derive(Clone, Default)]
pub struct Frame {
    pub(crate) collection_page: Option<CollectionPage>,
    pub(crate) edit_preview: Option<std::sync::Arc<image::RgbaImage>>,
    pub(crate) upcoming: Vec<ArtKey>,
    pub(crate) fast_forward: bool,
    pub original_canvas_bounds: Option<Rect>,
    pub original_pack: Option<std::sync::Arc<original_art::Pack>>,
    pub quads: Vec<Quad>,
    /// Currently displayed confirmation portrait, or the title's next quit choice.
    pub dialog_portrait: Option<usize>,
    /// Page-wide layout policy, shared with pointer mapping in the runtime.
    pub ignore_safe_area: bool,
    pub hd_art: bool,
    /// Large timeline cards can sharpen in place without delaying presentation.
    pub(crate) refine_thumbnails: bool,
    pub text: Vec<Text>,
    pub(crate) accessible_status: Vec<String>,
    pub fonts: FontPreferences,
    pub text_mode: TextMode,
    /// Quads and text from this point are composited above the main UI text.
    pub overlay_start: Option<(usize, usize)>,
    /// Foreground text boundary of the current modal, independent of visual overlays.
    pub(crate) accessible_modal_start: Option<usize>,
    /// End of an outgoing menu surface, below the incoming surface and its text.
    pub menu_underlay_end: Option<(usize, usize)>,
    pub frost: Option<(usize, usize, f32)>,
    /// Logical viewport for an inset stage, including rotated and oversized layers.
    pub underlay_clip: Option<Rect>,
}
impl Frame {
    pub(crate) fn announce_last_text(&mut self) {
        if cfg!(feature = "accessibility")
            && let Some(text) = self.text.last()
        {
            self.accessible_status.push(text.id.clone());
        }
    }

    pub fn with_fonts(fonts: FontPreferences) -> Self {
        Self {
            fonts,
            ..Self::default()
        }
    }
    pub fn begin_overlay(&mut self) {
        self.overlay_start
            .get_or_insert((self.quads.len(), self.text.len()));
    }
    pub(crate) fn begin_modal(&mut self) {
        self.accessible_modal_start = Some(self.text.len());
        self.begin_overlay();
    }
    /// Cinematic artwork and lettering use the full screen, independently of
    /// the dialogue and interactive UI drawn after the scene.
    pub fn scene_content(&mut self, start: (usize, usize)) {
        for quad in &mut self.quads[start.0..] {
            if quad.placement == Placement::Ui {
                quad.placement = Placement::Canvas;
            }
        }
        for text in &mut self.text[start.1..] {
            if text.placement == Placement::Ui {
                text.placement = Placement::Canvas;
            }
        }
    }
    pub fn rect(&mut self, rect: Rect, tint: [f32; 4]) {
        self.quads.push(Quad {
            placement: screen_placement(rect),
            original: None,
            standard_art: false,
            thumbnail: false,
            fixed_in_menu: false,
            rect,
            texture: 0,
            tint,
            bottom_tint: tint,
            overlay_tint: [0.; 4],
            bottom_overlay_tint: [0.; 4],
            horizontal_gradient: false,
            additive: false,
            shape: 0.,
            rotation: 0.,
            pivot: [0., 0.],
            uv: [0., 0., 1., 1.],
            rounding: [0., 0.],
        });
    }
    pub fn image(&mut self, rect: Rect, texture: usize, alpha: f32) {
        self.quads.push(Quad {
            placement: screen_placement(rect),
            original: None,
            standard_art: false,
            thumbnail: false,
            fixed_in_menu: false,
            rect,
            texture,
            tint: [1., 1., 1., alpha],
            bottom_tint: [1., 1., 1., alpha],
            overlay_tint: [0.; 4],
            bottom_overlay_tint: [0.; 4],
            horizontal_gradient: false,
            additive: false,
            shape: 0.,
            rotation: 0.,
            pivot: [0., 0.],
            uv: [0., 0., 1., 1.],
            rounding: [0., 0.],
        });
    }
    pub fn portrait_image(&mut self, rect: Rect, texture: usize, alpha: f32) {
        self.image(rect, texture, alpha);
        self.quads.last_mut().unwrap().placement = Placement::Portrait;
    }
    pub fn canvas_image(&mut self, rect: Rect, texture: usize, alpha: f32) {
        self.image(rect, texture, alpha);
        self.quads.last_mut().unwrap().placement = Placement::Canvas;
    }
    /// Scene effects share the background's cover transform and full-screen clip.
    pub fn background_image(&mut self, rect: Rect, texture: usize, alpha: f32) {
        self.image(rect, texture, alpha);
        self.quads.last_mut().unwrap().placement = Placement::Background;
    }
    pub fn background_rect(&mut self, rect: Rect, tint: [f32; 4]) {
        self.rect(rect, tint);
        self.quads.last_mut().unwrap().placement = Placement::Background;
    }
    pub fn icon(&mut self, rect: Rect, icon: UiIcon, tint: [f32; 4]) {
        self.image(rect, UI_ICONS_TEXTURE, tint[3]);
        let quad = self.quads.last_mut().unwrap();
        let index = icon as u8;
        quad.uv = [
            (index % 8) as f32 / 8.,
            (index / 8) as f32 / 2.,
            1. / 8.,
            0.5,
        ];
        quad.tint = tint;
        quad.bottom_tint = tint;
    }
    pub fn vertical_gradient(&mut self, rect: Rect, top: [f32; 4], bottom: [f32; 4]) {
        self.quads.push(Quad {
            placement: screen_placement(rect),
            original: None,
            standard_art: false,
            thumbnail: false,
            fixed_in_menu: false,
            rect,
            texture: 0,
            tint: top,
            bottom_tint: bottom,
            overlay_tint: [0.; 4],
            bottom_overlay_tint: [0.; 4],
            horizontal_gradient: false,
            additive: false,
            shape: 0.,
            rotation: 0.,
            pivot: [0., 0.],
            uv: [0., 0., 1., 1.],
            rounding: [0., 0.],
        });
    }
    pub fn horizontal_gradient(&mut self, rect: Rect, left: [f32; 4], right: [f32; 4]) {
        self.quads.push(Quad {
            placement: screen_placement(rect),
            original: None,
            standard_art: false,
            thumbnail: false,
            fixed_in_menu: false,
            rect,
            texture: 0,
            tint: left,
            bottom_tint: right,
            overlay_tint: [0.; 4],
            bottom_overlay_tint: [0.; 4],
            horizontal_gradient: true,
            additive: false,
            shape: 0.,
            rotation: 0.,
            pivot: [0., 0.],
            uv: [0., 0., 1., 1.],
            rounding: [0., 0.],
        });
    }
    pub fn glow(&mut self, rect: Rect, tint: [f32; 4], ring: bool) {
        self.quads.push(Quad {
            placement: Placement::Ui,
            original: None,
            standard_art: false,
            thumbnail: false,
            fixed_in_menu: false,
            rect,
            texture: 0,
            tint,
            bottom_tint: tint,
            overlay_tint: [0.; 4],
            bottom_overlay_tint: [0.; 4],
            horizontal_gradient: false,
            additive: true,
            shape: if ring { 2. } else { 1. },
            rotation: 0.,
            pivot: [0., 0.],
            uv: [0., 0., 1., 1.],
            rounding: [0., 0.],
        });
    }
    pub fn background_glow(&mut self, rect: Rect, tint: [f32; 4], ring: bool) {
        self.glow(rect, tint, ring);
        self.quads.last_mut().unwrap().placement = Placement::Background;
    }
    pub fn text(
        &mut self,
        id: impl Into<String>,
        value: impl Into<String>,
        rect: Rect,
        size: f32,
        color: [u8; 4],
    ) {
        self.styled_text(id, value, rect, size, color, TextStyle::default());
    }
    pub fn styled_text(
        &mut self,
        id: impl Into<String>,
        value: impl Into<String>,
        rect: Rect,
        size: f32,
        color: [u8; 4],
        style: TextStyle,
    ) {
        self.text.push(Text {
            id: id.into(),
            value: value.into(),
            accessible_owner: None,
            accessible_heading: None,
            rect,
            placement: Placement::Ui,
            size,
            color,
            style,
            font: FontTarget::Ui,
            font_size_is_final: false,
            presentation_scale: 1.,
            clip: None,
            family_override: None,
            caption: None,
        });
    }
    pub fn game_text(
        &mut self,
        id: impl Into<String>,
        value: impl Into<String>,
        rect: Rect,
        size: f32,
        color: [u8; 4],
    ) {
        self.text(id, value, rect, size, color);
        self.text.last_mut().unwrap().font = self.text_mode.primary();
    }
}
// A complete canvas image or matte represents a screen background. Smaller UI
// surfaces and previews keep their authored geometry; portraits opt in explicitly.
fn screen_placement(rect: Rect) -> Placement {
    if rect == [0., 0., W, H] {
        Placement::Background
    } else {
        Placement::Ui
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    shape: f32,
    local: [f32; 2],
    rounding: [f32; 4],
    overlay_tint: [f32; 4],
}
struct CachedText {
    buffer: Buffer,
    text: String,
    size: f32,
    width: f32,
    height: f32,
    tracking: f32,
    centered: bool,
    right_aligned: bool,
    weight: Weight,
    family: String,
    resolved_weight: Weight,
    italic: bool,
    single_line: bool,
    caption: Option<(usize, f32, Weight)>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct PresentedArtwork {
    pub path: &'static str,
    pub variant: &'static str,
}

pub struct Renderer {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    additive_pipeline: wgpu::RenderPipeline,
    tone_group: wgpu::BindGroup,
    textures: textures::TextureCache,
    presented_artwork: Vec<PresentedArtwork>,
    vertices: wgpu::Buffer,
    capacity: usize,
    fonts: FontSystem,
    family_weights: fonts::FamilyWeights,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    overlay_text_renderer: TextRenderer,
    scene_text_renderer: TextRenderer,
    menu_underlay_text_renderer: TextRenderer,
    frost: frost::Frost,
    collection: collection::Transition,
    buffers: HashMap<String, CachedText>,
    pub adapter_name: String,
    pub window: Arc<Window>,
}

impl Renderer {
    pub async fn new(window: Arc<Window>, events: &ActiveEventLoop) -> Result<Self> {
        #[cfg(target_os = "android")]
        {
            match Self::with_backends(window.clone(), events, wgpu::Backends::VULKAN).await {
                Ok(renderer) => return Ok(renderer),
                Err(error) => eprintln!("Vulkan unavailable: {error:#}"),
            }
            Self::with_backends(window, events, wgpu::Backends::GL).await
        }
        #[cfg(not(target_os = "android"))]
        Self::with_backends(window, events, wgpu::Backends::all()).await
    }

    async fn with_backends(
        window: Arc<Window>,
        events: &ActiveEventLoop,
        backends: wgpu::Backends,
    ) -> Result<Self> {
        let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(
            events.owned_display_handle(),
        ));
        descriptor.backends &= backends;
        let instance = wgpu::Instance::new(descriptor);
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: wgpu::PowerPreference::LowPower,
                ..Default::default()
            })
            .await?;
        let info = adapter.get_info();
        #[cfg(target_os = "android")]
        eprintln!("Graphics backend: {:?}", info.backend);
        let adapter_name = info.name;
        let device_descriptor = wgpu::DeviceDescriptor::default();
        #[cfg(target_os = "android")]
        let device_descriptor = wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                .using_resolution(adapter.limits()),
            ..device_descriptor
        };
        let (device, queue) = adapter.request_device(&device_descriptor).await?;
        #[cfg(target_os = "android")]
        let validation_errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        #[cfg(target_os = "android")]
        let driver_errors = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let size = window.inner_size();
        let config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("显示器不支持此图形配置")?;
        surface.configure(&device, &config);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("new 2D scene shader"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    include_str!(concat!(env!("OUT_DIR"), "/tone-curves.wgsl")),
                    "\n",
                    MOUSE_GUIDE_SHADER,
                    "\n",
                    include_str!("scene.wgsl"),
                ]
                .concat()
                .into(),
            ),
        });
        const ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x4,3=>Float32,4=>Float32x2,5=>Float32x4,6=>Float32x4];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shared scene textures"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let tone_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tone curve texture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let tone_bytes = include_bytes!(concat!(env!("OUT_DIR"), "/tone-curves.rgba"));
        let tone_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("original tone curves"),
                size: wgpu::Extent3d {
                    width: 256,
                    height: (tone_bytes.len() / (256 * 4)) as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            tone_bytes,
        );
        let tone_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("original tone curve lookup"),
            layout: &tone_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &tone_texture.create_view(&Default::default()),
                ),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene pipeline layout"),
            bind_group_layouts: &[Some(&layout), Some(&tone_layout)],
            immediate_size: 0,
        });
        let make_pipeline = |blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("new visual novel compositor"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &ATTRS,
                    })],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fragment_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        #[cfg(target_os = "android")]
        eprintln!("Graphics pipeline: scene");
        let pipeline = make_pipeline(wgpu::BlendState::ALPHA_BLENDING);
        let additive_pipeline = make_pipeline(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        macro_rules! asset_slice {
            ($bytes:expr) => {{
                let bytes: &'static [u8] = $bytes;
                Some(clannad_remake::asset_data::AssetSlice::whole(
                    clannad_remake::asset_data::embedded(bytes),
                ))
            }};
        }
        let (mut texture_bytes, hd_sources): (Vec<_>, Vec<_>) = base_textures()
        .into_iter()
        .map(|(data, path)| (data.map(|bytes| clannad_remake::asset_data::AssetSlice::whole(
            clannad_remake::asset_data::embedded(bytes),
        )), path))
        .chain(clannad_remake::assets::CHAPTER_ART.iter().map(|art| {
            (
                art.bytes.map(clannad_remake::asset_data::AssetSlice::whole),
                Some(art.path),
            )
        }))
        .unzip();
        texture_bytes.extend(std::iter::repeat_n(None, clannad_remake::movies::SLOTS));
        texture_bytes.extend(std::iter::repeat_n(
            None,
            clannad_remake::credits::PHOTO_COUNT,
        ));
        texture_bytes.extend([
            asset_slice!(include_bytes!("../assets/branding/staff/album.png")),
            asset_slice!(include_bytes!("../assets/branding/staff/ornaments.png")),
            asset_slice!(include_bytes!("../assets/branding/staff/dedication.png")),
            None, // Title letter masks are generated from the bundled font.
            asset_slice!(include_bytes!("../assets/art/title-v1/lights.png")),
            asset_slice!(include_bytes!("../assets/cg-gallery/thumbnails.jpg")),
            asset_slice!(include_bytes!("../assets/ui/achievements/icons.png")),
            None,
            None,
            None, // Three navigation maps, rasterized from the story layout on demand.
            asset_slice!(include_bytes!("../assets/ui/icons/controls.png")),
            asset_slice!(include_bytes!("../assets/ui/gamepad/controllers.png")),
            asset_slice!(include_bytes!("../assets/ui/confirm/blossom.png")),
            asset_slice!(include_bytes!("../assets/cinematics/hill/environment.png")),
        ]);
        texture_bytes.push(None); // Only used by the editor's pending preview.
        texture_bytes.push(asset_slice!(include_bytes!("../assets/ui/saves/books.png")));
        debug_assert_eq!(texture_bytes.len(), TV_ENDING_TEXTURE);
        texture_bytes.extend(
            clannad_remake::movies::TV_FILM
                .pictures
                .iter()
                .copied()
                .map(Some),
        );
        let textures = textures::TextureCache::new(layout, sampler, texture_bytes, hd_sources)?;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        eprintln!("Graphics pipeline: text");
        let fonts = fonts::font_system();
        let cache = Cache::new(&device);
        let viewport = Viewport::new(&device, &cache);
        let mut atlas = TextAtlas::new(&device, &queue, &cache, config.format);
        let text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let overlay_text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let scene_text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let menu_underlay_text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        #[cfg(target_os = "android")]
        eprintln!("Graphics pipeline: frost");
        let frost = frost::Frost::new(&device, config.format);
        let capacity = 65536;
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        #[cfg(target_os = "android")]
        {
            let driver_error = driver_errors.pop().await;
            let validation_error = validation_errors.pop().await;
            if let Some(error) = driver_error.or(validation_error) {
                anyhow::bail!("Graphics backend initialization failed: {error}");
            }
        }
        Ok(Self {
            instance,
            surface,
            device,
            queue,
            config,
            pipeline,
            additive_pipeline,
            tone_group,
            textures,
            presented_artwork: Vec::new(),
            vertices,
            capacity,
            fonts,
            family_weights: Default::default(),
            swash: SwashCache::new(),
            viewport,
            atlas,
            text_renderer,
            overlay_text_renderer,
            scene_text_renderer,
            menu_underlay_text_renderer,
            frost,
            collection: Default::default(),
            buffers: HashMap::new(),
            adapter_name,
            window,
        })
    }
    pub fn font_families(&self) -> Vec<fonts::FontFamily> {
        fonts::available_families(&self.fonts)
    }
    pub(crate) fn presented_artwork(&self) -> &[PresentedArtwork] {
        &self.presented_artwork
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if (width, height) != (self.config.width, self.config.height) {
            self.collection = Default::default();
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }
    pub fn logical_pointer(&self, x: f32, y: f32, ignore_safe_area: bool) -> (f32, f32) {
        let (scale, ox, oy) = self.geometry(ignore_safe_area);
        ((x - ox) / scale, (y - oy) / scale)
    }
    pub fn geometry(&self, ignore_safe_area: bool) -> (f32, f32, f32) {
        let transform = self.screen_layout(ignore_safe_area).ui;
        (transform.scale, transform.origin[0], transform.origin[1])
    }
    pub fn ui_bounds(&self, ignore_safe_area: bool) -> Rect {
        self.screen_layout(ignore_safe_area).ui_bounds()
    }
    pub fn surface_bounds(&self, ignore_safe_area: bool) -> Rect {
        self.screen_layout(ignore_safe_area).surface_bounds()
    }
    pub fn canvas_bounds(&self, ignore_safe_area: bool) -> Rect {
        self.screen_layout(ignore_safe_area).canvas_bounds()
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn touch_in_bounds(&self, x: f32, y: f32, ignore_safe_area: bool) -> bool {
        self.screen_layout(ignore_safe_area).contains([x, y])
    }
    fn screen_layout(&self, ignore_safe_area: bool) -> Layout {
        let (width, height) = (self.config.width as f32, self.config.height as f32);
        let bounds = [0., 0., width, height];
        #[cfg(target_os = "android")]
        let bounds = {
            use winit::platform::android::WindowExtAndroid;
            let r = self.window.content_rect();
            let [il, it, ir, ib] = layout::insets();
            let left = (r.left as f32).max(il).clamp(0., width);
            let top = (r.top as f32).max(it).clamp(0., height);
            let right = (r.right as f32).min(width - ir).clamp(0., width);
            let bottom = (r.bottom as f32).min(height - ib).clamp(0., height);
            if right > left && bottom > top {
                [left, top, right, bottom]
            } else {
                bounds
            }
        };
        // UIKit hands the surface the whole screen; the safe area comes from the
        // window's own insets pushed in by the platform shim.
        #[cfg(target_os = "ios")]
        let bounds = {
            let [il, it, ir, ib] = layout::insets();
            let left = il.clamp(0., width);
            let top = it.clamp(0., height);
            let right = (width - ir).clamp(0., width);
            let bottom = (height - ib).clamp(0., height);
            if right > left && bottom > top {
                [left, top, right, bottom]
            } else {
                bounds
            }
        };
        let [left, top, right, bottom] = bounds;
        let adaptive = cfg!(any(target_os = "android", target_os = "ios"));
        let layout = Layout::new(
            [width, height],
            [left, top, right - left, bottom - top],
            adaptive,
        );
        if ignore_safe_area {
            layout.without_safe_area()
        } else {
            layout
        }
    }
    fn paint(
        &mut self,
        frame: &Frame,
        target: Option<&wgpu::TextureView>,
        dissolve: Option<&collection::Snapshot>,
    ) -> Result<bool> {
        let layout = self.screen_layout(frame.ignore_safe_area);
        let scale = layout.ui.scale;
        let (scene_quad, scene_text, frost_amount) = frame.frost.unwrap_or((0, 0, 0.));
        let (underlay_quad, underlay_text) =
            frame.menu_underlay_end.unwrap_or((scene_quad, scene_text));
        if !self.textures.prepare(
            &self.device, &self.queue, &frame.edit_preview, &frame.quads, frame.dialog_portrait, &frame.upcoming, frame.fast_forward, frame.refine_thumbnails, &frame.original_pack,
            frame.hd_art, layout.background.scale.max(scale),
        )? {
            return Ok(false);
        }
        let mut vertices = Vec::with_capacity((frame.quads.len() + usize::from(dissolve.is_some())) * 6);
        for (index, quad) in frame.quads.iter().enumerate() {
            let inset =
                frame.underlay_clip.is_some() && index >= scene_quad && index < underlay_quad;
            let transform = layout.transform(quad.placement, inset);
            let [x, y, w, h] = quad.rect;
            for (u, v) in [(0., 0.), (0., 1.), (1., 1.), (0., 0.), (1., 1.), (1., 0.)] {
                let dx = x + u * w - quad.pivot[0];
                let dy = y + v * h - quad.pivot[1];
                let (sin, cos) = quad.rotation.sin_cos();
                let [px, py] = transform.point([
                    quad.pivot[0] + dx * cos - dy * sin,
                    quad.pivot[1] + dx * sin + dy * cos,
                ]);
                let blend = if quad.horizontal_gradient { u } else { v };
                vertices.push(Vertex {
                    position: [
                        px / self.config.width as f32 * 2. - 1.,
                        1. - py / self.config.height as f32 * 2.,
                    ],
                    uv: [quad.uv[0] + u * quad.uv[2], quad.uv[1] + v * quad.uv[3]],
                    local: [u, v],
                    rounding: [w, h, quad.rounding[0], quad.rounding[1]],
                    color: std::array::from_fn(|i| {
                        quad.tint[i] * (1. - blend) + quad.bottom_tint[i] * blend
                    }),
                    overlay_tint: std::array::from_fn(|i| {
                        quad.overlay_tint[i] * (1. - blend) + quad.bottom_overlay_tint[i] * blend
                    }),
                    shape: quad.shape,
                });
            }
        }
        if let Some(snapshot) = dissolve {
            snapshot.append_vertices(&mut vertices);
        }
        let bytes = bytemuck::cast_slice(&vertices);
        if bytes.len() > self.capacity {
            self.capacity = bytes.len().next_power_of_two();
            self.vertices = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: self.capacity as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !bytes.is_empty() {
            self.queue.write_buffer(&self.vertices, 0, bytes);
        }
        for (index, text) in frame.text.iter().enumerate() {
            let inset =
                frame.underlay_clip.is_some() && index >= scene_text && index < underlay_text;
            let scale = layout.transform(text.placement, inset).scale;
            let family = text.effective_family(&frame.fonts);
            let caption = text.caption.map(|(start, size)| {
                let weight = if text.uses_bold(&frame.fonts) {
                    Weight::BOLD
                } else {
                    Weight::NORMAL
                };
                (start, size, weight)
            });
            let single_line = text.family_override.is_some() || caption.is_some();
            let style = text.effective_style(&frame.fonts);
            let size = text.effective_size(&frame.fonts) * scale;
            let width = text.rect[2] * scale;
            let height = text.rect[3] * scale;
            let cached = self
                .buffers
                .entry(text.id.clone())
                .or_insert_with(|| CachedText {
                    buffer: Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.5)),
                    text: String::new(),
                    size: 0.,
                    width: 0.,
                    height: 0.,
                    tracking: 0.,
                    centered: false,
                    right_aligned: false,
                    weight: Weight::NORMAL,
                    family: String::new(),
                    resolved_weight: Weight::NORMAL,
                    italic: false,
                    single_line: false,
                    caption: None,
                });
            if cached.text != text.value
                || cached.size != size
                || cached.width != width
                || cached.height != height
                || cached.tracking != style.tracking
                || cached.centered != style.centered
                || cached.right_aligned != style.right_aligned
                || cached.italic != style.italic
                || cached.weight != style.weight
                || cached.family != family
                || cached.single_line != single_line
                || cached.caption != caption
            {
                cached.buffer.set_metrics_and_size(
                    Metrics::new(size, size * 1.5),
                    Some(width),
                    Some(height),
                );
                let resolved_weight =
                    self.family_weights
                        .resolve(&self.fonts, family, style.weight);
                let attrs = Attrs::new()
                    .family(Family::Name(family))
                    .style(if style.italic {
                        glyphon::cosmic_text::Style::Italic
                    } else {
                        glyphon::cosmic_text::Style::Normal
                    })
                    .weight(resolved_weight)
                    .letter_spacing(style.tracking);
                let alignment = if style.right_aligned {
                    Some(Align::Right)
                } else {
                    style.centered.then_some(Align::Center)
                };
                cached.buffer.set_wrap(if single_line {
                    Wrap::None
                } else {
                    Wrap::WordOrGlyph
                });
                if let Some((start, caption_size, caption_weight)) = caption {
                    let (label, span) = text.value.split_at(start);
                    let span_attrs = attrs
                        .clone()
                        .metrics(Metrics::new(
                            caption_size * size / text.size,
                            caption_size * size / text.size * 1.5,
                        ))
                        .weight(
                            self.family_weights
                                .resolve(&self.fonts, family, caption_weight),
                        );
                    cached.buffer.set_rich_text(
                        [(label, attrs.clone()), (span, span_attrs)],
                        &attrs,
                        Shaping::Advanced,
                        alignment,
                    );
                } else {
                    cached
                        .buffer
                        .set_text(&text.value, &attrs, Shaping::Advanced, alignment);
                }
                cached.buffer.shape_until_scroll(&mut self.fonts, false);
                cached.text = text.value.clone();
                cached.size = size;
                cached.width = width;
                cached.height = height;
                cached.tracking = style.tracking;
                cached.centered = style.centered;
                cached.right_aligned = style.right_aligned;
                cached.weight = style.weight;
                cached.italic = style.italic;
                cached.family = family.into();
                cached.resolved_weight = resolved_weight;
                cached.single_line = single_line;
                cached.caption = caption;
            }
        }
        self.viewport.update(
            &self.queue,
            Resolution {
                width: self.config.width,
                height: self.config.height,
            },
        );
        let (overlay_quad, overlay_text) = frame
            .overlay_start
            .unwrap_or((frame.quads.len(), frame.text.len()));
        let mut areas = Vec::with_capacity(frame.text.len());
        let mut area_offsets = Vec::with_capacity(frame.text.len() + 1);
        for (index, text) in frame.text.iter().enumerate() {
            let inset =
                frame.underlay_clip.is_some() && index >= scene_text && index < underlay_text;
            let transform = layout.transform(text.placement, inset);
            let (scale, [ox, oy]) = (transform.scale, transform.origin);
            let layer_clip = if inset { frame.underlay_clip } else { None };
            let [clip_x, clip_y, clip_w, clip_h] = layout.scissor(text.placement, layer_clip);
            area_offsets.push(areas.len());
            let cached = &self.buffers[&text.id];
            let style = text.effective_style(&frame.fonts);
            // Scale around the label's center without reshaping the font on every
            // hover frame. The same shaped buffer serves every outline sample.
            let text_scale = style.scale * text.presentation_scale;
            let x = ox
                + (text.rect[0]
                    + text.rect[2] * text.presentation_scale * (1. - style.scale) * 0.5)
                    * scale;
            let y = oy
                + (text.rect[1]
                    + text.rect[3] * text.presentation_scale * (1. - style.scale) * 0.5)
                    * scale;
            let decoration_scale = scale * text.presentation_scale;
            // A family with only a regular face still honors the player's bold switch.
            let extra_ink = if text.uses_bold(&frame.fonts) {
                let deficit = Weight::BOLD
                    .0
                    .saturating_sub(cached.resolved_weight.0)
                    .min(300);
                text.effective_size(&frame.fonts) * f32::from(deficit) / 9000. * scale * text_scale
            } else {
                0.
            };
            let padding = style
                .outline
                .map_or(0., |(_, radius)| radius * decoration_scale)
                .max(style.shadow.map_or(0., |(_, [dx, dy])| {
                    dx.abs().max(dy.abs()) * decoration_scale
                }))
                .max(extra_ink);
            let clip = text.clip.map(|[cx, cy, cw, ch]| {
                [
                    ox + cx * scale,
                    oy + cy * scale,
                    ox + (cx + cw) * scale,
                    oy + (cy + ch) * scale,
                ]
            });
            let area = |dx: f32, dy: f32, color: [u8; 4]| TextArea {
                buffer: &cached.buffer,
                left: x + dx,
                top: y + dy,
                scale: text_scale,
                bounds: TextBounds {
                    left: (x - padding)
                        .max(clip_x as f32)
                        .max(clip.map_or(f32::NEG_INFINITY, |c| c[0]))
                        .floor() as i32,
                    top: (y - padding)
                        .max(clip_y as f32)
                        .max(clip.map_or(f32::NEG_INFINITY, |c| c[1]))
                        .floor() as i32,
                    right: (x + text.rect[2] * scale * text_scale + padding)
                        .min((clip_x + clip_w) as f32)
                        .min(clip.map_or(f32::INFINITY, |c| c[2]))
                        .ceil() as i32,
                    bottom: (y + text.rect[3] * scale * text_scale + padding)
                        .min((clip_y + clip_h) as f32)
                        .min(clip.map_or(f32::INFINITY, |c| c[3]))
                        .ceil() as i32,
                },
                default_color: Color::rgba(color[0], color[1], color[2], color[3]),
                custom_glyphs: &[],
            };
            if let Some((color, [dx, dy])) = style.shadow {
                areas.push(area(dx * decoration_scale, dy * decoration_scale, color));
            }
            if let Some((color, radius)) = style.outline {
                for i in 0..12 {
                    let angle = std::f32::consts::TAU * i as f32 / 12.;
                    areas.push(area(
                        angle.cos() * radius * decoration_scale,
                        angle.sin() * radius * decoration_scale,
                        color,
                    ));
                }
            }
            let ink = text.effective_color(&frame.fonts);
            if extra_ink > 0. {
                areas.push(area(extra_ink, 0., ink));
            }
            areas.push(area(0., 0., ink));
        }
        area_offsets.push(areas.len());
        let underlay_area_count = area_offsets[underlay_text];
        let scene_area_count = area_offsets[scene_text];
        let main_area_count = area_offsets[overlay_text];
        self.text_renderer.prepare(
            &self.device,
            &self.queue,
            &mut self.fonts,
            &mut self.atlas,
            &self.viewport,
            areas[underlay_area_count..main_area_count].iter().cloned(),
            &mut self.swash,
        )?;
        if frame.menu_underlay_end.is_some() {
            self.menu_underlay_text_renderer.prepare(
                &self.device,
                &self.queue,
                &mut self.fonts,
                &mut self.atlas,
                &self.viewport,
                areas[scene_area_count..underlay_area_count].iter().cloned(),
                &mut self.swash,
            )?;
        }
        if frame.overlay_start.is_some() {
            self.overlay_text_renderer.prepare(
                &self.device,
                &self.queue,
                &mut self.fonts,
                &mut self.atlas,
                &self.viewport,
                areas[main_area_count..].iter().cloned(),
                &mut self.swash,
            )?;
        }
        if frame.frost.is_some() {
            self.scene_text_renderer.prepare(
                &self.device,
                &self.queue,
                &mut self.fonts,
                &mut self.atlas,
                &self.viewport,
                areas[..scene_area_count].iter().cloned(),
                &mut self.swash,
            )?;
        }
        let (output, reconfigure) = match target.is_none().then(|| self.surface.get_current_texture()) {
            None => (None, false),
            Some(wgpu::CurrentSurfaceTexture::Success(frame)) => (Some(frame), false),
            Some(wgpu::CurrentSurfaceTexture::Suboptimal(frame)) => (Some(frame), true),
            Some(wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded) => {
                return Ok(false);
            }
            Some(wgpu::CurrentSurfaceTexture::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(false);
            }
            Some(wgpu::CurrentSurfaceTexture::Lost) => {
                self.surface = self.instance.create_surface(self.window.clone())?;
                self.surface.configure(&self.device, &self.config);
                return Ok(false);
            }
            Some(wgpu::CurrentSurfaceTexture::Validation) => anyhow::bail!("图形表面校验失败"),
        };
        self.presented_artwork.clear();
        let surface_view = output.as_ref().map(|out| out.texture.create_view(&Default::default()));
        let view = target.or(surface_view.as_ref()).expect("frame render target");
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if frame.frost.is_some() {
            self.frost.prepare(
                &self.device,
                &self.queue,
                self.config.width,
                self.config.height,
                5. * scale * frost_amount,
                frost_amount,
            );
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("frozen game scene"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: self.frost.scene_view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                for (i, quad) in frame.quads[..scene_quad].iter().enumerate() {
                    let [x, y, w, h] = layout.scissor(quad.placement, None);
                    pass.set_scissor_rect(x, y, w, h);
                    pass.set_pipeline(if quad.additive {
                        &self.additive_pipeline
                    } else {
                        &self.pipeline
                    });
                    if !self.textures.dialog_ready(quad) {
                        continue;
                    }
                    pass.set_bind_group(
                        0,
                        self.textures.get(quad, &mut self.presented_artwork),
                        &[],
                    );
                    pass.set_bind_group(1, &self.tone_group, &[]);
                    pass.draw(i as u32 * 6..i as u32 * 6 + 6, 0..1);
                }
                // Each TextArea carries its own safe-area or full-screen bounds.
                let [x, y, w, h] = layout.scissor(Placement::Background, None);
                pass.set_scissor_rect(x, y, w, h);
                self.scene_text_renderer
                    .render(&self.atlas, &self.viewport, &mut pass)?;
            }
            self.frost.blur(&mut encoder);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.015,
                            g: 0.025,
                            b: 0.03,
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let [x, y, w, h] = layout.scissor(Placement::Background, None);
            pass.set_scissor_rect(x, y, w, h);
            if frame.frost.is_some() {
                self.frost.composite(&mut pass);
            }
            for (layer, (start, end, text)) in [
                (scene_quad, underlay_quad, &self.menu_underlay_text_renderer),
                (underlay_quad, overlay_quad, &self.text_renderer),
                (overlay_quad, frame.quads.len(), &self.overlay_text_renderer),
            ]
            .into_iter()
            .enumerate()
            {
                if layer == 0 && frame.menu_underlay_end.is_none() {
                    continue;
                }
                if layer == 2 && frame.overlay_start.is_none() {
                    break;
                }
                let clip = if layer == 0 {
                    frame.underlay_clip
                } else {
                    None
                };
                // Glyphon also binds vertex slot 0. Restore our compositor
                // vertices before drawing the quads of the next layer.
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                for i in start..end {
                    let quad = &frame.quads[i];
                    let [x, y, w, h] = layout.scissor(quad.placement, clip);
                    pass.set_scissor_rect(x, y, w, h);
                    pass.set_pipeline(if quad.additive {
                        &self.additive_pipeline
                    } else {
                        &self.pipeline
                    });
                    if !self.textures.dialog_ready(quad) {
                        continue;
                    }
                    pass.set_bind_group(
                        0,
                        self.textures.get(quad, &mut self.presented_artwork),
                        &[],
                    );
                    pass.set_bind_group(1, &self.tone_group, &[]);
                    pass.draw((i as u32 * 6)..(i as u32 * 6 + 6), 0..1);
                }
                let [x, y, w, h] = layout.scissor(Placement::Background, None);
                pass.set_scissor_rect(x, y, w, h);
                text.render(&self.atlas, &self.viewport, &mut pass)?;
            }
            if let Some(snapshot) = dissolve {
                // Blend the complete outgoing page above graphics, text and overlays.
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &snapshot.group, &[]);
                pass.set_bind_group(1, &self.tone_group, &[]);
                let end = vertices.len() as u32;
                pass.draw(end - 6..end, 0..1);
            }
        }
        self.queue.submit(Some(encoder.finish()));
        if let Some(output) = output {
            self.queue.present(output);
        }
        if reconfigure {
            // Present consumes the acquired frame before replacing its swapchain.
            self.surface.configure(&self.device, &self.config);
        }
        self.atlas.trim();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_colors_outlines_and_shadows_keep_their_own_values_and_opacity() {
        use crate::fonts::FontColor;
        let mut frame = Frame::default();
        frame.game_text("zh", "中文", [0., 0., 200., 50.], 27., [240, 240, 240, 128]);
        frame.game_text(
            "ja",
            "日本語",
            [0., 50., 200., 40.],
            18.,
            [240, 240, 240, 96],
        );
        frame.text[1].font = FontTarget::Japanese;
        frame
            .fonts
            .set_color(FontTarget::Game, FontColor::Text, [255, 230, 180]);
        frame
            .fonts
            .set_color(FontTarget::Japanese, FontColor::Text, [165, 215, 255]);
        frame
            .fonts
            .set_color(FontTarget::Japanese, FontColor::Outline, [12, 34, 56]);
        frame
            .fonts
            .set_color(FontTarget::Japanese, FontColor::Shadow, [34, 56, 78]);
        frame.fonts.toggle_style(FontTarget::Japanese, true);
        frame.fonts.toggle_shadow(FontTarget::Japanese);
        assert_eq!(
            frame.text[0].effective_color(&frame.fonts),
            [255, 230, 180, 128]
        );
        assert_eq!(
            frame.text[1].effective_color(&frame.fonts),
            [165, 215, 255, 96]
        );
        let style = frame.text[1].effective_style(&frame.fonts);
        assert_eq!(style.outline, Some(([12, 34, 56, 96], 0.7)));
        assert_eq!(style.shadow, Some(([34, 56, 78, 72], [2., 2.])));
        assert!(frame.text[0].effective_style(&frame.fonts).shadow.is_none());
    }

    #[test]
    fn user_weight_and_outline_follow_font_roles_and_keep_text_opacity() {
        let mut frame = Frame::default();
        frame.game_text(
            "dialogue",
            "故事",
            [0., 0., 100., 40.],
            24.,
            [20, 30, 40, 128],
        );
        frame.text("ui", "设置", [0., 0., 100., 40.], 24., [245, 245, 245, 96]);
        frame.fonts.toggle_style(FontTarget::Game, false);
        frame.fonts.toggle_style(FontTarget::Ui, true);
        let game = frame.text[0].effective_style(&frame.fonts);
        let ui = frame.text[1].effective_style(&frame.fonts);
        assert_eq!(game.weight, Weight::BOLD);
        assert!(game.outline.is_none());
        assert_eq!(ui.weight, Weight::NORMAL);
        assert_eq!(ui.outline, Some(([0, 0, 0, 96], 0.7)));
        frame.fonts.toggle_style(FontTarget::Game, true);
        assert_eq!(
            frame.text[0].effective_style(&frame.fonts).outline,
            Some(([255, 255, 255, 128], 0.7))
        );
    }

    #[test]
    fn fixed_title_text_keeps_its_family_ink_and_effects_with_custom_ui_settings() {
        let style = TextStyle {
            italic: false,
            weight: Weight::SEMIBOLD,
            centered: true,
            right_aligned: false,
            tracking: 0.1,
            scale: 1.05,
            outline: Some(([255, 255, 248, 190], 1.2)),
            shadow: None,
        };
        let mut frame = Frame::default();
        frame.styled_text(
            "title",
            "NEW GAME",
            [0., 0., 300., 40.],
            28.,
            [30, 40, 50, 190],
            style,
        );
        let title = &mut frame.text[0];
        title.set_fixed_font("EB Garamond SC");
        frame.fonts.ui = "Example UI".into();
        frame.fonts.ui_color = Some([255, 0, 0]);
        frame.fonts.ui_outline_color = Some([0, 255, 0]);
        frame.fonts.ui_bold = true;
        frame.fonts.ui_outline = true;
        frame.fonts.ui_shadow = true;
        assert_eq!(title.effective_family(&frame.fonts), "EB Garamond SC");
        assert_eq!(title.effective_color(&frame.fonts), [30, 40, 50, 190]);
        assert!(!title.uses_bold(&frame.fonts));
        let effective = title.effective_style(&frame.fonts);
        assert_eq!(effective.shadow, style.shadow);
        assert_eq!(effective.outline, style.outline);
        assert_eq!(effective.weight, style.weight);
        assert_eq!(effective.centered, style.centered);
        assert_eq!(effective.tracking, style.tracking);
        assert_eq!(effective.scale, style.scale);
    }
}

fn base_textures() -> [(Option<&'static [u8]>, Option<&'static str>); 17] {
    macro_rules! artwork {
        ($path:literal) => {
            (Some(include!(concat!(env!("OUT_DIR"), "/", $path, ".rs"))), Some($path))
        };
    }
    [
        (None, None),
        artwork!("assets/art/hill.png"),
        artwork!("assets/art/opening-v3/snow.png"),
        artwork!("assets/art/opening-v3/road.png"),
        artwork!("assets/art/opening-v3/gate.png"),
        artwork!("assets/art/opening-v3/sky.png"),
        artwork!("assets/art/opening-v3/nagisa-a.png"),
        artwork!("assets/art/opening-v3/nagisa-b.png"),
        artwork!("assets/art/opening-v3/nagisa-c.png"),
        artwork!("assets/art/opening-v3/nagisa-d.png"),
        (None, None),
        artwork!("assets/art/title-v1/grove.png"),
        (None, None),
        (None, None),
        (None, None),
        artwork!("assets/art/opening-v4/nagisa-e.png"),
        artwork!("assets/art/opening-v4/uphill.png"),
    ]
}
