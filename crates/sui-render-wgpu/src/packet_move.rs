//! Tells whether what a retained packet draws only moved since the packet
//! was built. Content that scrolls is painted with the same commands at new
//! positions on every frame; a packet built for it can be drawn again at an
//! offset instead of being built again.
//!
//! Every position must have moved by exactly the same whole number of device
//! pixels. Positions that agree only to within rounding can put a glyph or
//! an edge elsewhere on the pixel grid than building the packet again would,
//! and what is drawn would then depend on where the packet was built.

use crate::retained::{
    PacketSnapshot, ResolvedClipPrimitive, ResolvedRasterState, RetainedDirectPacket,
};
use sui_core::{Path, PathElement, Point, Rect, Vector};
use sui_scene::{Brush, SceneCommand};

/// How far ink may reach past the bounds a scene reports for its commands:
/// glyphs overhang their line boxes and edges are feathered.
const INK_MARGIN: f32 = 32.0;

/// The one move every position compared so far has made.
#[derive(Default)]
struct Movement {
    delta: Option<Vector>,
}

impl Movement {
    fn point(&mut self, built: Point, now: Point) -> bool {
        let moved = now - built;
        if !(moved.x.is_finite() && moved.y.is_finite()) {
            return false;
        }
        match self.delta {
            None => {
                self.delta = Some(moved);
                true
            }
            Some(delta) => moved == delta,
        }
    }

    fn rect(&mut self, built: Rect, now: Rect) -> bool {
        built.size == now.size && self.point(built.origin, now.origin)
    }

    fn brush(&mut self, built: &Brush, now: &Brush) -> bool {
        match (built, now) {
            (Brush::Solid(built), Brush::Solid(now)) => built == now,
            (
                Brush::LinearGradient {
                    start: built_start,
                    end: built_end,
                    stops: built_stops,
                },
                Brush::LinearGradient { start, end, stops },
            ) => {
                built_stops == stops
                    && self.point(*built_start, *start)
                    && self.point(*built_end, *end)
            }
            _ => false,
        }
    }

    fn path(&mut self, built: &Path, now: &Path) -> bool {
        let (built, now) = (built.elements(), now.elements());
        built.len() == now.len()
            && built.iter().zip(now).all(|pair| match pair {
                (PathElement::MoveTo(built), PathElement::MoveTo(now))
                | (PathElement::LineTo(built), PathElement::LineTo(now)) => {
                    self.point(*built, *now)
                }
                (
                    PathElement::QuadTo {
                        ctrl: built_ctrl,
                        to: built_to,
                    },
                    PathElement::QuadTo { ctrl, to },
                ) => self.point(*built_ctrl, *ctrl) && self.point(*built_to, *to),
                (
                    PathElement::CubicTo {
                        ctrl1: built_ctrl1,
                        ctrl2: built_ctrl2,
                        to: built_to,
                    },
                    PathElement::CubicTo { ctrl1, ctrl2, to },
                ) => {
                    self.point(*built_ctrl1, *ctrl1)
                        && self.point(*built_ctrl2, *ctrl2)
                        && self.point(*built_to, *to)
                }
                (PathElement::Close, PathElement::Close) => true,
                _ => false,
            })
    }

