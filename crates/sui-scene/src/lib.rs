#![forbid(unsafe_code)]

mod shader;
pub use shader::{Shader, ShaderUniform};

use std::{collections::HashMap, sync::Arc};

use sui_core::{
    Color, ColorSpace, DirtyRegion, Error, ImageHandle, Path, PathBuilder, PathElement, Point,
    Rect, Result, Size, Transform, Vector, WidgetId, WindowId,
};
use sui_text::{FontRegistry, ShapedText, ShapedTextWindow, TextLayoutRegistry, TextRun};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: Color,
}

/// Where a shadow falls relative to the rounded box that casts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShadowPlacement {
    /// Around the box and beneath it, as CSS `box-shadow`. A fill drawn over
    /// the box hides the part beneath it.
    #[default]
    Behind,
    /// Around the box only, leaving the box clear. The shadow looks the same
    /// under a translucent fill, and it can be drawn over the box: a glow.
    Outside,
    /// Inside the box, along its edges, as CSS `box-shadow: inset`.
    Inside,
}

/// A soft shadow of a rounded box, as CSS `box-shadow` describes one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowParams {
    pub offset_x: f32,
    pub offset_y: f32,
    /// The blur radius, as in CSS: the shadow's edge is blurred by a Gaussian
    /// whose standard deviation is half of it.
    pub blur: f32,
    /// How far the shadow's box grows past the casting box before it is
    /// blurred; an inside shadow's box shrinks by it instead.
    pub spread: f32,
    pub color: Color,
    pub placement: ShadowPlacement,
}

impl ShadowParams {
    /// A shadow drawn behind its box.
    pub const fn new(offset_x: f32, offset_y: f32, blur: f32, spread: f32, color: Color) -> Self {
        Self {
            offset_x,
            offset_y,
            blur,
            spread,
            color,
            placement: ShadowPlacement::Behind,
        }
    }

    /// A glow: a halo with no offset, drawn outside its box only.
    pub const fn glow(blur: f32, spread: f32, color: Color) -> Self {
        Self::new(0.0, 0.0, blur, spread, color).with_placement(ShadowPlacement::Outside)
    }

    /// An inner shadow, as CSS `box-shadow: inset`.
    pub const fn inset(offset_x: f32, offset_y: f32, blur: f32, spread: f32, color: Color) -> Self {
        Self::new(offset_x, offset_y, blur, spread, color).with_placement(ShadowPlacement::Inside)
    }

