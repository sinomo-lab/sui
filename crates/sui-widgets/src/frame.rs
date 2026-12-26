//! Bordered boxes drawn on the physical pixel grid. A border lies inside its
//! box, as in CSS, and the box's edges are moved to whole physical pixels,
//! so a one-pixel border covers one row of pixels instead of blending across
//! two at half strength.

use crate::ControlMetrics;
use sui_core::{Color, DpiInfo, Path, Rect};
use sui_runtime::PaintCtx;
use sui_scene::StrokeStyle;

/// A length given in physical pixels, such as a theme's border or focus ring
/// width, in logical pixels.
pub(crate) fn physical_pixels(ctx: &PaintCtx, value: f32) -> f32 {
    physical_pixels_at(ctx.dpi(), value)
}

/// [`physical_pixels`] at `dpi`, for layout and events that must agree with
/// what paint draws.
pub(crate) fn physical_pixels_at(dpi: DpiInfo, value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    dpi.physical_pixels_to_logical(value)
}

// Rebuilding controls with fresh IDs still produces the same snapped
// geometry. Look up both immutable outlines together. Only fixed-size
// rounded rectangles enter this UI-thread cache (at most 4096 paths).
fn rounded_paths(rect: Rect, radius: f32, width: f32) -> (Path, Option<Path>) {
    type Outlines = lru::LruCache<[u32; 6], (Path, Option<Path>)>;
    thread_local! {
        static OUTLINES: std::cell::RefCell<Outlines> =
            std::cell::RefCell::new(lru::LruCache::unbounded());
    }
    let key = [
        rect.x(),
        rect.y(),
        rect.width(),
        rect.height(),
        radius,
        width,
    ]
    .map(f32::to_bits);
    OUTLINES.with(|outlines| {
        let mut outlines = outlines.borrow_mut();
        if let Some(paths) = outlines.get(&key) {
            return paths.clone();
        }
        if outlines.len() >= 2048 {
            outlines.pop_lru();
        }
        let stroke = (radius > 0.0 && width > 0.0).then(|| {
            let half = width * 0.5;
            Path::rounded_rect(rect.inflate(-half, -half), radius - half)
        });
        let paths = (Path::rounded_rect(rect, radius), stroke);
        outlines.put(key, paths.clone());
        paths
    })
}

fn rounded_path(rect: Rect, radius: f32) -> Path {
    rounded_paths(rect, radius, 0.0).0
}

/// Draws a border along the inside of the rounded `rect`, both snapped to
/// physical pixels. `width` is in logical pixels and is rounded to whole
/// physical ones.
pub(crate) fn stroke_border(ctx: &mut PaintCtx, rect: Rect, radius: f32, width: f32, color: Color) {
    let width = ctx.snap_width_to_pixels(width);
    if width <= 0.0 {
        return;
    }
    let rect = ctx.snap_rect_to_pixels(rect);
    if radius <= 0.0 {
        // The renderer draws a rectangle's border inside it.
        ctx.stroke_rect(rect, color, StrokeStyle::new(width));
        return;
    }
    let half = width * 0.5;
    ctx.stroke(
        rounded_path(rect.inflate(-half, -half), radius - half),
        color,
        StrokeStyle::new(width),
    );
}

/// Fills a rounded box and draws its border inside it, both on whole physical
/// pixels. `border_width` is in logical pixels and is rounded to whole
/// physical ones.
pub(crate) fn draw_control_shape(
    ctx: &mut PaintCtx,
    bounds: Rect,
    radius: f32,
    border_width: f32,
    background: Color,
    border: Color,
) {
    let bounds = ctx.snap_rect_to_pixels(bounds);
    let width = ctx.snap_width_to_pixels(border_width);
    let (fill, stroke) = rounded_paths(bounds, radius, width);
    ctx.fill(fill, background);
    if let Some(path) = stroke {
        ctx.stroke(path, border, StrokeStyle::new(width));
    } else if width > 0.0 {
        ctx.stroke_rect(bounds, border, StrokeStyle::new(width));
    }
}

/// Draws the theme's focus ring around the rounded box `bounds`, outset and
/// as wide as `metrics` give in physical pixels, with the box snapped to
/// physical pixels so the ring lines up with its border.
pub(crate) fn draw_focus_ring(
    ctx: &mut PaintCtx,
    bounds: Rect,
    radius: f32,
    metrics: ControlMetrics,
    color: Color,
) {
    let outset = physical_pixels(ctx, metrics.focus_ring_outset);
    let width = ctx.snap_width_to_pixels(physical_pixels(ctx, metrics.focus_ring_width));
    // Align the outside of the ring. An odd-width stroke needs its
    // centerline halfway between adjacent pixel boundaries.
    let outer = outset + width * 0.5;
    stroke_border(
        ctx,
        bounds.inflate(outer, outer),
        radius + outer,
        width,
        color,
    );
}

