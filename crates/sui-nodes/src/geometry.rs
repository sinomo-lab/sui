use sui_core::{Point, Rect, Vector};

use crate::{EdgeKind, EdgePathOptions, Handle, HandleId, HandleKind, HandlePosition, Node};

/// Shared by drawing and the spatial index so culling and hit testing cannot
/// reject a curve whose configured bend extends beyond the default curvature.
pub(crate) fn bezier_control_points(
    source: Point,
    source_side: HandlePosition,
    target: Point,
    target_side: HandlePosition,
    kind: EdgeKind,
    options: EdgePathOptions,
) -> (Point, Point) {
    let delta = target - source;
    let distance = (delta.x * delta.x + delta.y * delta.y).sqrt();
    let curvature = if kind == EdgeKind::SimpleBezier {
        options.curvature * 0.6
    } else {
        options.curvature
    };
    let bend = (distance * curvature.clamp(0.0, 1.5)).clamp(24.0, 240.0);
    let control = |point: Point, side| match side {
        HandlePosition::Left => Point::new(point.x - bend, point.y),
        HandlePosition::Right => Point::new(point.x + bend, point.y),
        HandlePosition::Top => Point::new(point.x, point.y - bend),
        HandlePosition::Bottom => Point::new(point.x, point.y + bend),
    };
    (control(source, source_side), control(target, target_side))
}

pub(crate) fn handle_position_in_bounds(bounds: Rect, handle: &Handle) -> Point {
    match handle.position {
        HandlePosition::Left => {
            Point::new(bounds.x(), bounds.y() + bounds.height() * handle.offset)
        }
        HandlePosition::Right => {
            Point::new(bounds.max_x(), bounds.y() + bounds.height() * handle.offset)
        }
        HandlePosition::Top => Point::new(bounds.x() + bounds.width() * handle.offset, bounds.y()),
        HandlePosition::Bottom => {
            Point::new(bounds.x() + bounds.width() * handle.offset, bounds.max_y())
        }
    }
}

pub(crate) fn endpoint_in_bounds<N>(
    node: &Node<N>,
    bounds: Rect,
    requested: Option<&HandleId>,
    kind: HandleKind,
) -> (Point, HandlePosition) {
    let handle = requested
        .and_then(|id| node.handle_by_id(id, kind))
        .or_else(|| node.first_handle(kind));
    handle.map_or_else(
        || match kind {
            HandleKind::Source => (
                Point::new(bounds.max_x(), bounds.y() + bounds.height() * 0.5),
                HandlePosition::Right,
            ),
            HandleKind::Target => (
                Point::new(bounds.x(), bounds.y() + bounds.height() * 0.5),
                HandlePosition::Left,
            ),
        },
        |handle| (handle_position_in_bounds(bounds, handle), handle.position),
    )
}

pub(crate) fn side_direction(side: HandlePosition) -> Vector {
    match side {
        HandlePosition::Left => Vector::new(-1.0, 0.0),
        HandlePosition::Right => Vector::new(1.0, 0.0),
        HandlePosition::Top => Vector::new(0.0, -1.0),
        HandlePosition::Bottom => Vector::new(0.0, 1.0),
    }
}

pub(crate) fn dot(first: Vector, second: Vector) -> f32 {
    (first.x * second.x) + (first.y * second.y)
}