    pub const fn with_placement(mut self, placement: ShadowPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// The Gaussian's standard deviation.
    pub fn sigma(&self) -> f32 {
        self.blur.max(0.0) * 0.5
    }

    /// Logical-pixel reach beyond the box's edge, where the Gaussian has all
    /// but faded out; used to size the shadow's quad and bounds. An inside
    /// shadow stays within its box.
    pub fn extent(&self) -> f32 {
        match self.placement {
            ShadowPlacement::Inside => 0.0,
            ShadowPlacement::Behind | ShadowPlacement::Outside => {
                3.0 * self.sigma()
                    + self.spread.max(0.0)
                    + self.offset_x.abs().max(self.offset_y.abs())
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

pub const MAX_GRADIENT_STOPS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum Brush {
    Solid(Color),
    LinearGradient {
        start: Point,
        end: Point,
        stops: Vec<GradientStop>,
    },
}

impl From<Color> for Brush {
    fn from(value: Color) -> Self {
        Self::Solid(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StrokeCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StrokeJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle {
    pub width: f32,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
}

impl StrokeStyle {
    pub const fn new(width: f32) -> Self {
        Self {
            width,
            cap: StrokeCap::Butt,
            join: StrokeJoin::Miter,
        }
    }

    pub const fn with_cap(mut self, cap: StrokeCap) -> Self {
        self.cap = cap;
        self
    }

    pub const fn with_join(mut self, join: StrokeJoin) -> Self {
        self.join = join;
        self
    }
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self::new(1.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageSource {
    pub image: ImageHandle,
    pub source_rect: Option<Rect>,
    pub tint: Option<Color>,
    pub sampling: ImageSampling,
    pub pixel_snap: ImagePixelSnap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImageSampling {
    Nearest,
    #[default]
    Linear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImagePixelSnap {
    None,
    #[default]
    Physical,
}

impl ImageSource {
    pub const fn new(image: ImageHandle) -> Self {
        Self {
            image,
            source_rect: None,
            tint: None,
            sampling: ImageSampling::Linear,
            pixel_snap: ImagePixelSnap::Physical,
        }
    }

    pub const fn with_source_rect(mut self, source_rect: Rect) -> Self {
        self.source_rect = Some(source_rect);
        self
    }

    pub const fn with_tint(mut self, tint: Color) -> Self {
        self.tint = Some(tint);
        self
    }

    pub const fn with_sampling(mut self, sampling: ImageSampling) -> Self {
        self.sampling = sampling;
        self
    }

    pub const fn with_pixel_snap(mut self, pixel_snap: ImagePixelSnap) -> Self {
        self.pixel_snap = pixel_snap;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WidgetShader {
    /// A repeating square lattice. Both the origin and the step to the next
    /// column are relative to the drawing rectangle, in logical pixels.
    DotGrid {
        origin: Vector,
        axis: Vector,
        radius: f32,
        color: Color,
    },
    ColorWheel,
    ColorPickerHueBar,
    ColorPickerSaturationValuePlane {
        color_space: ColorSpace,
        hue: f32,
        max_value: f32,
    },
    ColorPickerSaturationBar {
        color_space: ColorSpace,
        hue: f32,
        value: f32,
    },
    ColorPickerValueBar {
        color_space: ColorSpace,
        hue: f32,
        saturation: f32,
        max_value: f32,
    },
    ColorPickerAlphaBar {
        color: Color,
    },
    ColorPickerRgbChannelBar {
        color: Color,
        channel: u32,
        max_value: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextRenderMode {
    #[default]
    Grayscale,
    LcdSubpixel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSubpixelOrder {
    #[default]
    None,
    Rgb,
    Bgr,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextRenderHinting {
    None,
    Slight { max_ppem: f32 },
}

/// The largest size, in pixels per em, that the default hinting hints.
pub const DEFAULT_TEXT_HINTING_MAX_PPEM: f32 = 96.0;

impl Default for TextRenderHinting {
    fn default() -> Self {
        Self::Slight {
            max_ppem: DEFAULT_TEXT_HINTING_MAX_PPEM,
        }
    }
}

impl TextRenderHinting {
    pub fn normalized(self) -> Self {
        match self {
            Self::None => Self::None,
            Self::Slight { max_ppem } if max_ppem.is_finite() && max_ppem > 0.0 => {
                Self::Slight { max_ppem }
            }
            Self::Slight { .. } => Self::None,
        }
    }

    /// Whether text `ppem` pixels per em is hinted.
    pub fn should_hint(self, ppem: f32) -> bool {
        match self.normalized() {
            Self::None => false,
            Self::Slight { max_ppem } => ppem.is_finite() && ppem <= max_ppem,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TextRenderStemDarkening {
    #[default]
    None,
    Enabled {
        max_ppem: f32,
        amount: f32,
    },
}

impl TextRenderStemDarkening {
    pub fn normalized(self) -> Self {
        match self {
            Self::None => Self::None,
            Self::Enabled { max_ppem, amount }
                if max_ppem.is_finite() && max_ppem > 0.0 && amount.is_finite() && amount > 0.0 =>
            {
                Self::Enabled {
                    max_ppem,
                    amount: amount.clamp(0.0, 1.0),
                }
            }
            Self::Enabled { .. } => Self::None,
        }
    }

    /// How much stems of text `ppem` pixels per em are darkened.
    pub fn effective_amount(self, ppem: f32) -> f32 {
        match self.normalized() {
            Self::None => 0.0,
            Self::Enabled { max_ppem, amount } if ppem.is_finite() && ppem <= max_ppem => amount,
            Self::Enabled { .. } => 0.0,
        }
    }
}

/// Color space in which text is composited after computing glyph coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextCompositing {
    /// Premultiplied source-over in the scene's linear working space.
    #[default]
    Linear,
    /// Match encoded sRGB text blending on opaque SDR backgrounds.
    /// Transparent or extended-range colors keep linear source-over.
    Srgb,
}

/// Remap the glyph mask before applying text opacity. This choice is
/// independent of [`TextCompositing`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TextRenderCoveragePolicy {
    /// Apply the foreground-dependent browser mask correction.
    Perceptual,
    /// Use the rasterizer's coverage directly.
    #[default]
    Linear,
    Gamma(f32),
    CoverageBoost(f32),
    TwoCoverageMinusCoverageSq,
}

impl TextRenderCoveragePolicy {
    pub fn normalized(self) -> Self {
        match self {
            Self::Perceptual => Self::Perceptual,
            Self::Linear => Self::Linear,
            Self::Gamma(gamma) if gamma.is_finite() && gamma > 0.0 => Self::Gamma(gamma),
            Self::Gamma(_) => Self::Linear,
            Self::CoverageBoost(amount) if amount.is_finite() && amount > 0.0 => {
                Self::CoverageBoost(amount.clamp(0.0, 1.0))
            }
            Self::CoverageBoost(_) => Self::Linear,
            Self::TwoCoverageMinusCoverageSq => Self::TwoCoverageMinusCoverageSq,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextRenderPolicy {
    pub render_mode: Option<TextRenderMode>,
    pub subpixel_order: Option<TextSubpixelOrder>,
    pub hinting: Option<TextRenderHinting>,
    pub stem_darkening: Option<TextRenderStemDarkening>,
    pub coverage_policy: Option<TextRenderCoveragePolicy>,
}

impl TextRenderPolicy {
    pub const fn new() -> Self {
        Self {
            render_mode: None,
            subpixel_order: None,
            hinting: None,
            stem_darkening: None,
            coverage_policy: None,
        }
    }

    /// Grayscale browser text for an SDR surface. Push the result with
    /// [`Scene::push_text_render_settings`].
    pub const fn browser() -> TextRenderSettings {
        Self::new()
            .with_render_mode(TextRenderMode::Grayscale)
            .with_coverage_policy(TextRenderCoveragePolicy::Perceptual)
            .with_compositing(TextCompositing::Srgb)
    }

    /// Choose how the text blends independently of the glyph mask.
    pub const fn with_compositing(self, compositing: TextCompositing) -> TextRenderSettings {
        TextRenderSettings::new(self).with_compositing(compositing)
    }

    pub const fn with_render_mode(mut self, mode: TextRenderMode) -> Self {
        self.render_mode = Some(mode);
        self
    }

    pub const fn with_subpixel_order(mut self, order: TextSubpixelOrder) -> Self {
        self.subpixel_order = Some(order);
        self
    }

    pub const fn with_hinting(mut self, hinting: TextRenderHinting) -> Self {
        self.hinting = Some(hinting);
        self
    }

    pub const fn with_stem_darkening(mut self, darkening: TextRenderStemDarkening) -> Self {
        self.stem_darkening = Some(darkening);
        self
    }

    pub const fn with_coverage_policy(mut self, policy: TextRenderCoveragePolicy) -> Self {
        self.coverage_policy = Some(policy);
        self
    }

    pub fn normalized(self) -> Self {
        Self {
            render_mode: self.render_mode,
            subpixel_order: self.subpixel_order,
            hinting: self.hinting.map(TextRenderHinting::normalized),
            stem_darkening: self.stem_darkening.map(TextRenderStemDarkening::normalized),
            coverage_policy: self
                .coverage_policy
                .map(TextRenderCoveragePolicy::normalized),
        }
    }
}

/// A text rendering scope. Unspecified settings inherit from the enclosing
/// scope, then the window. A plain [`TextRenderPolicy`] inherits compositing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct TextRenderSettings {
    pub policy: TextRenderPolicy,
    pub compositing: Option<TextCompositing>,
}

impl TextRenderSettings {
    pub const fn new(policy: TextRenderPolicy) -> Self {
        Self {
            policy,
            compositing: None,
        }
    }

    pub const fn with_compositing(mut self, compositing: TextCompositing) -> Self {
        self.compositing = Some(compositing);
        self
    }

    pub const fn with_coverage_policy(mut self, policy: TextRenderCoveragePolicy) -> Self {
        self.policy = self.policy.with_coverage_policy(policy);
        self
    }

    pub fn normalized(mut self) -> Self {
        self.policy = self.policy.normalized();
        self
    }
}

/// How a retained layer is presented without repainting it: faded, moved,
/// and scaled. Changing these updates the composited layer only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerProperties {
    pub opacity: f32,
    pub translation: Vector,
    /// Scale factors along x and y, applied around `scale_anchor` before
    /// `translation`. `(1, 1)` presents the layer as painted.
    pub scale: Vector,
    /// The point scaling keeps fixed, as a fraction of the layer's bounds:
    /// `(0.5, 0.5)` is the center, `(0.5, 0.0)` the middle of the top edge.
    pub scale_anchor: Vector,
}

impl LayerProperties {
    pub const IDENTITY_SCALE: Vector = Vector::new(1.0, 1.0);
    pub const CENTER: Vector = Vector::new(0.5, 0.5);

    pub const fn new(opacity: f32, translation: Vector) -> Self {
        Self {
            opacity,
            translation,
            scale: Self::IDENTITY_SCALE,
            scale_anchor: Self::CENTER,
        }
    }

    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    pub const fn with_translation(mut self, translation: Vector) -> Self {
        self.translation = translation;
        self
    }

    /// Scale uniformly by `scale` around the scale anchor.
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = Vector::new(scale, scale);
        self
    }

    /// Scale by `scale.x` horizontally and `scale.y` vertically.
    pub const fn with_scale_xy(mut self, scale: Vector) -> Self {
        self.scale = scale;
        self
    }

    /// Scale around this point, as a fraction of the layer's bounds.
    pub const fn with_scale_anchor(mut self, anchor: Vector) -> Self {
        self.scale_anchor = anchor;
        self
    }

    pub fn is_scaled(&self) -> bool {
        self.scale != Self::IDENTITY_SCALE
    }

    /// The point in window coordinates that scaling keeps fixed for a layer
    /// laid out at `bounds`.
    pub fn anchor_point(&self, bounds: Rect) -> Point {
        Point::new(
            bounds.x() + bounds.width() * self.scale_anchor.x,
            bounds.y() + bounds.height() * self.scale_anchor.y,
        )
    }

    /// Where `point` is presented for a layer laid out at `bounds`.
    pub fn map_point(&self, bounds: Rect, point: Point) -> Point {
        let anchor = self.anchor_point(bounds);
        Point::new(
            anchor.x + (point.x - anchor.x) * self.scale.x + self.translation.x,
            anchor.y + (point.y - anchor.y) * self.scale.y + self.translation.y,
        )
    }

    /// Where `rect` is presented for a layer laid out at `bounds`.
    pub fn map_rect(&self, bounds: Rect, rect: Rect) -> Rect {
        if !self.is_scaled() {
            return rect.translate(self.translation);
        }
        let first = self.map_point(bounds, rect.origin);
        let second = self.map_point(bounds, Point::new(rect.max_x(), rect.max_y()));
        Rect::new(
            first.x.min(second.x),
            first.y.min(second.y),
            (second.x - first.x).abs(),
            (second.y - first.y).abs(),
        )
    }

    /// The presentation as a transform of window coordinates, for a layer
    /// laid out at `bounds`.
    pub fn transform(&self, bounds: Rect) -> Transform {
        let presented = self.map_point(bounds, Point::ZERO);
        Transform::new(
            self.scale.x,
            0.0,
            0.0,
            self.scale.y,
            presented.x,
            presented.y,
        )
    }
}

impl Default for LayerProperties {
    fn default() -> Self {
        Self::new(1.0, Vector::ZERO)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneLayerDescriptor {
    pub id: SceneLayerId,
    pub owner: WidgetId,
    pub bounds: Rect,
    pub content_bounds: Rect,
    pub paint_bounds: Rect,
    pub hit_test: bool,
    pub clip_to_ancestors: bool,
    pub properties: LayerProperties,
    pub stack_host: WidgetId,
    pub stack_order: usize,
    pub transient_owner_surface: Option<WidgetId>,
    pub is_stack_surface: bool,
    pub composition_mode: LayerCompositionMode,
}

impl SceneLayerDescriptor {
    pub fn new(id: SceneLayerId, owner: WidgetId, bounds: Rect) -> Self {
        Self {
            id,
            owner,
            bounds,
            content_bounds: bounds,
            paint_bounds: bounds,
            hit_test: true,
            clip_to_ancestors: true,
            properties: LayerProperties::default(),
            stack_host: owner,
            stack_order: 0,
            transient_owner_surface: None,
            is_stack_surface: false,
            composition_mode: LayerCompositionMode::Normal,
        }
    }

    pub const fn with_content_bounds(mut self, content_bounds: Rect) -> Self {
        self.content_bounds = content_bounds;
        self
    }

    pub const fn with_paint_bounds(mut self, paint_bounds: Rect) -> Self {
        self.paint_bounds = paint_bounds;
        self
    }

    pub const fn with_hit_test(mut self, hit_test: bool) -> Self {
        self.hit_test = hit_test;
        self
    }

    pub const fn with_clip_to_ancestors(mut self, clip: bool) -> Self {
        self.clip_to_ancestors = clip;
        self
    }

    pub const fn with_properties(mut self, properties: LayerProperties) -> Self {
        self.properties = properties;
        self
    }

    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.properties.opacity = opacity;
        self
    }

    pub const fn with_translation(mut self, translation: Vector) -> Self {
        self.properties.translation = translation;
        self
    }

    pub const fn with_stack_host(mut self, stack_host: WidgetId) -> Self {
        self.stack_host = stack_host;
        self
    }

    pub const fn with_stack_order(mut self, stack_order: usize) -> Self {
        self.stack_order = stack_order;
        self
    }

    pub const fn with_transient_owner_surface(
        mut self,
        transient_owner_surface: Option<WidgetId>,
    ) -> Self {
        self.transient_owner_surface = transient_owner_surface;
        self
    }

    pub const fn with_is_stack_surface(mut self, is_stack_surface: bool) -> Self {
        self.is_stack_surface = is_stack_surface;
        self
    }

    pub const fn with_composition_mode(mut self, composition_mode: LayerCompositionMode) -> Self {
        self.composition_mode = composition_mode;
        self
    }

    pub fn translate(mut self, delta: Vector) -> Self {
        self.bounds = self.bounds.translate(delta);
        self.content_bounds = self.content_bounds.translate(delta);
        self.paint_bounds = self.paint_bounds.translate(delta);
        self
    }

    pub fn presented_bounds(&self) -> Rect {
        self.properties.map_rect(self.bounds, self.bounds)
    }

    pub fn presented_content_bounds(&self) -> Rect {
        self.properties.map_rect(self.bounds, self.content_bounds)
    }

    pub fn presented_paint_bounds(&self) -> Rect {
        self.properties.map_rect(self.bounds, self.paint_bounds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SceneLayerId(u64);

impl SceneLayerId {
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    pub const fn from_widget(widget_id: WidgetId) -> Self {
        Self(widget_id.get())
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<WidgetId> for SceneLayerId {
    fn from(value: WidgetId) -> Self {
        Self::from_widget(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerCompositionMode {
    Normal,
    Scroll,
    Overlay,
    Effect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneLayer {
    pub descriptor: SceneLayerDescriptor,
    pub scene: Arc<Scene>,
}

impl SceneLayer {
    pub fn new(widget_id: WidgetId, bounds: Rect, scene: Scene) -> Self {
        let content_bounds = scene.content_bounds().unwrap_or(bounds);
        let paint_bounds = scene.paint_bounds().unwrap_or(bounds);
        Self {
            descriptor: SceneLayerDescriptor::new(
                SceneLayerId::from_widget(widget_id),
                widget_id,
                bounds,
            )
            .with_content_bounds(content_bounds)
            .with_paint_bounds(paint_bounds),
            scene: Arc::new(scene),
        }
    }

    pub fn from_descriptor(descriptor: SceneLayerDescriptor, scene: Scene) -> Self {
        Self {
            descriptor,
            scene: Arc::new(scene),
        }
    }

    pub fn from_shared_descriptor(descriptor: SceneLayerDescriptor, scene: Arc<Scene>) -> Self {
        Self { descriptor, scene }
    }

    pub const fn layer_id(&self) -> SceneLayerId {
        self.descriptor.id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.descriptor.owner
    }

    pub const fn bounds(&self) -> Rect {
        self.descriptor.bounds
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneLayerUpdateKind {
    Ordering,
    Content,
    Transform,
    Clip,
    Effect,
    Visibility,
    Resources,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneLayerUpdate {
    pub layer_id: SceneLayerId,
    pub owner: WidgetId,
    pub kind: SceneLayerUpdateKind,
    pub bounds: Rect,
    pub content_bounds: Rect,
    pub paint_bounds: Rect,
    pub properties: LayerProperties,
    pub stack_host: WidgetId,
    pub stack_order: usize,
    pub transient_owner_surface: Option<WidgetId>,
    pub is_stack_surface: bool,
    pub damage: Option<Rect>,
}

impl SceneLayerUpdate {
    pub fn from_descriptor(kind: SceneLayerUpdateKind, descriptor: SceneLayerDescriptor) -> Self {
        Self {
            layer_id: descriptor.id,
            owner: descriptor.owner,
            kind,
            bounds: descriptor.bounds,
            content_bounds: descriptor.content_bounds,
            paint_bounds: descriptor.paint_bounds,
            properties: descriptor.properties,
            stack_host: descriptor.stack_host,
            stack_order: descriptor.stack_order,
            transient_owner_surface: descriptor.transient_owner_surface,
            is_stack_surface: descriptor.is_stack_surface,
            damage: None,
        }
    }

    pub const fn with_damage(mut self, damage: Rect) -> Self {
        self.damage = Some(damage);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SceneCommand {
    Clear(Color),
    FillRect {
        rect: Rect,
        brush: Brush,
    },
    StrokeRect {
        rect: Rect,
        brush: Brush,
        stroke: StrokeStyle,
    },
    FillPath {
        path: Path,
        brush: Brush,
    },
    StrokePath {
        path: Path,
        brush: Brush,
        stroke: StrokeStyle,
    },
    DrawText(TextRun),
    DrawShapedText(ShapedText),
    DrawShapedTextWindow(ShapedTextWindow),
    DrawImage {
        rect: Rect,
        source: ImageSource,
    },
    DrawImageQuad {
        points: [Point; 4],
        source: ImageSource,
    },
    DrawShaderRect {
        rect: Rect,
        shader: WidgetShader,
    },
    /// A fragment program covering `rect`. An input is an isolated scene in
    /// the same logical coordinates, including any retained child layers.
    DrawCustomShader {
        rect: Rect,
        shader: Shader,
        input: Option<Arc<Scene>>,
    },
    PushClip {
        rect: Rect,
    },
    PushClipPath {
        path: Path,
    },
    PopClip,
    PushTransform {
        transform: Transform,
    },
    PopTransform,
    PushTextRenderPolicy {
        policy: TextRenderPolicy,
    },
    PopTextRenderPolicy,
    Layer(SceneLayer),
    FillRoundedRect {
        rect: Rect,
        radii: [f32; 4],
        brush: Brush,
        border: Option<Border>,
        shadow: Option<ShadowParams>,
    },
    Label {
        rect: Rect,
        text: String,
        color: Color,
    },
}

impl SceneCommand {
    fn nested_scene(&self) -> Option<&Scene> {
        match self {
            Self::Layer(layer) => Some(&layer.scene),
            Self::DrawCustomShader { input, .. } => input.as_deref(),
            _ => None,
        }
    }

    fn nested_layers_mut(&mut self) -> Option<&mut Scene> {
        let scene = match self {
            Self::Layer(layer) => &mut layer.scene,
            Self::DrawCustomShader {
                input: Some(input), ..
            } => input,
            _ => return None,
        };
        scene.has_layers().then(|| Arc::make_mut(scene))
    }

    // Derived enclosing rectangles follow a moving descendant. Preserve
    // bounds that a custom scene producer set independently of its content.
    fn refresh_layer_bounds(&mut self, previous: (Option<Rect>, Option<Rect>)) {
        if let Self::Layer(layer) = self {
            let desc = &mut layer.descriptor;
            if desc.content_bounds == previous.0.unwrap_or(desc.bounds) {
                desc.content_bounds = layer.scene.content_bounds().unwrap_or(desc.bounds);
            }
            if desc.paint_bounds == previous.1.unwrap_or(desc.bounds) {
                desc.paint_bounds = layer.scene.paint_bounds().unwrap_or(desc.bounds);
            }
        }
    }

    /// Returns the command category used in diagnostic breakdowns and snapshots.
    ///
    /// Both image rectangles and image quads are grouped under `DrawImage`.
    pub const fn diagnostic_name(&self) -> &'static str {
        match self {
            Self::Clear(_) => "Clear",
            Self::FillRect { .. } => "FillRect",
            Self::StrokeRect { .. } => "StrokeRect",
            Self::FillPath { .. } => "FillPath",
            Self::StrokePath { .. } => "StrokePath",
            Self::DrawText(_) => "DrawText",
            Self::DrawShapedText(_) => "DrawShapedText",
            Self::DrawShapedTextWindow(_) => "DrawShapedTextWindow",
            Self::DrawImage { .. } | Self::DrawImageQuad { .. } => "DrawImage",
            Self::DrawShaderRect { .. } => "DrawShaderRect",
            Self::DrawCustomShader { .. } => "DrawCustomShader",
            Self::PushClip { .. } => "PushClip",
            Self::PushClipPath { .. } => "PushClipPath",
            Self::PopClip => "PopClip",
            Self::PushTransform { .. } => "PushTransform",
            Self::PopTransform => "PopTransform",
            Self::PushTextRenderPolicy { .. } => "PushTextRenderPolicy",
            Self::PopTextRenderPolicy => "PopTextRenderPolicy",
            Self::Layer(_) => "Layer",
            Self::FillRoundedRect { .. } => "FillRoundedRect",
            Self::Label { .. } => "Label",
        }
    }
}

#[derive(Clone, Default)]
pub struct Scene {
    commands: Arc<Vec<SceneCommand>>,
    // Preserve the public command and policy formats. Only scopes with an
    // explicit blending space need an entry, at the index of their push.
    text_compositing: Option<Arc<Vec<(usize, TextCompositing)>>>,
    bounds: SceneBoundsSummary,
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Scene")
            .field("commands", &self.commands)
            .field("text_compositing", &self.text_compositing_overrides())
            .finish()
    }
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        self.commands == other.commands
            && self.text_compositing_overrides() == other.text_compositing_overrides()
    }
}

impl Extend<SceneCommand> for Scene {
    fn extend<I: IntoIterator<Item = SceneCommand>>(&mut self, commands: I) {
        let commands = commands
            .into_iter()
            .inspect(|command| self.bounds.push(command));
        Arc::make_mut(&mut self.commands).extend(commands);
    }
}

impl FromIterator<SceneCommand> for Scene {
    fn from_iter<I: IntoIterator<Item = SceneCommand>>(iter: I) -> Self {
        let commands = Vec::from_iter(iter);
        Self {
            bounds: SceneBoundsSummary::from_commands(&commands),
            commands: Arc::new(commands),
            text_compositing: None,
        }
    }
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, command: SceneCommand) {
        self.bounds.push(&command);
        Arc::make_mut(&mut self.commands).push(command);
    }

    /// Begin a text scope, including its optional blending space. End it
    /// with [`SceneCommand::PopTextRenderPolicy`].
    pub fn push_text_render_settings(&mut self, settings: TextRenderSettings) {
        if let Some(space) = settings.compositing {
            Arc::make_mut(self.text_compositing.get_or_insert_with(Default::default))
                .push((self.commands.len(), space));
        }
        self.push(SceneCommand::PushTextRenderPolicy {
            policy: settings.policy,
        });
    }

    /// Explicit blending spaces in command order, indexed by the position
    /// of the corresponding [`SceneCommand::PushTextRenderPolicy`] in this scene.
    pub fn text_compositing_overrides(&self) -> &[(usize, TextCompositing)] {
        self.text_compositing.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Read a text scope at a command index, including its compositing
    /// override. Other commands and out-of-range indices return `None`.
    pub fn text_render_settings(&self, index: usize) -> Option<TextRenderSettings> {
        let SceneCommand::PushTextRenderPolicy { policy } = self.commands.get(index)? else {
            return None;
        };
        let overrides = self.text_compositing_overrides();
        let compositing = overrides
            .binary_search_by_key(&index, |&(i, _)| i)
            .ok()
            .map(|i| overrides[i].1);
        Some(TextRenderSettings {
            policy: *policy,
            compositing,
        })
    }

    fn append_text_compositing(&mut self, scene: &Scene) {
        if let Some(overrides) = &scene.text_compositing {
            let offset = self.commands.len();
            Arc::make_mut(self.text_compositing.get_or_insert_with(Default::default)).extend(
                overrides
                    .iter()
                    .map(|&(index, space)| (offset + index, space)),
            );
        }
    }

    pub fn append(&mut self, scene: Scene) {
        self.append_recycling(scene);
    }

    /// Append a scene and return any empty command buffer left over for
    /// the next subtree. A shared source keeps its commands and bounds.
    pub fn append_recycling(&mut self, mut scene: Scene) -> Option<Scene> {
        // Appending to an empty scene shares the command list instead of
        // copying it, which keeps single-child wrappers from duplicating
        // their subtree's commands.
        if self.commands.is_empty() {
            return Some(std::mem::replace(self, scene));
        }
        self.append_text_compositing(&scene);
        if self.bounds.state.is_balanced() && scene.bounds.state.is_balanced() {
            self.bounds.extend(&scene.bounds);
        } else {
            for command in scene.commands.iter() {
                self.bounds.push(command);
            }
        }
        let destination = Arc::make_mut(&mut self.commands);
        if let Some(owned) = Arc::get_mut(&mut scene.commands) {
            destination.append(owned);
            scene.text_compositing = None;
            scene.bounds.reset();
            Some(scene)
        } else {
            destination.extend(scene.commands.iter().cloned());
            None
        }
    }

    /// Append a retained scene without allocating an intermediate command vector.
    pub fn append_ref(&mut self, scene: &Scene) {
        if self.commands.is_empty() {
            self.clone_from(scene);
            return;
        }
        self.append_text_compositing(scene);
        if self.bounds.state.is_balanced() && scene.bounds.state.is_balanced() {
            self.bounds.extend(&scene.bounds);
        } else {
            for command in scene.commands.iter() {
                self.bounds.push(command);
            }
        }
        Arc::make_mut(&mut self.commands).extend(scene.commands.iter().cloned());
    }

    /// Append a translated clone without materializing an intermediate scene.
    /// The cached commands stay at their original origin.
    pub fn append_translated(&mut self, scene: &Scene, delta: Vector) {
        if delta == Vector::ZERO {
            self.append_ref(scene);
            return;
        }
        self.append_text_compositing(scene);
        let merge_bounds = self.bounds.state.is_balanced()
            && scene.bounds.state.is_balanced()
            && !scene.bounds.transformed;
        if merge_bounds {
            let mut bounds = scene.bounds.clone();
            bounds.translate(delta);
            self.bounds.extend(&bounds);
        }
        let commands = Arc::make_mut(&mut self.commands);
        commands.reserve(scene.commands.len());
        for mut command in scene.commands.iter().cloned() {
            translate_command(&mut command, delta);
            if !merge_bounds {
                self.bounds.push(&command);
            }
            commands.push(command);
        }
    }

    pub fn clear(&mut self) {
        self.text_compositing = None;
        if let Some(commands) = Arc::get_mut(&mut self.commands) {
            commands.clear();
        } else {
            self.commands = Arc::default();
        }
        self.bounds.reset();
    }

    /// The base commands. Use [`Self::text_render_settings`] when interpreting
    /// text scopes. To copy a scene with its overrides, use [`Self::append_ref`].
    pub fn commands(&self) -> &[SceneCommand] {
        &self.commands
    }

    /// Bytes reserved for commands and text overrides, excluding heap data
    /// owned by individual commands. Recycled scenes can have spare capacity.
    pub fn command_storage_bytes(&self) -> usize {
        self.commands.capacity() * size_of::<SceneCommand>()
            + self.text_compositing.as_ref().map_or(0, |overrides| {
                overrides.capacity() * size_of::<(usize, TextCompositing)>()
            })
    }

    /// Whether two immutable snapshots share the same command storage.
    /// Any mutation detaches shared storage before changing commands.
    pub fn shares_commands_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.commands, &other.commands)
    }

    pub fn visit_commands(&self, visitor: &mut dyn FnMut(&SceneCommand)) {
        for command in self.commands.iter() {
            visitor(command);
            if let Some(scene) = command.nested_scene() {
                scene.visit_commands(visitor);
            }
        }
    }

    /// Whether any command in this scene introduces a layer. A flat
    /// command list can skip layer walks and keep its shared storage.
    pub fn has_layers(&self) -> bool {
        self.bounds.has_layers
    }

    /// Whether a layer in this scene or a nested scene floats above normal
    /// content. Ordinary retained layers need no separate hit-test pass.
    pub fn has_floating_layers(&self) -> bool {
        self.bounds.has_floating_layers
    }

    pub fn visit_layers(&self, visitor: &mut dyn FnMut(&SceneLayer)) {
        if !self.has_layers() {
            return;
        }
        for command in self.commands.iter() {
            if let SceneCommand::Layer(layer) = command {
                visitor(layer);
            }
            if let Some(scene) = command.nested_scene() {
                scene.visit_layers(visitor);
            }
        }
    }

    pub fn visit_layers_mut(&mut self, visitor: &mut dyn FnMut(&mut SceneLayer)) {
        if !self.has_layers() {
            return;
        }
        for command in Arc::make_mut(&mut self.commands) {
            if let SceneCommand::Layer(layer) = command {
                visitor(layer);
            }
            if let Some(scene) = command.nested_layers_mut() {
                let previous = (scene.content_bounds(), scene.paint_bounds());
                scene.visit_layers_mut(visitor);
                command.refresh_layer_bounds(previous);
            }
        }
        self.rebuild_bounds();
    }

    pub fn content_bounds(&self) -> Option<Rect> {
        self.bounds.content
    }

    pub fn paint_bounds(&self) -> Option<Rect> {
        self.bounds.paint
    }

    /// Transform active at the next drawing command, relative to this scene.
    pub const fn current_transform(&self) -> Transform {
        self.bounds.state.transform
    }

    /// Conservative bounds of the active clip in drawing coordinates,
    /// including a clip inherited from a containing scene. An empty
    /// intersection is known to be invisible. A transform can change the
    /// coordinate space, so report no usable bound while it is active.
    pub fn current_clip_bounds(&self, inherited: Option<Rect>) -> Option<Rect> {
        let state = &self.bounds.state;
        if !state.transform.is_identity() || !state.transform_stack.is_empty() {
            return None;
        }
        match (inherited, state.current_clip()) {
            (Some(outer), Some(inner)) => Some(outer.intersection(inner).unwrap_or(Rect::ZERO)),
            (outer, inner) => inner.or(outer),
        }
    }

    // Follow both ordinary layer paths and layers nested inside an effect.
    // Detach shared scenes on the path and update summaries on the way out.
    fn edit_layer(&mut self, widget_id: WidgetId, edit: &mut dyn FnMut(&mut SceneLayer)) -> bool {
        if !self.has_layers() {
            return false;
        }
        for command in Arc::make_mut(&mut self.commands) {
            if let SceneCommand::Layer(layer) = command
                && layer.widget_id() == widget_id
            {
                edit(layer);
            } else {
                let Some(nested) = command.nested_layers_mut() else {
                    continue;
                };
                let previous = (nested.content_bounds(), nested.paint_bounds());
                if !nested.edit_layer(widget_id, edit) {
                    continue;
                }
                command.refresh_layer_bounds(previous);
            }
            self.rebuild_bounds();
            return true;
        }
        false
    }

    pub fn replace_layer(&mut self, widget_id: WidgetId, mut replacement: SceneLayer) -> bool {
        self.edit_layer(widget_id, &mut |layer| {
            std::mem::swap(layer, &mut replacement)
        })
    }

    pub fn translate(&mut self, delta: Vector) {
        if delta == Vector::ZERO {
            return;
        }
        for command in Arc::make_mut(&mut self.commands) {
            translate_command(command, delta);
        }
        if self.bounds.transformed {
            // What is drawn under a transform moves in that transform's
            // space, which the summary cannot follow.
            self.rebuild_bounds();
        } else {
            self.bounds.translate(delta);
        }
    }

    /// Move the rendered scene by `delta` in its parent's coordinate system.
    ///
    /// Use this when changing the origin of a render target. In contrast
    /// with moving the individual drawing commands, a scale or rotation
    /// inside the scene must not scale or rotate the origin change.
    pub fn translate_in_parent_space(&mut self, delta: Vector) {
        if delta == Vector::ZERO {
            return;
        }
        if !self.bounds.transformed && !self.has_layers() {
            self.translate(delta);
            return;
        }
        for command in Arc::make_mut(&mut self.commands) {
            match command {
                SceneCommand::PushTransform { transform } => {
                    // Moved geometry satisfies M'(p + d) = M(p) + d.
                    let correction = delta - transform.transform_vector(delta);
                    transform.dx += correction.x;
                    transform.dy += correction.y;
                }
                SceneCommand::Layer(layer) => {
                    layer.descriptor = layer.descriptor.clone().translate(delta);
                    Arc::make_mut(&mut layer.scene).translate_in_parent_space(delta);
                }
                cmd => translate_command(cmd, delta),
            }
        }
        self.rebuild_bounds();
    }

    pub fn translate_layer(&mut self, widget_id: WidgetId, delta: Vector) -> bool {
        self.edit_layer(widget_id, &mut |layer| layer.translate(delta))
    }

    /// Update presentation while preserving the current content bounds,
    /// including any changes to nested layers earlier in the frame.
    pub fn set_layer_properties(
        &mut self,
        widget_id: WidgetId,
        properties: LayerProperties,
    ) -> bool {
        self.edit_layer(widget_id, &mut |layer| {
            layer.descriptor.properties = properties
        })
    }

    pub fn replace_layer_descriptor(
        &mut self,
        widget_id: WidgetId,
        mut descriptor: SceneLayerDescriptor,
    ) -> bool {
        self.edit_layer(widget_id, &mut |layer| {
            std::mem::swap(&mut layer.descriptor, &mut descriptor)
        })
    }

    pub fn layer_scene(&self, widget_id: WidgetId) -> Option<&Scene> {
        if !self.has_layers() {
            return None;
        }
        self.commands.iter().find_map(|command| match command {
            SceneCommand::Layer(layer) if layer.widget_id() == widget_id => {
                Some(layer.scene.as_ref())
            }
            _ => command.nested_scene()?.layer_scene(widget_id),
        })
    }

    pub fn reorder_stack_surfaces(&mut self) {
        if !self.has_layers() {
            return;
        }
        let mut stack_layers = self
            .commands
            .iter()
            .enumerate()
            .filter_map(|(index, command)| match command {
                SceneCommand::Layer(layer) if layer.descriptor.is_stack_surface => {
                    Some((index, layer.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();

        stack_layers.sort_by_key(|(index, layer)| (layer.descriptor.stack_order, *index));

        let mut sorted_layers = stack_layers.into_iter().map(|(_, layer)| layer);
        for command in Arc::make_mut(&mut self.commands) {
            if let SceneCommand::Layer(layer) = command
                && layer.descriptor.is_stack_surface
                && let Some(replacement) = sorted_layers.next()
            {
                *layer = replacement;
            }
            if let Some(scene) = command.nested_layers_mut() {
                scene.reorder_stack_surfaces();
            }
        }
        self.rebuild_bounds();
    }

    fn rebuild_bounds(&mut self) {
        self.bounds = SceneBoundsSummary::from_commands(&self.commands);
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct SceneBoundsSummary {
    state: SceneBoundsState,
    content: Option<Rect>,
    paint: Option<Rect>,
    /// Whether any of the commands pushes a transform.
    transformed: bool,
    has_layers: bool,
    has_floating_layers: bool,
}

impl SceneBoundsSummary {
    fn reset(&mut self) {
        self.state.transform = Transform::IDENTITY;
        self.state.transform_stack.clear();
        self.state.clip_stack.clear();
        self.transformed = false;
        self.has_layers = false;
        self.has_floating_layers = false;
        self.content = None;
        self.paint = None;
    }

    fn from_commands(commands: &[SceneCommand]) -> Self {
        let mut summary = Self::default();
        for command in commands {
            summary.push(command);
        }
        summary
    }

    fn push(&mut self, command: &SceneCommand) {
        self.transformed |= matches!(command, SceneCommand::PushTransform { .. });
        match command {
            SceneCommand::Layer(layer) => {
                self.has_layers = true;
                self.has_floating_layers |= matches!(
                    layer.descriptor.composition_mode,
                    LayerCompositionMode::Effect | LayerCompositionMode::Overlay
                ) || layer.scene.has_floating_layers();
            }
            SceneCommand::DrawCustomShader {
                input: Some(input), ..
            } => {
                self.has_layers |= input.has_layers();
                self.has_floating_layers |= input.has_floating_layers();
            }
            _ => {}
        }
        let (content, paint) = self.state.command_bounds(command);
        Self::include(&mut self.content, content);
        Self::include(&mut self.paint, paint);
    }

    fn extend(&mut self, other: &Self) {
        debug_assert!(self.state.is_balanced());
        debug_assert!(other.state.is_balanced());
        self.transformed |= other.transformed;
        self.has_layers |= other.has_layers;
        self.has_floating_layers |= other.has_floating_layers;
        Self::include(&mut self.content, other.content);
        Self::include(&mut self.paint, other.paint);
    }

    /// Moves the summary with commands that were all moved by `delta`.
    /// Without a transform among them, every rectangle and clip the
    /// summary was made from moved by `delta` too.
    fn translate(&mut self, delta: Vector) {
        debug_assert!(!self.transformed);
        self.content = self.content.map(|bounds| bounds.translate(delta));
        self.paint = self.paint.map(|bounds| bounds.translate(delta));
        for clip in &mut self.state.clip_stack {
            *clip = clip.translate(delta);
        }
    }

    fn include(bounds: &mut Option<Rect>, additional: Option<Rect>) {
        let Some(additional) = additional else {
            return;
        };
        *bounds = Some(match *bounds {
            Some(existing) => existing.union(additional),
            None => additional,
        });
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct SceneBoundsState {
    transform: Transform,
    transform_stack: Vec<Transform>,
    clip_stack: Vec<Rect>,
}

impl SceneBoundsState {
    fn is_balanced(&self) -> bool {
        self.transform.is_identity()
            && self.transform_stack.is_empty()
            && self.clip_stack.is_empty()
    }

    fn command_bounds(&mut self, command: &SceneCommand) -> (Option<Rect>, Option<Rect>) {
        match command {
            SceneCommand::Clear(_) => {
                let clip = self.current_clip();
                (clip, clip)
            }
            SceneCommand::FillRect { rect, .. } => self.apply_rect(*rect),
            SceneCommand::StrokeRect { rect, stroke, .. } => {
                self.apply_rect(rect.inflate(stroke.width * 0.5, stroke.width * 0.5))
            }
            SceneCommand::FillPath { path, .. } => self.apply_rect(path.bounds()),
            SceneCommand::StrokePath { path, stroke, .. } => self.apply_rect(
                path.bounds()
                    .inflate(stroke.width * 0.5, stroke.width * 0.5),
            ),
            SceneCommand::DrawText(text) => self.apply_rect(text.rect),
            SceneCommand::DrawShapedText(text) => self.apply_rect(text.translated_bounds()),
            SceneCommand::DrawShapedTextWindow(text) => self.apply_rect(text.translated_bounds()),
            SceneCommand::DrawImage { rect, .. } => self.apply_rect(*rect),
            SceneCommand::DrawImageQuad { points, .. } => self.apply_points(*points),
            SceneCommand::DrawShaderRect { rect, .. }
            | SceneCommand::DrawCustomShader { rect, .. } => self.apply_rect(*rect),
            SceneCommand::PushClip { rect } => {
                let clip = self.transform.transform_rect_bbox(*rect);
                self.push_clip(clip);
                (None, None)
            }
            SceneCommand::PushClipPath { path } => {
                let clip = self.transform.transform_rect_bbox(path.bounds());
                self.push_clip(clip);
                (None, None)
            }
            SceneCommand::PopClip => {
                self.clip_stack.pop();
                (None, None)
            }
            SceneCommand::PushTransform { transform } => {
                self.transform_stack.push(self.transform);
                self.transform = transform.then(self.transform);
                (None, None)
            }
            SceneCommand::PopTransform => {
                self.transform = self.transform_stack.pop().unwrap_or_default();
                (None, None)
            }
            SceneCommand::PushTextRenderPolicy { .. } | SceneCommand::PopTextRenderPolicy => {
                (None, None)
            }
            SceneCommand::Layer(layer) => self.apply_distinct_rects(
                layer.descriptor.presented_content_bounds(),
                layer.descriptor.presented_paint_bounds(),
            ),
            SceneCommand::FillRoundedRect { rect, shadow, .. } => {
                let bounds = match shadow {
                    Some(shadow) if shadow.placement != ShadowPlacement::Inside => {
                        let extent = shadow.extent();
                        let shadow_rect = rect
                            .inflate(extent, extent)
                            .translate(Vector::new(shadow.offset_x, shadow.offset_y));
                        rect.union(shadow_rect)
                    }
                    Some(_) | None => *rect,
                };
                self.apply_rect(bounds)
            }
            SceneCommand::Label { rect, .. } => self.apply_rect(*rect),
        }
    }

    fn apply_rect(&self, rect: Rect) -> (Option<Rect>, Option<Rect>) {
        let transformed = self.transform.transform_rect_bbox(rect);
        (Some(transformed), self.clip_rect(transformed))
    }

    fn apply_distinct_rects(&self, content: Rect, paint: Rect) -> (Option<Rect>, Option<Rect>) {
        let content = self.transform.transform_rect_bbox(content);
        let paint = self.transform.transform_rect_bbox(paint);
        (Some(content), self.clip_rect(paint))
    }

    fn apply_points(&self, points: [Point; 4]) -> (Option<Rect>, Option<Rect>) {
        let transformed = points.map(|point| self.transform.transform_point(point));
        let bounds = points_bounds(&transformed);
        (Some(bounds), self.clip_rect(bounds))
    }

    fn push_clip(&mut self, clip: Rect) {
        let clip = self.clip_rect(clip).unwrap_or(Rect::ZERO);
        self.clip_stack.push(clip);
    }

    fn clip_rect(&self, rect: Rect) -> Option<Rect> {
        let mut clipped = rect;
        for clip in &self.clip_stack {
            clipped = clipped.intersection(*clip)?;
        }
        Some(clipped)
    }

    fn current_clip(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }
}

impl SceneLayer {
    fn translate(&mut self, delta: Vector) {
        self.descriptor = self.descriptor.clone().translate(delta);
        Arc::make_mut(&mut self.scene).translate_in_parent_space(delta);
    }
}

fn translate_command(command: &mut SceneCommand, delta: Vector) {
    match command {
        SceneCommand::Clear(_)
        | SceneCommand::PopClip
        | SceneCommand::PopTransform
        | SceneCommand::PushTextRenderPolicy { .. }
        | SceneCommand::PopTextRenderPolicy => {}
        SceneCommand::FillRect { rect, brush } | SceneCommand::StrokeRect { rect, brush, .. } => {
            *rect = rect.translate(delta);
            translate_brush(brush, delta);
        }
        SceneCommand::DrawImage { rect, .. }
        | SceneCommand::DrawShaderRect { rect, .. }
        | SceneCommand::PushClip { rect }
        | SceneCommand::Label { rect, .. } => {
            *rect = rect.translate(delta);
        }
        SceneCommand::DrawCustomShader { rect, input, .. } => {
            *rect = rect.translate(delta);
            if let Some(scene) = input {
                Arc::make_mut(scene).translate_in_parent_space(delta);
            }
        }
        SceneCommand::DrawImageQuad { points, .. } => {
            for point in points {
                *point += delta;
            }
        }
        SceneCommand::FillPath { path, brush } | SceneCommand::StrokePath { path, brush, .. } => {
            *path = translate_path(path, delta);
            translate_brush(brush, delta);
        }
        SceneCommand::PushClipPath { path } => {
            *path = translate_path(path, delta);
        }
        SceneCommand::DrawText(text) => {
            text.rect = text.rect.translate(delta);
        }
        SceneCommand::DrawShapedText(text) => {
            text.origin += delta;
        }
        SceneCommand::DrawShapedTextWindow(text) => {
            text.origin += delta;
        }
        SceneCommand::PushTransform { .. } => {}
        SceneCommand::Layer(layer) => {
            layer.translate(delta);
        }
        SceneCommand::FillRoundedRect { rect, brush, .. } => {
            *rect = rect.translate(delta);
            translate_brush(brush, delta);
        }
    }
}

/// Gradient axes are in scene coordinates, so they move with their shape.
fn translate_brush(brush: &mut Brush, delta: Vector) {
    if let Brush::LinearGradient { start, end, .. } = brush {
        *start += delta;
        *end += delta;
    }
}

fn points_bounds(points: &[Point]) -> Rect {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Rect::from_points(Point::new(min_x, min_y), Point::new(max_x, max_y))
}

fn translate_path(path: &Path, delta: Vector) -> Path {
    let mut builder = PathBuilder::with_capacity(path.elements().len());
    for element in path.elements() {
        match element {
            PathElement::MoveTo(point) => {
                builder.move_to(*point + delta);
            }
            PathElement::LineTo(point) => {
                builder.line_to(*point + delta);
            }
            PathElement::QuadTo { ctrl, to } => {
                builder.quad_to(*ctrl + delta, *to + delta);
            }
            PathElement::CubicTo { ctrl1, ctrl2, to } => {
                builder.cubic_to(*ctrl1 + delta, *ctrl2 + delta, *to + delta);
            }
            PathElement::Close => {
                builder.close();
            }
        }
    }
    builder.build()
}

impl From<TextRun> for SceneCommand {
    fn from(value: TextRun) -> Self {
        Self::DrawText(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisteredImageFormat {
    Rgba8,
}

impl RegisteredImageFormat {
    const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8 => 4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RegisteredImage {
    data: Arc<[u8]>,
    edit: Option<Arc<ImageEdit>>,
    width: u32,
    height: u32,
    format: RegisteredImageFormat,
    svg: Option<Arc<[u8]>>,
    mipmaps_enabled: bool,
}

/// A tightly packed rectangle relative to a particular earlier image.
#[derive(Debug)]
pub struct Rgba8Update {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug)]
struct ImageEdit {
    // Share unmodified rows across snapshots. The weak link identifies the
    // previous GPU contents without keeping a chain of old edits alive.
    rows: Vec<Option<Arc<[u8]>>>,
    previous: Option<std::sync::Weak<ImageEdit>>,
    update: Rgba8Update,
    packed: std::sync::OnceLock<Vec<u8>>,
}

impl PartialEq for RegisteredImage {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.format == other.format
            && self.mipmaps_enabled == other.mipmaps_enabled
            && self.svg == other.svg
            && (self.shares_pixels(other) || self.bytes() == other.bytes())
    }
}

impl Eq for RegisteredImage {}

/// Renderer-neutral metadata for an image whose pixels are owned outside the
/// frame's CPU image registry.
///
/// The renderer backend is responsible for resolving the matching
/// [`ImageHandle`] to a backend resource. Keeping only dimensions in the scene
/// frame lets widgets participate in normal image layout, clipping, sampling,
/// and retained rendering without making the scene model depend on a GPU API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisteredExternalImage {
    width: u32,
    height: u32,
}

impl RegisteredExternalImage {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::new(
                "external image dimensions must both be non-zero",
            ));
        }
        Ok(Self { width, height })
    }

    pub const fn width(self) -> u32 {
        self.width
    }

    pub const fn height(self) -> u32 {
        self.height
    }
}

impl RegisteredImage {
    pub fn from_rgba8(width: u32, height: u32, data: impl Into<Vec<u8>>) -> Result<Self> {
        Self::from_pixels(width, height, RegisteredImageFormat::Rgba8, data)
    }

    pub fn from_svg(svg: impl AsRef<[u8]>) -> Result<Self> {
        let svg = Arc::<[u8]>::from(svg.as_ref());
        let tree = parse_svg_image(&svg)?;
        let size = tree.size().to_int_size();
        let mut image = Self::from_svg_tree_at_size(&tree, size.width(), size.height())?;
        image.svg = Some(svg);
        Ok(image)
    }

    pub fn from_svg_at_size(width: u32, height: u32, svg: impl AsRef<[u8]>) -> Result<Self> {
        let svg = Arc::<[u8]>::from(svg.as_ref());
        let tree = parse_svg_image(&svg)?;
        let mut image = Self::from_svg_tree_at_size(&tree, width, height)?;
        image.svg = Some(svg);
        Ok(image)
    }

    pub fn from_pixels(
        width: u32,
        height: u32,
        format: RegisteredImageFormat,
        data: impl Into<Vec<u8>>,
    ) -> Result<Self> {
        let data = data.into();
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(format.bytes_per_pixel()))
            .ok_or_else(|| Error::new("bitmap dimensions exceed addressable memory"))?;
        if data.len() != expected_len {
            return Err(Error::new(format!(
                "image data length {} does not match expected size {} for a {}x{} {:?} image",
                data.len(),
                expected_len,
                width,
                height,
                format
            )));
        }

        Ok(Self {
            data: Arc::<[u8]>::from(data),
            edit: None,
            width,
            height,
            format,
            svg: None,
            mipmaps_enabled: true,
        })
    }

    /// Disables mipmap generation for this image.
    ///
    /// This is useful for frequently updated bitmap resources such as paint
    /// canvases, where rebuilding a full mip pyramid for every content update
    /// costs more than base-level linear filtering.
    pub const fn without_mipmaps(mut self) -> Self {
        self.mipmaps_enabled = false;
        self
    }

    pub const fn mipmaps_enabled(&self) -> bool {
        self.mipmaps_enabled
    }

    pub fn bytes(&self) -> &[u8] {
        let Some(edit) = &self.edit else {
            return &self.data;
        };
        edit.packed.get_or_init(|| {
            let mut bytes = self.data.to_vec();
            for (row, source) in bytes
                .chunks_exact_mut(self.width as usize * 4)
                .zip(&edit.rows)
            {
                if let Some(source) = source {
                    row.copy_from_slice(source);
                }
            }
            bytes
        })
    }

    /// Whether both images refer to the same immutable bitmap revision.
    pub fn shares_pixels(&self, other: &Self) -> bool {
        match (&self.edit, &other.edit) {
            (None, None) => Arc::ptr_eq(&self.data, &other.data),
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// Make an immutable revision of a non-mipmapped bitmap. Older frames,
    /// exports and renderers that skipped revisions can still read all bytes.
    pub fn with_rgba8_region(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<Self> {
        if self.is_svg()
            || self.mipmaps_enabled
            || self.format != RegisteredImageFormat::Rgba8
            || width == 0
            || height == 0
            || width > self.width
            || height > self.height
            || x > self.width - width
            || y > self.height - height
            || width as usize * height as usize * 4 != pixels.len()
        {
            return Err(Error::new("invalid RGBA8 bitmap update"));
        }
        let mut rows = self.edit.as_ref().map_or_else(
            || vec![None; self.height as usize],
            |edit| edit.rows.clone(),
        );
        let stride = self.width as usize * 4;
        for (index, patch) in pixels.chunks_exact(width as usize * 4).enumerate() {
            let i = y as usize + index;
            let start = i * stride;
            let row = rows[i].get_or_insert_with(|| Arc::from(&self.data[start..start + stride]));
            let left = x as usize * 4;
            Arc::make_mut(row)[left..left + patch.len()].copy_from_slice(patch);
        }
        Ok(Self {
            edit: Some(Arc::new(ImageEdit {
                rows,
                previous: self.edit.as_ref().map(Arc::downgrade),
                update: Rgba8Update {
                    x,
                    y,
                    width,
                    height,
                    pixels,
                },
                packed: std::sync::OnceLock::new(),
            })),
            ..self.clone()
        })
    }

    /// Returns a patch only when the texture holds exactly its predecessor.
    pub fn rgba8_update_since(&self, previous: &Self) -> Option<&Rgba8Update> {
        let edit = self.edit.as_ref()?;
        let matches = match (&edit.previous, &previous.edit) {
            (None, None) => Arc::ptr_eq(&self.data, &previous.data),
            (Some(a), Some(b)) => std::ptr::eq(a.as_ptr(), Arc::as_ptr(b)),
            _ => false,
        };
        matches.then_some(&edit.update)
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn format(&self) -> RegisteredImageFormat {
        self.format
    }

    pub fn is_svg(&self) -> bool {
        self.svg.is_some()
    }

    pub fn svg_bytes(&self) -> Option<&[u8]> {
        self.svg.as_deref()
    }

    pub fn rasterize_svg_at_size(&self, width: u32, height: u32) -> Result<Option<Self>> {
        let Some(svg) = &self.svg else {
            return Ok(None);
        };
        let tree = parse_svg_image(svg)?;
        Self::from_svg_tree_at_size(&tree, width, height).map(Some)
    }

    fn from_svg_tree_at_size(tree: &resvg::usvg::Tree, width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::new("SVG raster dimensions must be non-zero"));
        }

        let source_size = tree.size();
        let scale_x = width as f32 / source_size.width();
        let scale_y = height as f32 / source_size.height();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| Error::new("failed to allocate SVG raster pixmap"))?;
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(scale_x, scale_y),
            &mut pixmap.as_mut(),
        );

        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for pixel in pixmap.pixels() {
            if pixel.alpha() == 0 {
                data.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let color = pixel.demultiply();
                data.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
            }
        }

        Self::from_rgba8(width, height, data)
    }
}

fn parse_svg_image(svg: &[u8]) -> Result<resvg::usvg::Tree> {
    let options = resvg::usvg::Options::default();
    resvg::usvg::Tree::from_data(svg, &options, &resvg::usvg::Resolvers::default())
        .map_err(|err| Error::new(format!("failed to parse SVG image: {err}")))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageRegistry {
    images: HashMap<ImageHandle, RegisteredImage>,
    external_images: HashMap<ImageHandle, RegisteredExternalImage>,
}

impl ImageRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(
        &mut self,
        handle: ImageHandle,
        image: RegisteredImage,
    ) -> Option<RegisteredImage> {
        self.external_images.remove(&handle);
        self.images.insert(handle, image)
    }

    pub fn insert_external(
        &mut self,
        handle: ImageHandle,
        image: RegisteredExternalImage,
    ) -> Option<RegisteredExternalImage> {
        self.images.remove(&handle);
        self.external_images.insert(handle, image)
    }

    pub fn get(&self, handle: ImageHandle) -> Option<&RegisteredImage> {
        self.images.get(&handle)
    }

    pub fn get_external(&self, handle: ImageHandle) -> Option<&RegisteredExternalImage> {
        self.external_images.get(&handle)
    }

    pub fn dimensions(&self, handle: ImageHandle) -> Option<(u32, u32)> {
        self.get(handle)
            .map(|image| (image.width(), image.height()))
            .or_else(|| {
                self.get_external(handle)
                    .map(|image| (image.width(), image.height()))
            })
    }

    pub fn contains(&self, handle: ImageHandle) -> bool {
        self.images.contains_key(&handle) || self.external_images.contains_key(&handle)
    }

    pub fn iter(&self) -> impl Iterator<Item = (ImageHandle, &RegisteredImage)> {
        self.images.iter().map(|(handle, image)| (*handle, image))
    }

    pub fn iter_external(&self) -> impl Iterator<Item = (ImageHandle, &RegisteredExternalImage)> {
        self.external_images
            .iter()
            .map(|(handle, image)| (*handle, image))
    }

    pub fn len(&self) -> usize {
        self.images.len() + self.external_images.len()
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.external_images.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneFrame {
    /// Host render target for this frame. The target may be a platform window
    /// or an embedded viewport/region represented by SUI's `WindowId`.
    pub window_id: WindowId,
    pub viewport: Size,
    pub surface_size: Size,
    pub scale_factor: f32,
    pub dirty_regions: Vec<DirtyRegion>,
    pub layer_updates: Vec<SceneLayerUpdate>,
    pub scene: Scene,
    pub font_registry: Arc<FontRegistry>,
    pub image_registry: Arc<ImageRegistry>,
    pub text_layout_registry: Arc<TextLayoutRegistry>,
}

impl SceneFrame {
    pub fn new(window_id: WindowId, viewport: Size) -> Self {
        Self {
            window_id,
            viewport,
            surface_size: viewport,
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: Vec::new(),
            scene: Scene::new(),
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Brush, ImageRegistry, ImageSource, LayerCompositionMode, LayerProperties,
        RegisteredExternalImage, RegisteredImage, RegisteredImageFormat, Scene, SceneBoundsSummary,
        SceneCommand, SceneFrame, SceneLayer, SceneLayerDescriptor, SceneLayerId, SceneLayerUpdate,
        SceneLayerUpdateKind, ShadowParams, ShadowPlacement, StrokeStyle, TextRenderCoveragePolicy,
        TextRenderMode, TextRenderPolicy, TextSubpixelOrder, WidgetShader,
    };
    use std::sync::Arc;
    use sui_core::{
        Color, FontHandle, ImageHandle, Path, Point, Rect, Transform, Vector, WidgetId, WindowId,
    };
    use sui_text::{
        FontRegistry, RegisteredFont, ShapedText, ShapedTextWindow, TextRun, TextStyle, TextSystem,
    };

    fn assert_send_sync<T: Send + Sync>() {}

    fn assert_bounds_summary_matches_commands(scene: &Scene) {
        let recomputed = SceneBoundsSummary::from_commands(&scene.commands);
        assert_eq!(scene.bounds, recomputed);
        assert_eq!(scene.content_bounds(), recomputed.content);
        assert_eq!(scene.paint_bounds(), recomputed.paint);
    }

    #[test]
    fn text_compositing_follows_its_scope_when_scenes_are_combined_or_recycled() {
        use super::{TextCompositing, TextRenderSettings};
        let browser = TextRenderPolicy::browser();
        let linear = browser.with_compositing(TextCompositing::Linear);
        let scoped = |settings| {
            let mut scene = Scene::new();
            scene.push_text_render_settings(settings);
            scene.push(SceneCommand::PushTextRenderPolicy {
                policy: TextRenderPolicy::new(),
            });
            scene.push(SceneCommand::PopTextRenderPolicy);
            scene.push(SceneCommand::PopTextRenderPolicy);
            scene
        };
        let original = scoped(browser);
        let other = scoped(linear);
        assert_eq!(original.commands(), other.commands());
        assert_ne!(original, other);
        let mut scene = Scene::new();
        scene.append_ref(&original);
        assert!(scene.shares_commands_with(&original));
        scene.append_translated(&other, Vector::new(3.0, 5.0));
        let spare = scene.append_recycling(scoped(browser)).unwrap();
        assert!(spare.commands().is_empty());
        assert!(spare.text_compositing_overrides().is_empty());
        scene.append(original.clone());
        for (index, settings) in [(0, browser), (4, linear), (8, browser), (12, browser)] {
            assert_eq!(scene.text_render_settings(index), Some(settings));
            assert_eq!(
                scene.text_render_settings(index + 1),
                Some(TextRenderSettings::default())
            );
            assert_eq!(scene.text_render_settings(index + 2), None);
        }
        assert_eq!(scene.text_render_settings(16), None);
        assert_eq!(original.text_compositing_overrides().len(), 1);
        scene.clear();
        assert!(scene.text_compositing_overrides().is_empty());
        scene.push_text_render_settings(TextRenderSettings::default());
        assert_eq!(
            scene.text_render_settings(0),
            Some(TextRenderSettings::default())
        );
    }

    #[test]
    fn flat_layer_walks_keep_command_storage_and_appends_propagate_layers() {
        let mut flat = Scene::new();
        flat.push(SceneCommand::Clear(Color::WHITE));
        let previous = flat.clone();
        flat.visit_layers_mut(&mut |_| panic!("unexpected layer"));
        flat.reorder_stack_surfaces();
        assert!(!flat.translate_layer(WidgetId::new(1), Vector::new(2.0, 0.0)));
        assert!(flat.shares_commands_with(&previous));

        let id = WidgetId::new(22);
        let mut child = Scene::new();
        child.push(SceneCommand::Layer(SceneLayer::new(
            id,
            Rect::ZERO,
            previous,
        )));
        let mut translated = flat.clone();
        translated.append_translated(&child, Vector::new(3.0, 0.0));
        assert!(translated.layer_scene(id).is_some());
        let spare = flat.append_recycling(child).unwrap();
        assert!(!spare.has_layers());
        assert!(flat.has_layers());
        let mut visited = Vec::new();
        flat.visit_layers_mut(&mut |layer| visited.push(layer.widget_id()));
        assert_eq!(visited, [id]);
        flat.clear();
        assert!(!flat.has_layers());
    }

    #[test]
    fn nested_layer_updates_preserve_earlier_motion_and_refresh_floating_summary() {
        let outer = WidgetId::new(1);
        let inner = WidgetId::new(2);
        let b = Rect::new(3., 4., 10., 20.);
        let child = SceneLayer::new(inner, b, Scene::new());
        let mut parent = Scene::new();
        parent.push(SceneCommand::Layer(child));
        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::new(outer, b, parent)));
        let old = scene.clone();
        assert!(!scene.has_floating_layers());
        let translate = |x| LayerProperties::default().with_translation(Vector::new(x, 0.));
        assert!(scene.set_layer_properties(inner, translate(12.)));
        assert!(scene.set_layer_properties(outer, translate(8.)));
        assert_eq!(
            scene.paint_bounds(),
            Some(b.translate(Vector::new(20., 0.)))
        );
        scene.visit_layers_mut(&mut |layer| {
            if layer.widget_id() == inner {
                layer.descriptor.properties = translate(20.);
                layer.descriptor.composition_mode = LayerCompositionMode::Overlay;
            }
        });
        assert_eq!(
            scene.content_bounds(),
            Some(b.translate(Vector::new(28., 0.)))
        );
        assert!(scene.has_floating_layers());
        assert_eq!(old.paint_bounds(), Some(b));
        assert!(!old.has_floating_layers());
        let mut appended = old.clone();
        let spare = appended.append_recycling(scene).unwrap();
        assert!(appended.has_floating_layers());
        assert!(!spare.has_floating_layers());
        appended.clear();
        assert!(!appended.has_floating_layers());
    }

    #[test]
    fn recycled_command_storage_does_not_leak_bounds_or_mutate_retained_scenes() {
        let fill = |rect| SceneCommand::FillRect {
            rect,
            brush: Brush::Solid(Color::WHITE),
        };
        let rect = Rect::new(2.0, 4.0, 10.0, 20.0);
        let mut parent = Scene::new();
        parent.push(fill(rect));
        let mut child = Scene::new();
        child.push(SceneCommand::PushTransform {
            transform: Transform::translation(8.0, 0.0),
        });
        child.push(SceneCommand::PushClip { rect });
        child.push(fill(rect));
        let capacity = child.commands.capacity();
        let mut spare = parent.append_recycling(child).unwrap();
        assert!(spare.commands().is_empty());
        assert_eq!(spare.commands.capacity(), capacity);
        assert_bounds_summary_matches_commands(&spare);
        let distant = Rect::new(100.0, 200.0, 2.0, 3.0);
        spare.push(fill(distant));
        assert_eq!(spare.paint_bounds(), Some(distant));
        let retained = spare.clone();
        assert!(parent.append_recycling(spare).is_none());
        assert_bounds_summary_matches_commands(&parent);
        assert_eq!(retained.commands(), &[fill(distant)]);
        assert_eq!(retained.paint_bounds(), Some(distant));
        let mut empty = Scene::new();
        let spare = empty.append_recycling(retained.clone()).unwrap();
        assert!(empty.shares_commands_with(&retained));
        assert_bounds_summary_matches_commands(&spare);
    }

    #[test]
    fn scene_frame_is_send_sync() {
        assert_send_sync::<SceneFrame>();
    }

    #[test]
    fn layer_scale_maps_around_its_anchor() {
        let bounds = Rect::new(100.0, 50.0, 200.0, 100.0);
        let centered = LayerProperties::default().with_scale(0.5);

        assert_eq!(
            centered.map_rect(bounds, bounds),
            Rect::new(150.0, 75.0, 100.0, 50.0)
        );
        let top = centered
            .with_scale_anchor(Vector::new(0.5, 0.0))
            .with_translation(Vector::new(0.0, 8.0));
        assert_eq!(
            top.map_rect(bounds, bounds),
            Rect::new(150.0, 58.0, 100.0, 50.0)
        );
        let transform = top.transform(bounds);
        let corner = transform.transform_point(Point::new(100.0, 50.0));
        assert_eq!(corner, Point::new(150.0, 58.0));
        assert!(!LayerProperties::default().is_scaled());
    }

    #[test]
    fn translating_a_scene_moves_its_bounds_with_its_commands() {
        let fill = |rect: Rect| SceneCommand::FillRect {
            rect,
            brush: Color::rgba(0.2, 0.4, 0.6, 1.0).into(),
        };
        let delta = Vector::new(12.0, -40.0);

        // Clipped and unclipped shapes, a nested layer, and a clip left open.
        let mut scene = Scene::new();
        scene.push(fill(Rect::new(10.0, 20.0, 80.0, 30.0)));
        scene.push(SceneCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 64.0, 64.0),
        });
        scene.push(fill(Rect::new(32.0, 48.0, 100.0, 40.0)));
        scene.push(SceneCommand::PopClip);
        scene.push(SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(7),
            Rect::new(200.0, 8.0, 40.0, 16.0),
            Scene::new(),
        )));
        scene.push(SceneCommand::PushClip {
            rect: Rect::new(100.0, 100.0, 50.0, 50.0),
        });
        scene.push(fill(Rect::new(120.0, 90.0, 60.0, 30.0)));
        let before = (scene.content_bounds(), scene.paint_bounds());
        scene.translate(delta);
        assert_bounds_summary_matches_commands(&scene);
        assert_eq!(
            scene.content_bounds(),
            before.0.map(|bounds| bounds.translate(delta))
        );
        assert_eq!(
            scene.paint_bounds(),
            before.1.map(|bounds| bounds.translate(delta))
        );

        // What is drawn under a transform moves in that transform's space.
        let mut scaled = Scene::new();
        scaled.push(SceneCommand::PushTransform {
            transform: Transform::scale(2.0, 2.0),
        });
        scaled.push(fill(Rect::new(10.0, 10.0, 20.0, 20.0)));
        scaled.push(SceneCommand::PopTransform);
        scaled.push(fill(Rect::new(0.0, 0.0, 4.0, 4.0)));
        scaled.translate(delta);
        assert_bounds_summary_matches_commands(&scaled);

        // A scene keeps that knowledge when it is appended to another.
        let mut parent = Scene::new();
        parent.push(fill(Rect::new(0.0, 0.0, 8.0, 8.0)));
        parent.append(scaled);
        parent.translate(delta);
        assert_bounds_summary_matches_commands(&parent);
    }

    #[test]
    fn translating_a_scene_moves_gradient_axes_with_their_shapes() {
        let gradient = |start: Point, end: Point| Brush::LinearGradient {
            start,
            end,
            stops: vec![
                super::GradientStop {
                    offset: 0.0,
                    color: Color::rgba(1.0, 0.0, 0.0, 1.0),
                },
                super::GradientStop {
                    offset: 1.0,
                    color: Color::rgba(0.0, 0.0, 1.0, 1.0),
                },
            ],
        };
        let axis = |brush: &Brush| match brush {
            Brush::LinearGradient { start, end, .. } => (*start, *end),
            Brush::Solid(_) => panic!("a gradient brush"),
        };
        let (start, end) = (Point::new(10.0, 5.0), Point::new(90.0, 5.0));
        let mut path = Path::builder();
        path.move_to(Point::new(10.0, 0.0));
        path.line_to(Point::new(90.0, 0.0));
        path.line_to(Point::new(90.0, 10.0));
        path.close();
        let path = path.build();
        let mut scene = Scene::new();
        scene.push(SceneCommand::FillRect {
            rect: Rect::new(10.0, 0.0, 80.0, 10.0),
            brush: gradient(start, end),
        });
        scene.push(SceneCommand::StrokeRect {
            rect: Rect::new(10.0, 0.0, 80.0, 10.0),
            brush: gradient(start, end),
            stroke: StrokeStyle::new(1.0),
        });
        scene.push(SceneCommand::FillPath {
            path: path.clone(),
            brush: gradient(start, end),
        });
        scene.push(SceneCommand::StrokePath {
            path,
            brush: gradient(start, end),
            stroke: StrokeStyle::new(1.0),
        });
        scene.push(SceneCommand::FillRoundedRect {
            rect: Rect::new(10.0, 0.0, 80.0, 10.0),
            radii: [4.0; 4],
            brush: gradient(start, end),
            border: None,
            shadow: None,
        });

        let delta = Vector::new(3.0, 40.0);
        scene.translate(delta);
        let moved = (start + delta, end + delta);
        for command in scene.commands() {
            let brush = match command {
                SceneCommand::FillRect { brush, .. }
                | SceneCommand::StrokeRect { brush, .. }
                | SceneCommand::FillPath { brush, .. }
                | SceneCommand::StrokePath { brush, .. }
                | SceneCommand::FillRoundedRect { brush, .. } => brush,
                other => panic!("unexpected command {other:?}"),
            };
            assert_eq!(axis(brush), moved, "{command:?}");
        }
    }

    #[test]
    fn translated_append_matches_detached_clone_in_and_out_of_a_clip() {
        let mut row = Scene::new();
        row.push(SceneCommand::FillPath {
            path: Path::circle(Point::new(8.0, 16.0), 5.0),
            brush: Color::WHITE.into(),
        });
        let retained = row.clone();
        for dy in [0.0, -2.0, 11.0] {
            for clip in [true, false] {
                let mut combined = Scene::new();
                if clip {
                    combined.push(SceneCommand::PushClip {
                        rect: Rect::new(0., 0., 20., 16.),
                    });
                }
                let mut expected = combined.clone();
                let delta = Vector::new(0., dy);
                let mut moved = row.clone();
                moved.translate(delta);
                expected.append(moved);
                combined.append_translated(&row, delta);
                assert_eq!(combined, expected);
                assert_bounds_summary_matches_commands(&combined);
                assert!(row.shares_commands_with(&retained));
            }
        }
    }

    #[test]
    fn bitmap_revisions_validate_regions_and_only_patch_their_own_parent() {
        let base = RegisteredImage::from_rgba8(3, 2, vec![0; 24]).unwrap();
        assert!(base.with_rgba8_region(0, 0, 1, 1, vec![0; 4]).is_err());
        let base = base.without_mipmaps();
        for (x, y, w, h, n) in [
            (3, 0, 1, 1, 4),
            (0, 1, 1, 2, 8),
            (0, 0, 1, 1, 5),
            (0, 0, 0, 1, 0),
            (u32::MAX, 0, 1, 1, 4),
        ] {
            assert!(base.with_rgba8_region(x, y, w, h, vec![0; n]).is_err());
        }
        let a = base.with_rgba8_region(1, 0, 1, 2, vec![1; 8]).unwrap();
        let b = base.with_rgba8_region(1, 0, 1, 2, vec![2; 8]).unwrap();
        let c = a.with_rgba8_region(2, 0, 1, 1, vec![3; 4]).unwrap();
        assert!(c.rgba8_update_since(&a).is_some());
        assert!(c.rgba8_update_since(&b).is_none());
        assert!(c.rgba8_update_since(&base).is_none());
        assert!(c.edit.as_ref().unwrap().packed.get().is_none());
        assert_eq!(
            c.bytes(),
            &[
                0, 0, 0, 0, 1, 1, 1, 1, 3, 3, 3, 3, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn borrowed_append_preserves_commands_bounds_and_source_under_nested_scopes() {
        for inherited in [false, true] {
            for unbalanced_source in [false, true] {
                let mut source = Scene::new();
                source.push(SceneCommand::PushTransform {
                    transform: Transform::translation(4.0, 7.0),
                });
                source.push(SceneCommand::FillRect {
                    rect: Rect::new(2.0, 3.0, 20.0, 30.0),
                    brush: Color::WHITE.into(),
                });
                if !unbalanced_source {
                    source.push(SceneCommand::PopTransform);
                }
                let snapshot = source.clone();
                let mut actual = Scene::new();
                if inherited {
                    actual.push(SceneCommand::PushClip {
                        rect: Rect::new(0.0, 0.0, 16.0, 18.0),
                    });
                    actual.push(SceneCommand::PushTransform {
                        transform: Transform::translation(1.0, 2.0),
                    });
                }
                let mut expected = actual.clone();
                expected.append(source.clone());
                actual.append_ref(&source);
                assert_eq!(actual, expected);
                assert_eq!(source, snapshot);
                assert_bounds_summary_matches_commands(&actual);
                source.clear();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn scene_command_variants_store_extended_primitives() {
        let text = SceneCommand::DrawText(TextRun {
            rect: Rect::new(4.0, 8.0, 120.0, 24.0),
            text: "hello".to_string(),
            style: TextStyle::new(Color::WHITE),
        });
        let shaped_layout = TextSystem::new()
            .shape_text_persistent(
                None,
                "hello",
                sui_core::Size::new(120.0, 24.0),
                TextStyle::new(Color::WHITE),
                &FontRegistry::new(),
            )
            .unwrap();
        let shaped_text = SceneCommand::DrawShapedText(ShapedText {
            origin: Point::new(4.0, 8.0),
            layout_handle: shaped_layout.handle(),
            layout_version: shaped_layout.version(),
            bounds: shaped_layout.measurement().bounds,
            color_override: None,
        });
        let shaped_window = SceneCommand::DrawShapedTextWindow(ShapedTextWindow::new(
            Point::new(4.0, 8.0),
            &shaped_layout,
            0..1,
        ));
        let image = SceneCommand::DrawImage {
            rect: Rect::new(0.0, 0.0, 32.0, 32.0),
            source: ImageSource::new(ImageHandle::new(7))
                .with_tint(Color::rgba(1.0, 0.0, 0.0, 1.0)),
        };
        let shader = SceneCommand::DrawShaderRect {
            rect: Rect::new(0.0, 0.0, 32.0, 8.0),
            shader: WidgetShader::ColorPickerHueBar,
        };
        let stroke = SceneCommand::StrokeRect {
            rect: Rect::new(1.0, 2.0, 30.0, 12.0),
            brush: Brush::Solid(Color::BLACK),
            stroke: StrokeStyle::new(2.0),
        };
        let path_fill = SceneCommand::FillPath {
            path: Path::from(Rect::new(3.0, 4.0, 12.0, 10.0)),
            brush: Brush::Solid(Color::WHITE),
        };
        let clip_path = SceneCommand::PushClipPath {
            path: Path::circle(sui_core::Point::new(10.0, 10.0), 4.0),
        };
        let transform = SceneCommand::PushTransform {
            transform: Transform::translation(3.0, 5.0),
        };
        let text_policy = SceneCommand::PushTextRenderPolicy {
            policy: TextRenderPolicy::new()
                .with_render_mode(TextRenderMode::LcdSubpixel)
                .with_subpixel_order(TextSubpixelOrder::Rgb)
                .with_coverage_policy(TextRenderCoveragePolicy::TwoCoverageMinusCoverageSq),
        };
        let layer = SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(9),
            Rect::new(1.0, 2.0, 30.0, 12.0),
            Scene::new(),
        ));

        assert!(matches!(text, SceneCommand::DrawText(_)));
        assert!(matches!(shaped_text, SceneCommand::DrawShapedText(_)));
        assert!(matches!(
            shaped_window,
            SceneCommand::DrawShapedTextWindow(_)
        ));
        assert!(matches!(image, SceneCommand::DrawImage { .. }));
        assert!(matches!(shader, SceneCommand::DrawShaderRect { .. }));
        assert!(matches!(stroke, SceneCommand::StrokeRect { .. }));
        assert!(matches!(path_fill, SceneCommand::FillPath { .. }));
        assert!(matches!(clip_path, SceneCommand::PushClipPath { .. }));
        assert!(matches!(transform, SceneCommand::PushTransform { .. }));
        assert!(matches!(
            text_policy,
            SceneCommand::PushTextRenderPolicy { .. }
        ));
        assert!(matches!(layer, SceneCommand::Layer(_)));
    }

    #[test]
    fn scene_frame_can_share_font_registry_snapshots() {
        let mut registry = FontRegistry::new();
        registry.insert(
            FontHandle::new(9),
            RegisteredFont::from_bytes(vec![1, 2, 3]),
        );

        let mut frame = SceneFrame::new(WindowId::new(4), sui_core::Size::new(32.0, 24.0));
        frame.font_registry = Arc::new(registry);

        assert_eq!(frame.font_registry.len(), 1);
        assert!(frame.font_registry.contains(FontHandle::new(9)));
        assert!(frame.layer_updates.is_empty());
    }

    #[test]
    fn scene_frame_can_share_image_registry_snapshots() {
        let mut registry = ImageRegistry::new();
        registry.insert(
            ImageHandle::new(5),
            RegisteredImage::from_rgba8(1, 1, vec![255, 128, 64, 255]).unwrap(),
        );

        let mut frame = SceneFrame::new(WindowId::new(8), sui_core::Size::new(48.0, 32.0));
        frame.image_registry = Arc::new(registry);

        assert_eq!(frame.image_registry.len(), 1);
        assert!(frame.image_registry.contains(ImageHandle::new(5)));
        assert!(frame.layer_updates.is_empty());

        let descriptor = SceneLayerDescriptor::new(
            SceneLayerId::new(12),
            WidgetId::new(4),
            Rect::new(2.0, 3.0, 40.0, 20.0),
        )
        .with_content_bounds(Rect::new(0.0, 0.0, 80.0, 32.0))
        .with_paint_bounds(Rect::new(2.0, 3.0, 40.0, 20.0))
        .with_composition_mode(LayerCompositionMode::Scroll);
        let update = SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Transform, descriptor)
            .with_damage(Rect::new(1.0, 2.0, 42.0, 24.0));

        assert_eq!(update.layer_id.get(), 12);
        assert_eq!(update.owner, WidgetId::new(4));
        assert_eq!(update.kind, SceneLayerUpdateKind::Transform);
        assert_eq!(update.damage, Some(Rect::new(1.0, 2.0, 42.0, 24.0)));
    }

    #[test]
    fn image_registry_tracks_external_dimensions_and_one_backing_per_handle() {
        let handle = ImageHandle::new(15);
        let mut registry = ImageRegistry::new();
        registry.insert_external(handle, RegisteredExternalImage::new(640, 360).unwrap());

        assert!(registry.contains(handle));
        assert_eq!(registry.dimensions(handle), Some((640, 360)));
        assert!(registry.get(handle).is_none());
        assert!(registry.get_external(handle).is_some());

        registry.insert(
            handle,
            RegisteredImage::from_rgba8(1, 1, vec![1, 2, 3, 255]).unwrap(),
        );
        assert_eq!(registry.dimensions(handle), Some((1, 1)));
        assert!(registry.get(handle).is_some());
        assert!(registry.get_external(handle).is_none());
    }

    #[test]
    fn scene_layer_descriptor_defaults_to_identity_layer_properties() {
        let descriptor = SceneLayerDescriptor::new(
            SceneLayerId::new(19),
            WidgetId::new(7),
            Rect::new(10.0, 12.0, 48.0, 24.0),
        );

        assert_eq!(descriptor.properties, LayerProperties::default());
        assert_eq!(descriptor.properties.opacity, 1.0);
        assert_eq!(descriptor.properties.translation, Vector::ZERO);
        assert_eq!(descriptor.presented_bounds(), descriptor.bounds);
        assert_eq!(descriptor.presented_paint_bounds(), descriptor.paint_bounds);
    }

    #[test]
    fn scene_layer_update_preserves_dynamic_layer_properties() {
        let descriptor = SceneLayerDescriptor::new(
            SceneLayerId::new(27),
            WidgetId::new(11),
            Rect::new(4.0, 6.0, 32.0, 18.0),
        )
        .with_content_bounds(Rect::new(4.0, 6.0, 32.0, 18.0))
        .with_paint_bounds(Rect::new(2.0, 4.0, 36.0, 22.0))
        .with_properties(
            LayerProperties::default()
                .with_opacity(0.35)
                .with_translation(Vector::new(14.0, -3.0)),
        );
        let update =
            SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Effect, descriptor.clone());

        assert_eq!(update.properties.opacity, 0.35);
        assert_eq!(update.properties.translation, Vector::new(14.0, -3.0));
        assert_eq!(
            descriptor.presented_paint_bounds(),
            Rect::new(16.0, 1.0, 36.0, 22.0)
        );
    }

    #[test]
    fn registered_image_validates_pixel_buffer_length() {
        let error = RegisteredImage::from_rgba8(2, 2, vec![0, 1, 2]).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("image data length 3 does not match")
        );
    }

    #[test]
    fn registered_image_rasterizes_svg_at_natural_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2" viewBox="0 0 4 2"><rect width="4" height="2" fill="#336699"/></svg>"##;

        let image = RegisteredImage::from_svg(svg).unwrap();

        assert_eq!(image.width(), 4);
        assert_eq!(image.height(), 2);
        assert_eq!(image.format(), RegisteredImageFormat::Rgba8);
        assert_eq!(image.bytes().len(), 4 * 2 * 4);
        assert_eq!(&image.bytes()[0..4], &[0x33, 0x66, 0x99, 0xff]);
        assert!(image.is_svg());
        assert_eq!(image.svg_bytes(), Some(svg.as_slice()));

        let larger = image
            .rasterize_svg_at_size(12, 6)
            .unwrap()
            .expect("retained SVG should rerasterize");
        assert_eq!((larger.width(), larger.height()), (12, 6));
        assert!(!larger.is_svg());
    }

    #[test]
    fn registered_image_rasterizes_svg_at_requested_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><circle cx="2" cy="2" r="2" fill="white"/></svg>"##;

        let image = RegisteredImage::from_svg_at_size(16, 8, svg).unwrap();

        assert_eq!(image.width(), 16);
        assert_eq!(image.height(), 8);
        assert_eq!(image.bytes().len(), 16 * 8 * 4);
        assert!(
            image
                .bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0)
        );
    }

    #[test]
    fn registered_image_rejects_invalid_svg() {
        let error = RegisteredImage::from_svg(b"not svg").unwrap_err();

        assert!(error.to_string().contains("failed to parse SVG image"));
    }

    #[test]
    fn scene_replace_layer_updates_nested_widget_scene() {
        let mut child_scene = Scene::new();
        child_scene.push(SceneCommand::FillRect {
            rect: Rect::new(2.0, 2.0, 6.0, 6.0),
            brush: Brush::Solid(Color::WHITE),
        });

        let mut root = Scene::new();
        root.push(SceneCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            brush: Brush::Solid(Color::BLACK),
        });
        root.push(SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(2),
            Rect::new(1.0, 1.0, 10.0, 10.0),
            child_scene,
        )));

        let mut replacement = Scene::new();
        replacement.push(SceneCommand::FillRect {
            rect: Rect::new(4.0, 4.0, 8.0, 8.0),
            brush: Brush::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)),
        });

        assert!(root.replace_layer(
            WidgetId::new(2),
            SceneLayer::new(
                WidgetId::new(2),
                Rect::new(1.0, 1.0, 10.0, 10.0),
                replacement
            ),
        ));

        let mut command_count = 0usize;
        let mut saw_nested_fill = false;
        root.visit_commands(&mut |command| {
            command_count += 1;
            if let SceneCommand::FillRect { rect, .. } = command
                && *rect == Rect::new(4.0, 4.0, 8.0, 8.0)
            {
                saw_nested_fill = true;
            }
        });

        assert_eq!(command_count, 3);
        assert!(saw_nested_fill);
    }

    #[test]
    fn scene_clones_share_storage_and_detach_all_mutations() {
        let child_id = WidgetId::new(501);
        let mut child = Scene::new();
        child.push(SceneCommand::FillRect {
            rect: Rect::new(2.0, 3.0, 10.0, 12.0),
            brush: Color::WHITE.into(),
        });
        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::new(
            child_id,
            Rect::new(0.0, 0.0, 20.0, 20.0),
            child,
        )));
        let expected_commands = scene.commands().to_vec();
        let expected_bounds = scene.paint_bounds();
        for mutation in 0..7 {
            let mut edited = scene.clone();
            assert!(edited.shares_commands_with(&scene));
            match mutation {
                0 => edited.push(SceneCommand::Clear(Color::BLACK)),
                1 => edited.append(scene.clone()),
                2 => edited.append_ref(&scene),
                3 => edited.clear(),
                4 => edited.translate(Vector::new(9.0, 4.0)),
                5 => {
                    assert!(edited.translate_layer(child_id, Vector::new(9.0, 4.0)));
                }
                _ => {
                    edited.visit_layers_mut(&mut |layer| layer.descriptor.properties.opacity = 0.5)
                }
            }
            assert!(!edited.shares_commands_with(&scene));
            assert_eq!(scene.commands(), expected_commands);
            assert_eq!(scene.paint_bounds(), expected_bounds);
            assert_bounds_summary_matches_commands(&edited);
            assert_bounds_summary_matches_commands(&scene);
        }
    }

    #[test]
    fn shadows_reach_three_deviations_of_half_their_blur_except_inside() {
        let rect = Rect::new(20.0, 20.0, 40.0, 30.0);
        let bounds = |shadow: ShadowParams| {
            let mut scene = Scene::new();
            scene.push(SceneCommand::FillRoundedRect {
                rect,
                radii: [4.0; 4],
                brush: Brush::Solid(Color::WHITE),
                border: None,
                shadow: Some(shadow),
            });
            scene.content_bounds()
        };
        let black = Color::BLACK;
        // Blur 8 is a deviation of 4: 12 px of reach, plus the spread, moved
        // by the offset.
        let behind = ShadowParams::new(0.0, 6.0, 8.0, 2.0, black);
        assert_eq!(behind.sigma(), 4.0);
        assert_eq!(behind.extent(), 12.0 + 2.0 + 6.0);
        assert_eq!(
            bounds(behind),
            Some(rect.union(rect.inflate(20.0, 20.0).translate(Vector::new(0.0, 6.0))))
        );
        let glow = ShadowParams::glow(8.0, 0.0, black);
        assert_eq!(glow.placement, ShadowPlacement::Outside);
        assert_eq!(bounds(glow), Some(rect.inflate(12.0, 12.0)));
        let inset = ShadowParams::inset(0.0, 6.0, 8.0, 2.0, black);
        assert_eq!(inset.extent(), 0.0);
        assert_eq!(
            bounds(inset),
            Some(rect),
            "an inset shadow stays in its box"
        );
    }

    #[test]
    fn scene_bounds_summary_stays_exact_through_all_mutation_paths() {
        let mut scene = Scene::default();
        assert_eq!(scene.content_bounds(), None);
        assert_eq!(scene.paint_bounds(), None);
        assert_bounds_summary_matches_commands(&scene);

        scene.push(SceneCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 50.0, 50.0),
        });
        scene.push(SceneCommand::PushTransform {
            transform: Transform::translation(10.0, 5.0),
        });
        scene.push(SceneCommand::FillRect {
            rect: Rect::new(30.0, 30.0, 40.0, 40.0),
            brush: Brush::Solid(Color::WHITE),
        });
        assert_eq!(
            scene.content_bounds(),
            Some(Rect::new(40.0, 35.0, 40.0, 40.0))
        );
        assert_eq!(
            scene.paint_bounds(),
            Some(Rect::new(40.0, 35.0, 10.0, 15.0))
        );
        assert_bounds_summary_matches_commands(&scene);

        let mut appended = Scene::new();
        appended.push(SceneCommand::FillRect {
            rect: Rect::new(-8.0, -6.0, 4.0, 3.0),
            brush: Brush::Solid(Color::BLACK),
        });
        appended.push(SceneCommand::PushClip {
            rect: Rect::new(-10.0, -10.0, 20.0, 20.0),
        });
        appended.push(SceneCommand::Clear(Color::BLACK));
        appended.push(SceneCommand::PopClip);
        assert_bounds_summary_matches_commands(&appended);

        // The destination has an open clip and transform, so append must replay the
        // incoming commands against that state rather than just unioning its bounds.
        scene.append(appended);
        scene.push(SceneCommand::PopTransform);
        scene.push(SceneCommand::PopClip);
        assert_bounds_summary_matches_commands(&scene);

        let child_id = WidgetId::new(41);
        let grandchild_id = WidgetId::new(42);
        let mut grandchild_scene = Scene::new();
        grandchild_scene.push(SceneCommand::FillRect {
            rect: Rect::new(4.0, 6.0, 12.0, 8.0),
            brush: Brush::Solid(Color::WHITE),
        });
        let mut child_scene = Scene::new();
        child_scene.push(SceneCommand::Layer(SceneLayer::new(
            grandchild_id,
            Rect::new(4.0, 6.0, 12.0, 8.0),
            grandchild_scene,
        )));
        scene.push(SceneCommand::Layer(SceneLayer::new(
            child_id,
            Rect::new(2.0, 3.0, 24.0, 18.0),
            child_scene,
        )));
        assert_bounds_summary_matches_commands(&scene);

        let mut replacement_scene = Scene::new();
        replacement_scene.push(SceneCommand::FillRect {
            rect: Rect::new(20.0, 22.0, 14.0, 10.0),
            brush: Brush::Solid(Color::BLACK),
        });
        assert!(scene.replace_layer(
            grandchild_id,
            SceneLayer::new(
                grandchild_id,
                Rect::new(20.0, 22.0, 14.0, 10.0),
                replacement_scene,
            ),
        ));
        assert_bounds_summary_matches_commands(&scene);

        assert!(scene.translate_layer(grandchild_id, Vector::new(7.0, -2.0)));
        assert_bounds_summary_matches_commands(&scene);

        let replacement_descriptor = SceneLayerDescriptor::new(
            SceneLayerId::from_widget(grandchild_id),
            grandchild_id,
            Rect::new(27.0, 20.0, 14.0, 10.0),
        )
        .with_content_bounds(Rect::new(25.0, 18.0, 18.0, 14.0))
        .with_paint_bounds(Rect::new(24.0, 17.0, 20.0, 16.0));
        assert!(scene.replace_layer_descriptor(grandchild_id, replacement_descriptor));
        assert_bounds_summary_matches_commands(&scene);

        scene.visit_layers_mut(&mut |layer| {
            layer.descriptor.paint_bounds = layer.descriptor.paint_bounds.inflate(1.0, 2.0);
            Arc::make_mut(&mut layer.scene).push(SceneCommand::Label {
                rect: Rect::new(1.0, 2.0, 3.0, 4.0),
                text: "cache mutation".to_string(),
                color: Color::WHITE,
            });
        });
        assert_bounds_summary_matches_commands(&scene);

        let mut reordered = Scene::new();
        reordered.push(SceneCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        });
        reordered.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            SceneLayerDescriptor::new(
                SceneLayerId::new(91),
                WidgetId::new(91),
                Rect::new(0.0, 0.0, 100.0, 10.0),
            )
            .with_is_stack_surface(true)
            .with_stack_order(1),
            Scene::new(),
        )));
        reordered.push(SceneCommand::PopClip);
        reordered.push(SceneCommand::PushClip {
            rect: Rect::new(50.0, 0.0, 10.0, 10.0),
        });
        reordered.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            SceneLayerDescriptor::new(
                SceneLayerId::new(92),
                WidgetId::new(92),
                Rect::new(50.0, 0.0, 100.0, 10.0),
            )
            .with_is_stack_surface(true)
            .with_stack_order(0),
            Scene::new(),
        )));
        reordered.push(SceneCommand::PopClip);
        assert_eq!(
            reordered.paint_bounds(),
            Some(Rect::new(0.0, 0.0, 60.0, 10.0))
        );
        reordered.reorder_stack_surfaces();
        assert_eq!(
            reordered.paint_bounds(),
            Some(Rect::new(50.0, 0.0, 10.0, 10.0))
        );
        assert_bounds_summary_matches_commands(&reordered);
        scene.append(reordered);
        assert_bounds_summary_matches_commands(&scene);

        scene.translate(Vector::new(-3.0, 9.0));
        assert_bounds_summary_matches_commands(&scene);

        // A balanced scene can be appended by merging summaries without replaying
        // its command stream. The result must still match a complete recomputation.
        let mut balanced = Scene::new();
        balanced.push(SceneCommand::PushTransform {
            transform: Transform::translation(2.0, 4.0),
        });
        balanced.push(SceneCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 5.0, 7.0),
            brush: Brush::Solid(Color::WHITE),
        });
        balanced.push(SceneCommand::PopTransform);
        scene.append(balanced);
        assert_bounds_summary_matches_commands(&scene);

        let clone = scene.clone();
        assert_eq!(scene, clone);
        assert_bounds_summary_matches_commands(&clone);

        scene.clear();
        assert_eq!(scene, Scene::default());
        assert_eq!(scene.content_bounds(), None);
        assert_eq!(scene.paint_bounds(), None);
        assert_bounds_summary_matches_commands(&scene);
    }
}