/// Fills a rounded box, draws its border inside it, and, given a color,
/// the theme's focus ring around it, all on whole physical pixels.
pub(crate) fn draw_control_frame(
    ctx: &mut PaintCtx,
    bounds: Rect,
    radius: f32,
    metrics: ControlMetrics,
    background: Color,
    border: Color,
    focus_ring: Option<Color>,
) {
    draw_control_shape(
        ctx,
        bounds,
        radius,
        physical_pixels(ctx, metrics.border_width),
        background,
        border,
    );
    if let Some(focus_ring) = focus_ring {
        draw_focus_ring(ctx, bounds, radius, metrics, focus_ring);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sui_core::{Event, Result, Size, WindowEvent};
    use sui_layout::Constraints;
    use sui_runtime::{Application, MeasureCtx, RenderOutput, Widget, WindowBuilder};
    use sui_scene::SceneCommand;

    /// A box off the pixel grid at every scale below.
    const BOX: Rect = Rect::new(10.5, 20.3, 40.0, 20.0);

    /// Paints one bordered box with a one-pixel border.
    struct Frame {
        radius: f32,
    }

    impl Widget for Frame {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(100.0, 100.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            let width = physical_pixels(ctx, 1.0);
            draw_control_shape(ctx, BOX, self.radius, width, Color::WHITE, Color::BLACK);
        }
    }

    fn render(radius: f32, scale_factor: f64) -> Result<RenderOutput> {
        render_at(Frame { radius }, scale_factor)
    }

    fn render_at(root: impl Widget + 'static, scale_factor: f64) -> Result<RenderOutput> {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Frame").root(root))
            .build()?;
        let window_id = runtime.window_ids()[0];
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::ScaleFactorChanged {
                scale_factor,
                raw_dpi: None,
                suggested_size: None,
            }),
        )?;
        runtime.render(window_id)
    }

    fn filled(output: &RenderOutput) -> Rect {
        output
            .frame
            .scene
            .commands()
            .iter()
            .find_map(|command| match command {
                SceneCommand::FillPath { path, .. } => Some(path.bounds()),
                _ => None,
            })
            .expect("the box is filled")
    }

    fn edges(rect: Rect) -> [f32; 4] {
        [rect.x(), rect.y(), rect.max_x(), rect.max_y()]
    }

    fn near(left: Rect, right: Rect, tolerance: f32) -> bool {
        edges(left)
            .into_iter()
            .zip(edges(right))
            .all(|(left, right)| (left - right).abs() <= tolerance + 1e-3)
    }

    #[test]
    fn hairlines_and_odd_focus_rings_land_on_device_pixel_edges() -> Result<()> {
        struct Rules;
        impl Widget for Rules {
            fn paint(&self, ctx: &mut PaintCtx) {
                crate::paint_border(ctx, BOX, Color::BLACK);
                let mut metrics = crate::DefaultTheme::default().metrics;
                metrics.focus_ring_width = 1.;
                draw_focus_ring(ctx, BOX, 4., metrics, Color::WHITE);
            }
        }
        for scale in [1., 1.25, 1.5, 2., 2.625] {
            let output = render_at(Rules, f64::from(scale))?;
            let mut count = 0;
            for command in output.frame.scene.commands() {
                let rect = match command {
                    SceneCommand::FillRect { rect, .. } => {
                        assert!((rect.width().min(rect.height()) * scale - 1.).abs() < 1e-4);
                        *rect
                    }
                    SceneCommand::StrokePath { path, stroke, .. } => {
                        assert!((stroke.width * scale - 1.).abs() < 1e-4);
                        path.bounds()
                            .inflate(stroke.width * 0.5, stroke.width * 0.5)
                    }
                    _ => continue,
                };
                count += 1;
                for edge in edges(rect) {
                    assert!(
                        (edge * scale - (edge * scale).round()).abs() < 1e-4,
                        "{rect:?} at {scale}"
                    );
                }
            }
            assert_eq!(count, 5);
        }
        Ok(())
    }

    #[test]
    fn a_box_and_its_border_land_on_whole_physical_pixels() -> Result<()> {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let output = render(4.0, f64::from(scale))?;
            let fill = filled(&output);
            assert!(
                edges(fill)
                    .into_iter()
                    .all(|edge| ((edge * scale) - (edge * scale).round()).abs() < 1e-3),
                "{fill:?} is off the pixel grid at {scale}"
            );
            assert!(
                near(fill, BOX, 0.5 / scale),
                "{fill:?} moved more than half a pixel from {BOX:?} at {scale}"
            );
            let (path, stroke) = output
                .frame
                .scene
                .commands()
                .iter()
                .find_map(|command| match command {
                    SceneCommand::StrokePath { path, stroke, .. } => Some((path.bounds(), *stroke)),
                    _ => None,
                })
                .expect("the border is stroked");
            assert!(
                (stroke.width * scale - 1.0).abs() < 1e-3,
                "{stroke:?} at {scale}"
            );
            // Centered on a path half its width inside the box, the border's
            // outer edge is the box's edge.
            let half = stroke.width * 0.5;
            assert!(
                near(path.inflate(half, half), fill, 0.0),
                "{path:?} in {fill:?} at {scale}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_square_box_draws_its_border_as_a_rect_inside_it() -> Result<()> {
        let output = render(0.0, 1.25)?;
        let fill = filled(&output);
        let (rect, stroke) = output
            .frame
            .scene
            .commands()
            .iter()
            .find_map(|command| match command {
                SceneCommand::StrokeRect { rect, stroke, .. } => Some((*rect, *stroke)),
                _ => None,
            })
            .expect("the border is a rect border");
        assert!(near(rect, fill, 0.0), "{rect:?} is not {fill:?}");
        assert!((stroke.width * 1.25 - 1.0).abs() < 1e-3);
        Ok(())
    }
}
