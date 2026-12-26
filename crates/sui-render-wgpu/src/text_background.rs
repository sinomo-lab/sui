//! Conservative paint metadata for perceptual text coverage. A known opaque
//! color avoids a GPU copy. A known transparent background keeps the glyph's
//! alpha. None means the shader needs the actual backdrop under the glyph.
#[cfg(test)]
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use sui_core::{Color, Rect, Transform, Vector};
use sui_scene::{Brush, SceneCommand};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TextBackground {
    clear: Option<Color>,
    regions: Arc<Vec<(Rect, Option<Color>)>>,
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.x() <= inner.x()
        && outer.y() <= inner.y()
        && outer.max_x() >= inner.max_x()
        && outer.max_y() >= inner.max_y()
}

/// A strip known to be filled by a rectangular panel path. Between the
/// left and right sides every vertical ray crosses just the two long
/// edges. A cubic lies within the convex hull of its control points, so
/// include those too. A different path or a narrow shape falls back to a
/// destination sample.
fn panel_interior(path: &sui_core::Path) -> Option<Rect> {
    use sui_core::PathElement::{Close, CubicTo, LineTo, MoveTo};
    let (left, right, top, bottom) = match path.elements() {
        [MoveTo(a), LineTo(b), LineTo(c), LineTo(d), Close] => {
            (a.x.max(d.x), b.x.min(c.x), a.y.max(b.y), c.y.min(d.y))
        }
        [
            MoveTo(a),
            LineTo(b),
            CubicTo {
                ctrl1: r1,
                ctrl2: r2,
                to: r3,
            },
            LineTo(r4),
            CubicTo {
                ctrl1: r5,
                ctrl2: r6,
                to: c,
            },
            LineTo(d),
            CubicTo {
                ctrl1: l1,
                ctrl2: l2,
                to: l3,
            },
            LineTo(l4),
            CubicTo {
                ctrl1: l5,
                ctrl2: l6,
                to: end,
            },
            Close,
        ] => (
            [a, d, l1, l2, l3, l4, l5, l6, end]
                .into_iter()
                .map(|p| p.x)
                .fold(f32::NEG_INFINITY, f32::max),
            [b, c, r1, r2, r3, r4, r5, r6]
                .into_iter()
                .map(|p| p.x)
                .fold(f32::INFINITY, f32::min),
            a.y.max(b.y),
            c.y.min(d.y),
        ),
        _ => return None,
    };
    (left < right && top < bottom).then(|| Rect::new(left, top, right - left, bottom - top))
}

impl TextBackground {
    /// A single backdrop, possibly unknown, for every position in this packet.
    pub(crate) fn uniform_color(&self) -> Option<Option<Color>> {
        self.regions.is_empty().then_some(self.clear)
    }

    pub(crate) fn color_under(&self, bounds: Rect) -> Option<Color> {
        for (rect, color) in self.regions.iter().rev() {
            if rect.intersection(bounds).is_some() {
                return contains(*rect, bounds).then_some(*color).flatten();
            }
        }
        self.clear
    }

    #[cfg(test)]
    pub(crate) fn fingerprint(&self, hasher: &mut impl Hasher) {
        let mut color = |c: Option<Color>| {
            c.is_some().hash(hasher);
            if let Some(c) = c {
                let c = c.to_linear_srgb();
                for v in [c.red, c.green, c.blue, c.alpha] {
                    v.to_bits().hash(hasher);
                }
            }
        };
        color(self.clear);
        for (_, c) in self.regions.iter() {
            color(*c);
        }
        for (r, _) in self.regions.iter() {
            for v in [r.x(), r.y(), r.width(), r.height()] {
                v.to_bits().hash(hasher);
            }
        }
    }

    /// Keep only what `color_under` can return for rectangles inside
    /// `bounds`. Regions are clipped to `bounds`, regions outside it are
    /// dropped, and a topmost region covering all of `bounds` becomes the
    /// clear color. A packet that moves over a uniform backdrop then keeps an
    /// equal background, so its raster can be reused.
    pub(crate) fn restrict_to(&mut self, bounds: Rect) {
        if let Some(index) = self
            .regions
            .iter()
            .rposition(|(rect, _)| contains(*rect, bounds))
        {
            self.clear = self.regions[index].1;
            self.regions = Arc::new(
                self.regions[index + 1..]
                    .iter()
                    .filter_map(|(rect, color)| Some((rect.intersection(bounds)?, *color)))
                    .collect(),
            );
            return;
        }
        // Avoid copying a shared region list that needs no clipping.
        if self.regions.iter().all(|(rect, _)| contains(bounds, *rect)) {
            return;
        }
        self.regions = Arc::new(
            self.regions
                .iter()
                .filter_map(|(rect, color)| Some((rect.intersection(bounds)?, *color)))
                .collect(),
        );
    }