    /// Whether `now` is `built` moved the way everything else has moved.
    fn command(&mut self, built: &SceneCommand, now: &SceneCommand) -> bool {
        match (built, now) {
            // A clear fills the viewport wherever the content stands, so it
            // counts as a position that stayed: a packet with one is drawn
            // again only where nothing in it moved.
            (SceneCommand::Clear(built), SceneCommand::Clear(now)) => {
                built == now && self.point(Point::ZERO, Point::ZERO)
            }
            (
                SceneCommand::FillRect {
                    rect: built_rect,
                    brush: built_brush,
                },
                SceneCommand::FillRect { rect, brush },
            ) => self.rect(*built_rect, *rect) && self.brush(built_brush, brush),
            (
                SceneCommand::StrokeRect {
                    rect: built_rect,
                    brush: built_brush,
                    stroke: built_stroke,
                },
                SceneCommand::StrokeRect {
                    rect,
                    brush,
                    stroke,
                },
            ) => {
                built_stroke == stroke
                    && self.rect(*built_rect, *rect)
                    && self.brush(built_brush, brush)
            }
            (
                SceneCommand::FillPath {
                    path: built_path,
                    brush: built_brush,
                },
                SceneCommand::FillPath { path, brush },
            ) => self.path(built_path, path) && self.brush(built_brush, brush),
            (
                SceneCommand::StrokePath {
                    path: built_path,
                    brush: built_brush,
                    stroke: built_stroke,
                },
                SceneCommand::StrokePath {
                    path,
                    brush,
                    stroke,
                },
            ) => {
                built_stroke == stroke
                    && self.path(built_path, path)
                    && self.brush(built_brush, brush)
            }
            (SceneCommand::DrawText(built), SceneCommand::DrawText(now)) => {
                built.text == now.text
                    && built.style == now.style
                    && self.rect(built.rect, now.rect)
            }
            (SceneCommand::DrawShapedText(built), SceneCommand::DrawShapedText(now)) => {
                built.layout_handle == now.layout_handle
                    && built.layout_version == now.layout_version
                    && built.bounds == now.bounds
                    && built.color_override == now.color_override
                    && self.point(built.origin, now.origin)
            }
            (
                SceneCommand::DrawShapedTextWindow(built),
                SceneCommand::DrawShapedTextWindow(now),
            ) => {
                built.layout_handle == now.layout_handle
                    && built.layout_version == now.layout_version
                    && built.line_range == now.line_range
                    && built.bounds == now.bounds
                    && built.color_override == now.color_override
                    && self.point(built.origin, now.origin)
            }
            (
                SceneCommand::DrawImage {
                    rect: built_rect,
                    source: built_source,
                },
                SceneCommand::DrawImage { rect, source },
            ) => built_source == source && self.rect(*built_rect, *rect),
            (
                SceneCommand::DrawImageQuad {
                    points: built_points,
                    source: built_source,
                },
                SceneCommand::DrawImageQuad { points, source },
            ) => {
                built_source == source
                    && built_points
                        .iter()
                        .zip(points)
                        .all(|(built, now)| self.point(*built, *now))
            }
            (
                SceneCommand::DrawShaderRect {
                    rect: built_rect,
                    shader: built_shader,
                },
                SceneCommand::DrawShaderRect { rect, shader },
            ) => built_shader == shader && self.rect(*built_rect, *rect),
            (SceneCommand::PushClip { rect: built }, SceneCommand::PushClip { rect: now }) => {
                self.rect(*built, *now)
            }
            (SceneCommand::PopClip, SceneCommand::PopClip)
            | (SceneCommand::PopTextRenderPolicy, SceneCommand::PopTextRenderPolicy) => true,
            (
                SceneCommand::PushTextRenderPolicy { policy: built },
                SceneCommand::PushTextRenderPolicy { policy: now },
            ) => built == now,
            (
                SceneCommand::FillRoundedRect {
                    rect: built_rect,
                    radii: built_radii,
                    brush: built_brush,
                    border: built_border,
                    shadow: built_shadow,
                },
                SceneCommand::FillRoundedRect {
                    rect,
                    radii,
                    brush,
                    border,
                    shadow,
                },
            ) => {
                built_radii == radii
                    && built_border == border
                    && built_shadow == shadow
                    && self.rect(*built_rect, *rect)
                    && self.brush(built_brush, brush)
            }
            (
                SceneCommand::Label {
                    rect: built_rect,
                    text: built_text,
                    color: built_color,
                },
                SceneCommand::Label { rect, text, color },
            ) => built_text == text && built_color == color && self.rect(*built_rect, *rect),
            // A path clip is cut into the stencil where it was built, and
            // what is drawn under a transform moves in that transform's
            // space. Packets with either are built again.
            _ => false,
        }
    }
}

/// Everything about the two states but where their clips and backdrops are.
fn same_state_elsewhere(built: &ResolvedRasterState, now: &ResolvedRasterState) -> bool {
    built.current_transform.is_identity()
        && now.current_transform.is_identity()
        && built.text_raster_transform == now.text_raster_transform
        && built.stencil_rect_clips == now.stencil_rect_clips
        && built.text_lcd_allowed == now.text_lcd_allowed
        && built.transform_stack == now.transform_stack
        && built.text_render_policy == now.text_render_policy
        && built.text_render_policy_stack == now.text_render_policy_stack
        && built.pixel_snap_offset == now.pixel_snap_offset
        && built.transform_node == now.transform_node
        && built.clip_node == now.clip_node
        && built.effect_node == now.effect_node
        && built.clip_stack.len() == now.clip_stack.len()
}

