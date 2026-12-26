//! Rasterize COLR v1 glyphs into the existing sRGB color atlas. These fonts
//! can have a valid glyph ID and advance but an empty base outline. Their
//! actual outlines live in the color paint graph.
use skrifa::{
    GlyphId, MetadataProvider, OutlineGlyphCollection,
    color::{self, Brush, ColorGlyphFormat, ColorPainter, CompositeMode, Extend},
    instance::{LocationRef, Size},
    metrics::BoundingBox,
    outline::{DrawSettings, OutlinePen},
};
use swash::{
    scale::{
        Source,
        image::{Content, Image},
    },
    zeno::{Placement, Vector},
};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, SweepGradient, Transform,
};

use crate::text::{TEXT_ATLAS_HEIGHT, TEXT_ATLAS_WIDTH};
use crate::text_engine::SwashFaceState;

// Palette index 0xffff requests the run foreground. Alpha is applied
// once by the atlas shader, as it is for all color glyphs.
pub(super) fn foreground_rgb(color: sui_core::Color) -> [u8; 3] {
    let c = color.to_linear_srgb();
    [c.red, c.green, c.blue]
        .map(|v| (crate::text_policy::linear_srgb_to_encoded_unit(v) * 255.).round() as u8)
}

pub(super) fn render(
    face: &SwashFaceState<'_>,
    glyph: u16,
    ppem: f32,
    offset: Vector,
    weight: u16,
    color: sui_core::Color,
) -> Option<(Image, Option<[u8; 3]>)> {
    let font = skrifa::FontRef::from_index(face.font_ref.data, face.face_index).ok()?;
    let glyph = font
        .color_glyphs()
        .get_with_format(GlyphId::new(u32::from(glyph)), ColorGlyphFormat::ColrV1)?;
    let coords = font.axes().location([("wght", f32::from(weight))]);
    let location = LocationRef::new(coords.coords());
    let bounds = glyph
        .bounding_box(location, Size::unscaled())
        .or_else(|| font.metrics(Size::unscaled(), location).bounds)?;
    let scale = ppem / face.units_per_em;
    let left = (scale * bounds.x_min + offset.x).floor();
    let top = (scale * bounds.y_max + offset.y).ceil();
    let width = ((scale * bounds.x_max + offset.x).ceil() - left) as u32;
    let height = (top - (scale * bounds.y_min + offset.y).floor()) as u32;
    if width as usize > TEXT_ATLAS_WIDTH || height as usize > TEXT_ATLAS_HEIGHT {
        return None;
    }
    let palettes = font.color_palettes();
    let palette = palettes.get(0)?;
    let mut painter = Painter {
        outlines: font.outline_glyphs(),
        location,
        colors: palette.colors(),
        foreground: foreground_rgb(color),
        uses_foreground: false,
        surface: Pixmap::new(width, height)?,
        transform: Transform::from_row(scale, 0., 0., -scale, offset.x - left, top - offset.y),
        transforms: Vec::new(),
        clips: Vec::new(),
        layers: Vec::new(),
        failed: false,
    };
    glyph.paint(location, &mut painter).ok()?;
    if painter.failed || !painter.surface.pixels().iter().any(|p| p.alpha() != 0) {
        return None;
    }
    // Tiny-skia stores premultiplied bytes. The text shader needs straight
    // sRGB so it can linearize the color before applying coverage.
    let data = painter
        .surface
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    let image = Image {
        source: Source::ColorOutline(0),
        content: Content::Color,
        placement: Placement {
            left: left as i32,
            top: top as i32,
            width,
            height,
        },
        data,
    };
    Some((image, painter.uses_foreground.then_some(painter.foreground)))
}

struct Painter<'a> {
    outlines: OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
    colors: &'a [color::Color],
    foreground: [u8; 3],
    uses_foreground: bool,
    surface: Pixmap,
    transform: Transform,
    transforms: Vec<Transform>,
    clips: Vec<Mask>,
    layers: Vec<Pixmap>,
    failed: bool,
}

impl Painter<'_> {
    fn path(&self, id: GlyphId) -> Option<Path> {
        let mut pen = Pen(PathBuilder::new());
        self.outlines
            .get(id)?
            .draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut pen,
            )
            .ok()?;
        pen.0.finish()
    }

    // Bound temporary full-size layers and masks even for nested paints in
    // untrusted fonts. Skrifa limits graph depth and checks for cycles.
    fn reserve_surface(&mut self) -> bool {
        let pixels = self.surface.width() as usize * self.surface.height() as usize;
        self.failed |= pixels * (self.layers.len() + self.clips.len() + 1)
            > TEXT_ATLAS_WIDTH * TEXT_ATLAS_HEIGHT * 2;
        !self.failed
    }

    fn clip(&mut self, path: Option<Path>) {
        if !self.reserve_surface() {
            return;
        }
        let Some(mut mask) = Mask::new(self.surface.width(), self.surface.height()) else {
            self.failed = true;
            return;
        };
        if let Some(path) = path {
            mask.fill_path(&path, FillRule::Winding, true, self.transform);
            if let Some(parent) = self.clips.last() {
                for (v, &p) in mask.data_mut().iter_mut().zip(parent.data()) {
                    *v = ((u16::from(*v) * u16::from(p) + 127) / 255) as u8;
                }
            }
        }
        self.clips.push(mask);
    }

    fn color(&mut self, index: u16, alpha: f32) -> Color {
        let (r, g, b, a) = if index == u16::MAX {
            self.uses_foreground = true;
            let [r, g, b] = self.foreground;
            (r, g, b, 255)
        } else if let Some(c) = self.colors.get(usize::from(index)) {
            (c.red, c.green, c.blue, c.alpha)
        } else {
            self.failed = true;
            return Color::TRANSPARENT;
        };
        Color::from_rgba8(r, g, b, (f32::from(a) * alpha).round() as u8)
    }

    fn shader(&mut self, brush: Brush<'_>, transform: Transform) -> Option<Shader<'static>> {
        let mut stops = |items: &[color::ColorStop]| {
            items
                .iter()
                .map(|s| GradientStop::new(s.offset, self.color(s.palette_index, s.alpha)))
                .collect()
        };
        let spread = |extend| match extend {
            Extend::Repeat => SpreadMode::Repeat,
            Extend::Reflect => SpreadMode::Reflect,
            _ => SpreadMode::Pad,
        };
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(Shader::SolidColor(self.color(palette_index, alpha))),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => LinearGradient::new(
                Point::from_xy(p0.x, p0.y),
                Point::from_xy(p1.x, p1.y),
                stops(color_stops),
                spread(extend),
                transform,
            ),
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => RadialGradient::new(
                Point::from_xy(c0.x, c0.y),
                r0,
                Point::from_xy(c1.x, c1.y),
                r1,
                stops(color_stops),
                spread(extend),
                transform,
            ),
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => SweepGradient::new(
                Point::from_xy(c0.x, c0.y),
                start_angle,
                end_angle,
                stops(color_stops),
                spread(extend),
                transform,
            ),
        }
    }
}