    /// Whether this is `built` with every region moved by exactly `delta`:
    /// the backdrop moved along with the text drawn over it.
    pub(crate) fn is_moved_from(&self, built: &Self, delta: Vector) -> bool {
        self.clear == built.clear
            && self.regions.len() == built.regions.len()
            && self.regions.iter().zip(built.regions.iter()).all(
                |((now, now_color), (was, was_color))| {
                    now_color == was_color
                        && now.size == was.size
                        && now.origin - was.origin == delta
                },
            )
    }

    pub(crate) fn transform(&mut self, transform: Transform) {
        if transform.xy.abs() > f32::EPSILON || transform.yx.abs() > f32::EPSILON {
            // A rotated bounding box does not establish an opaque rectangle.
            self.regions = Arc::default();
            self.clear = None;
        } else {
            for (rect, _) in Arc::make_mut(&mut self.regions) {
                *rect = transform.transform_rect_bbox(*rect);
            }
        }
    }

    /// Prior layers can cover the parent's solid paint. The actual color
    /// depends on layer contents and opacity, and may change on its own.
    pub(crate) fn occlude(&mut self, bounds: Rect) {
        self.record(bounds, None);
    }

    fn record(&mut self, rect: Rect, color: Option<Color>) {
        if rect.is_empty() {
            return;
        }
        let color = color.and_then(|fg| {
            if fg.alpha >= 1.0 {
                return Some(fg);
            }
            let bg = self.color_under(rect)?.to_linear_srgb();
            if bg.alpha < 1.0 {
                return None;
            }
            let fg = fg.to_linear_srgb();
            let a = fg.alpha.clamp(0.0, 1.0);
            Some(Color::linear_rgba(
                fg.red * a + bg.red * (1.0 - a),
                fg.green * a + bg.green * (1.0 - a),
                fg.blue * a + bg.blue * (1.0 - a),
                1.0,
            ))
        });
        let regions = Arc::make_mut(&mut self.regions);
        regions.retain(|(previous, _)| !contains(rect, *previous));
        // Bound snapshot storage and lookup cost even in large documents.
        if regions.len() == 64 {
            regions.remove(0);
            self.clear = None;
        }
        regions.push((rect, color));
    }