/// Whether `delta` is a whole number of device pixels. Glyphs are rasterized
/// for the part of a pixel they start at, and images are snapped to the pixel
/// grid: only a move by whole pixels keeps both as built.
fn is_whole_pixels(delta: Vector, scale_factor: f32) -> bool {
    let whole = |distance: f32| {
        let pixels = distance * scale_factor;
        pixels.is_finite() && pixels == pixels.round()
    };
    scale_factor.is_finite() && scale_factor > 0.0 && whole(delta.x) && whole(delta.y)
}

/// Whether a span that moves by `moved` along one axis keeps its relation
/// to a clip's span on that axis: wholly inside it before and after, or
/// wholly outside it before and after. A span that does not move keeps it.
fn keeps_clip_relation(ink: (f32, f32), clip: (f32, f32), moved: f32) -> bool {
    if moved == 0.0 {
        return true;
    }
    let inside = |(start, end): (f32, f32)| clip.0 <= start && end <= clip.1;
    let outside = |(start, end): (f32, f32)| end <= clip.0 || clip.1 <= start;
    let after = (ink.0 + moved, ink.1 + moved);
    (inside(ink) && inside(after)) || (outside(ink) && outside(after))
}

/// How far `snapshot` stands from where `packet` was built, when it differs
/// from what the packet was built from by that move alone and the packet's
/// draw ops, moved as far, draw it.
///
/// A clip that stayed in place while the content moved under it, as a
/// scroll view's does, decided which glyphs were built and where draws are
/// cut. The packet is reused only while, along each axis it moved on, that
/// clip leaves it whole, or hides all of it, both where it was built and
/// where it is now. A packet crossing the clip's edge is built again.
pub(crate) fn moved_offset(
    packet: &RetainedDirectPacket,
    snapshot: &PacketSnapshot,
    scale_factor: f32,
) -> Option<Vector> {
    let (built, now) = (&packet.initial_state, &snapshot.initial_state);
    if !same_state_elsewhere(built, now) {
        return None;
    }
    let (built_commands, now_commands) = (packet.scene.commands(), snapshot.scene.commands());
    if built_commands.len() != now_commands.len()
        || packet.scene.text_compositing_overrides() != snapshot.scene.text_compositing_overrides()
    {
        return None;
    }
    let mut movement = Movement::default();
    if !built_commands
        .iter()
        .zip(now_commands)
        .all(|(built, now)| movement.command(built, now))
    {
        return None;
    }
    let delta = movement.delta?;
    if !is_whole_pixels(delta, scale_factor) {
        return None;
    }

    let mut fixed_clip = None::<Rect>;
    for clips in built.clip_stack.iter().zip(&now.clip_stack) {
        match clips {
            (ResolvedClipPrimitive::Rect(built), ResolvedClipPrimitive::Rect(now))
                if built == now =>
            {
                fixed_clip = Some(match fixed_clip {
                    Some(clip) => clip.intersection(*built).unwrap_or(Rect::ZERO),
                    None => *built,
                });
            }
            (ResolvedClipPrimitive::Rect(built), ResolvedClipPrimitive::Rect(now))
                if movement.rect(*built, *now) => {}
            _ => return None,
        }
    }
    if !now
        .text_background
        .is_moved_from(&built.text_background, delta)
    {
        return None;
    }
    if delta != Vector::ZERO
        && let Some(clip) = fixed_clip
        && let Some(bounds) = packet.scene.content_bounds()
    {
        let ink = bounds.inflate(INK_MARGIN, INK_MARGIN);
        if !keeps_clip_relation((ink.x(), ink.max_x()), (clip.x(), clip.max_x()), delta.x)
            || !keeps_clip_relation((ink.y(), ink.max_y()), (clip.y(), clip.max_y()), delta.y)
        {
            return None;
        }
    }
    Some(delta)
}