fn transform(t: color::Transform) -> Transform {
    Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy)
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, t: color::Transform) {
        self.transforms.push(self.transform);
        self.transform = self.transform.pre_concat(transform(t));
    }

    fn pop_transform(&mut self) {
        if let Some(t) = self.transforms.pop() {
            self.transform = t;
        }
    }

    fn push_clip_glyph(&mut self, id: GlyphId) {
        self.clip(self.path(id));
    }

    fn push_clip_box(&mut self, b: BoundingBox) {
        self.clip(Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max).map(PathBuilder::from_rect));
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        if self.failed {
            return;
        }
        if let Some(shader) = self.shader(brush, self.transform) {
            let Some(rect) = Rect::from_xywh(
                0.,
                0.,
                self.surface.width() as f32,
                self.surface.height() as f32,
            ) else {
                return;
            };
            self.surface.fill_rect(
                rect,
                &Paint {
                    shader,
                    ..Paint::default()
                },
                Transform::identity(),
                self.clips.last(),
            );
        }
    }

    fn fill_glyph(
        &mut self,
        id: GlyphId,
        brush_transform: Option<color::Transform>,
        brush: Brush<'_>,
    ) {
        // Most emoji layers have a single fill. Drawing that path directly
        // avoids building a full-size clip mask for each component.
        if self.failed {
            return;
        }
        let Some(path) = self.path(id) else {
            return;
        };
        if let Some(shader) = self.shader(brush, brush_transform.map(transform).unwrap_or_default())
        {
            self.surface.fill_path(
                &path,
                &Paint {
                    shader,
                    ..Paint::default()
                },
                FillRule::Winding,
                self.transform,
                self.clips.last(),
            );
        }
    }

    fn push_layer(&mut self, _mode: CompositeMode) {
        if !self.reserve_surface() {
            return;
        }
        if let Some(layer) = Pixmap::new(self.surface.width(), self.surface.height()) {
            self.layers
                .push(std::mem::replace(&mut self.surface, layer));
        } else {
            self.failed = true;
        }
    }

    fn pop_layer_with_mode(&mut self, mode: CompositeMode) {
        let Some(mut parent) = self.layers.pop() else {
            return;
        };
        let paint = PixmapPaint {
            blend_mode: blend(mode),
            ..PixmapPaint::default()
        };
        parent.draw_pixmap(
            0,
            0,
            self.surface.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
        self.surface = parent;
    }
}

fn blend(mode: CompositeMode) -> BlendMode {
    use CompositeMode::*;
    match mode {
        Clear => BlendMode::Clear,
        Src => BlendMode::Source,
        Dest => BlendMode::Destination,
        DestOver => BlendMode::DestinationOver,
        SrcIn => BlendMode::SourceIn,
        DestIn => BlendMode::DestinationIn,
        SrcOut => BlendMode::SourceOut,
        DestOut => BlendMode::DestinationOut,
        SrcAtop => BlendMode::SourceAtop,
        DestAtop => BlendMode::DestinationAtop,
        Xor => BlendMode::Xor,
        Plus => BlendMode::Plus,
        Screen => BlendMode::Screen,
        Overlay => BlendMode::Overlay,
        Darken => BlendMode::Darken,
        Lighten => BlendMode::Lighten,
        ColorDodge => BlendMode::ColorDodge,
        ColorBurn => BlendMode::ColorBurn,
        HardLight => BlendMode::HardLight,
        SoftLight => BlendMode::SoftLight,
        Difference => BlendMode::Difference,
        Exclusion => BlendMode::Exclusion,
        Multiply => BlendMode::Multiply,
        HslHue => BlendMode::Hue,
        HslSaturation => BlendMode::Saturation,
        HslColor => BlendMode::Color,
        HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

struct Pen(PathBuilder);
impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x: f32, y: f32, x1: f32, y1: f32) {
        self.0.quad_to(x, y, x1, y1);
    }
    fn curve_to(&mut self, x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.0.cubic_to(x, y, x1, y1, x2, y2);
    }
    fn close(&mut self) {
        self.0.close();
    }
}