    pub(crate) fn observe(
        &mut self,
        command: &SceneCommand,
        transform: Transform,
        clip: Option<Rect>,
        rectangular_clip: bool,
    ) {
        let solid = |brush: &Brush| match brush {
            Brush::Solid(c) => Some(*c),
            _ => None,
        };
        let (rect, color, interior) = match command {
            SceneCommand::Clear(color) => {
                if let Some(clip) = clip {
                    self.record(clip, rectangular_clip.then_some(*color));
                    return;
                }
                self.clear = Some(*color);
                self.regions = Arc::default();
                return;
            }
            SceneCommand::FillRect { rect, brush } => (*rect, solid(brush), Some(*rect)),
            SceneCommand::FillRoundedRect {
                rect,
                radii,
                brush,
                border,
                ..
            } => {
                let edge = border.map_or(0., |b| b.width.max(0.));
                let radius = radii.iter().copied().fold(edge, f32::max);
                (*rect, solid(brush), Some(rect.inflate(-radius, -edge)))
            }
            SceneCommand::DrawImage { rect, .. }
            | SceneCommand::DrawShaderRect { rect, .. }
            | SceneCommand::DrawCustomShader { rect, .. } => (*rect, None, None),
            SceneCommand::DrawImageQuad { points, .. } => {
                let min_x = points.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
                let min_y = points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                let max_x = points.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
                let max_y = points.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
                (
                    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y),
                    None,
                    None,
                )
            }
            SceneCommand::FillPath { path, brush } => {
                (path.bounds(), solid(brush), panel_interior(path))
            }
            SceneCommand::StrokeRect { rect, stroke, .. } => {
                let half = stroke.width * 0.5;
                (
                    rect.inflate(half, half),
                    None,
                    Some(rect.inflate(-half, -half)),
                )
            }
            SceneCommand::StrokePath { path, stroke, .. } => {
                let half = stroke.width * 0.5;
                (
                    path.bounds().inflate(half, half),
                    None,
                    panel_interior(path).map(|r| r.inflate(-half, -half)),
                )
            }
            _ => return,
        };
        if color.is_some_and(|color| color.alpha <= 0.0) {
            return;
        }
        let clipped = |r: Rect| {
            let r = transform.transform_rect_bbox(r);
            clip.map_or(Some(r), |clip| r.intersection(clip))
        };
        let Some(bounds) = clipped(rect) else {
            return;
        };
        let axis_aligned = rectangular_clip
            && transform.xy.abs() <= f32::EPSILON
            && transform.yx.abs() <= f32::EPSILON;
        let Some(inner) = interior
            .filter(|r| axis_aligned && !r.is_empty())
            .and_then(clipped)
        else {
            self.record(bounds, None);
            return;
        };
        let color = if matches!(
            command,
            SceneCommand::StrokeRect { .. } | SceneCommand::StrokePath { .. }
        ) {
            self.color_under(inner)
        } else {
            color
        };
        if bounds != inner {
            self.record(bounds, None);
        }
        self.record(inner, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_reuse_only_the_solid_strip_inside_the_border() {
        use sui_core::Path;
        use sui_scene::StrokeStyle;
        let bounds = Rect::new(10., 20., 120., 28.);
        for path in [Path::rect(bounds), Path::rounded_rect(bounds, 14.)] {
            let mut background = TextBackground::default();
            let mut observe =
                |command| background.observe(&command, Transform::IDENTITY, None, true);
            observe(SceneCommand::Clear(Color::WHITE));
            observe(SceneCommand::FillPath {
                path: path.clone(),
                brush: Color::BLACK.into(),
            });
            observe(SceneCommand::StrokePath {
                path,
                brush: Color::WHITE.into(),
                stroke: StrokeStyle::new(2.),
            });
            assert_eq!(
                background.color_under(Rect::new(30., 24., 80., 20.)),
                Some(Color::BLACK)
            );
            assert_eq!(background.color_under(Rect::new(60., 19., 6., 4.)), None);
            assert_eq!(background.color_under(Rect::new(11., 18., 2., 8.)), None);
            assert_eq!(
                background.color_under(Rect::new(2., 10., 6., 6.)),
                Some(Color::WHITE)
            );
        }
        assert!(panel_interior(&Path::circle(sui_core::Point::ZERO, 40.)).is_none());
    }

    #[test]
    fn restricting_to_a_covered_area_keeps_the_same_colors() {
        let mut background = TextBackground::default();
        background.observe(
            &SceneCommand::Clear(Color::WHITE),
            Transform::IDENTITY,
            None,
            true,
        );
        for (rect, color) in [
            (Rect::new(0.0, 0.0, 400.0, 4000.0), Color::BLACK),
            (Rect::new(500.0, 0.0, 40.0, 40.0), Color::WHITE),
        ] {
            background.observe(
                &SceneCommand::FillRect {
                    rect,
                    brush: color.into(),
                },
                Transform::IDENTITY,
                None,
                true,
            );
        }
        let bounds = Rect::new(10.0, 100.0, 300.0, 200.0);
        let query = Rect::new(20.0, 120.0, 30.0, 10.0);
        let expected = background.color_under(query);

        let mut near = background.clone();
        near.restrict_to(bounds);
        let mut moved = background.clone();
        moved.transform(Transform::translation(0.0, -48.0));
        moved.restrict_to(bounds);

        assert_eq!(near.color_under(query), expected);
        assert_eq!(near, moved);
    }

    #[test]
    fn solid_backdrops_do_not_leak_through_unknown_or_clipped_paint() {
        let mut background = TextBackground::default();
        background.observe(
            &SceneCommand::Clear(Color::WHITE),
            Transform::IDENTITY,
            None,
            true,
        );
        let tile = Rect::new(10.0, 10.0, 40.0, 40.0);
        background.observe(
            &SceneCommand::FillRect {
                rect: tile,
                brush: Color::BLACK.into(),
            },
            Transform::IDENTITY,
            Some(Rect::new(10.0, 10.0, 20.0, 40.0)),
            true,
        );
        assert_eq!(
            background.color_under(Rect::new(12.0, 12.0, 4.0, 4.0)),
            Some(Color::BLACK)
        );
        assert_eq!(
            background.color_under(Rect::new(32.0, 12.0, 4.0, 4.0)),
            Some(Color::WHITE)
        );
        assert_eq!(background.color_under(tile), None);
        background.observe(
            &SceneCommand::FillRect {
                rect: tile,
                brush: Color::BLACK.into(),
            },
            Transform::IDENTITY,
            Some(tile),
            false,
        );
        assert_eq!(
            background.color_under(Rect::new(12.0, 12.0, 4.0, 4.0)),
            None
        );
        assert_eq!(
            background.color_under(Rect::new(60.0, 12.0, 4.0, 4.0)),
            Some(Color::WHITE)
        );
    }
}
