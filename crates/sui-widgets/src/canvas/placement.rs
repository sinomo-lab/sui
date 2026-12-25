//! Object-space placement and screen-space controls for canvas editors.
use super::{CanvasSurface, CanvasZoomBehavior, CanvasZoomContext};
use sui_core::{Point, Rect, Transform, Vector};
use sui_runtime::HitRegion;

/// A grip on the local outline of a canvas object. Directions stay relative
/// to that object when it rotates or reflects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CanvasResizeHandle {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl CanvasResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
    ];
    pub const CORNERS: [Self; 4] = [
        Self::NorthWest,
        Self::NorthEast,
        Self::SouthEast,
        Self::SouthWest,
    ];

    /// Components are -1 on the minimum side, 1 on the maximum side and
    /// zero on the axis that a side grip leaves unchanged.
    pub fn direction(self) -> Vector {
        match self {
            Self::North => Vector::new(0., -1.),
            Self::NorthEast => Vector::new(1., -1.),
            Self::East => Vector::new(1., 0.),
            Self::SouthEast => Vector::new(1., 1.),
            Self::South => Vector::new(0., 1.),
            Self::SouthWest => Vector::new(-1., 1.),
            Self::West => Vector::new(-1., 0.),
            Self::NorthWest => Vector::new(-1., -1.),
        }
    }

    /// The grip center for an axis-aligned rectangle.
    pub fn point(self, bounds: Rect) -> Point {
        let direction = self.direction();
        Point::new(
            bounds.x() + (direction.x + 1.) * 0.5 * bounds.width(),
            bounds.y() + (direction.y + 1.) * 0.5 * bounds.height(),
        )
    }
}

/// A local rectangle, its placement on a canvas and the inverse used for
/// picking. Screen points are logical coordinates in the canvas widget's
/// event space. Use the same transform when painting or arranging children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasPlacement {
    bounds: Rect,
    transform: Transform,
    inverse: Option<Transform>,
    screen: Rect,
}

impl CanvasPlacement {
    pub fn new(local_bounds: Rect, transform: Transform) -> Self {
        Self {
            bounds: local_bounds,
            transform,
            inverse: transform.inverse(),
            screen: transform.transform_rect_bbox(local_bounds),
        }
    }

    pub fn local_bounds(self) -> Rect {
        self.bounds
    }

    pub fn transform(self) -> Transform {
        self.transform
    }

    pub fn inverse(self) -> Option<Transform> {
        self.inverse
    }

    /// Axis-aligned display bounds for culling and accessibility.
    pub fn screen_bounds(self) -> Rect {
        self.screen
    }

    pub fn local_to_screen(self, point: Point) -> Point {
        self.transform.transform_point(point)
    }

    /// Convert a screen point without clipping it. This also works outside
    /// the object during a captured drag. Singular transforms return `None`.
    pub fn screen_to_local(self, point: Point) -> Option<Point> {
        let p = self.inverse?.transform_point(point);
        (p.x.is_finite() && p.y.is_finite()).then_some(p)
    }

    /// Test a shape expressed in local coordinates. The region may extend
    /// past the local bounds, for example to add touch padding.
    pub fn hit_test(self, region: &HitRegion, screen_point: Point) -> bool {
        self.screen_to_local(screen_point)
            .is_some_and(|p| region.contains(p))
    }

    /// Project the local grip center, leaving the choice of screen-space
    /// size and hit slop to the caller.
    pub fn handle_point(self, handle: CanvasResizeHandle) -> Point {
        self.local_to_screen(handle.point(self.bounds))
    }

    pub fn resize_handles(self) -> [(CanvasResizeHandle, Point); 8] {
        CanvasResizeHandle::ALL.map(|handle| (handle, self.handle_point(handle)))
    }
}

impl CanvasSurface {
    /// Place an object whose local coordinates are the canvas's world coordinates.
    pub fn placement(self, canvas_bounds: Rect, world_bounds: Rect) -> CanvasPlacement {
        CanvasPlacement::new(world_bounds, self.transform(canvas_bounds))
    }
}

impl CanvasZoomBehavior {
    /// Resolve one placement for drawing, interaction and accessibility.
    pub fn placement(&self, context: CanvasZoomContext) -> CanvasPlacement {
        CanvasPlacement::new(context.content_bounds, self.transform(context))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_regions_and_grips_follow_rotation_reflection_and_translation() {
        let r = Rect::new(10., 20., 60., 40.);
        let placement = CanvasPlacement::new(r, Transform::new(0., -2., -2., 0., 200., 180.));
        assert_eq!(placement.screen_bounds(), Rect::new(80., 40., 80., 120.));
        assert_eq!(
            placement.handle_point(CanvasResizeHandle::NorthWest),
            Point::new(160., 160.)
        );
        assert_eq!(
            placement.handle_point(CanvasResizeHandle::East),
            Point::new(120., 40.)
        );
        assert!(placement.hit_test(&HitRegion::ellipse(r), Point::new(120., 100.)));
        assert!(!placement.hit_test(&HitRegion::ellipse(r), Point::new(159., 159.)));
        let outside = placement.local_to_screen(Point::new(6., 20.));
        assert!(placement.hit_test(&HitRegion::rect(r.inflate(8., 8.)), outside));
        let collapsed = CanvasPlacement::new(r, Transform::scale(0., 1.));
        assert_eq!(collapsed.screen_to_local(Point::ZERO), None);
        assert!(!collapsed.hit_test(&HitRegion::rect(r), Point::ZERO));
    }
}
