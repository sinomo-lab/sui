//! Prepared path geometry used by canvas picking and animation.
use std::sync::Arc;

use sui_core::{Path, PathElement, Point, Rect};
use sui_runtime::HitRegion;

/// An immutable drawing path with a reusable approximation of its outline.
///
/// Prepare the path in object coordinates. Move the object by transforming
/// the pointer into those coordinates, keeping the samples across frames.
/// Clones share the path, samples and cumulative lengths.
#[derive(Clone, Debug)]
pub struct CanvasPath {
    path: Path,
    samples: Arc<[Sample]>,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    point: Point,
    distance: f32,
    start: bool,
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn distance_squared(point: Point, a: Point, b: Point) -> f32 {
    let d = b - a;
    let length = d.x * d.x + d.y * d.y;
    let p = point - a;
    let t = if length > 0. {
        ((d.x * p.x + d.y * p.y) / length).clamp(0., 1.)
    } else {
        0.
    };
    let (x, y) = (p.x - d.x * t, p.y - d.y * t);
    x * x + y * y
}

impl CanvasPath {
    /// Use 48 line segments per quadratic or cubic curve. Straight segments
    /// and closing lines are kept exactly.
    pub fn new(path: Path) -> Self {
        Self::with_curve_steps(path, 48)
    }

    /// Choose the number of segments per curve, clamped to 1 through 1024.
    /// The subdivision happens once. The original path remains available
    /// for rendering at full precision.
    pub fn with_curve_steps(path: Path, curve_steps: usize) -> Self {
        let steps = curve_steps.clamp(1, 1024);
        let capacity = path
            .elements()
            .iter()
            .map(|e| match e {
                PathElement::QuadTo { .. } | PathElement::CubicTo { .. } => steps,
                _ => 1,
            })
            .sum();
        let mut samples = Vec::with_capacity(capacity);
        let mut open = false;
        let mut current = Point::ZERO;
        let mut origin = Point::ZERO;
        let mut distance = 0.;
        for element in path.elements() {
            if let PathElement::MoveTo(point) = *element {
                open = true;
                origin = point;
                current = point;
                samples.push(Sample {
                    point,
                    distance,
                    start: true,
                });
                continue;
            }
            // Match the renderer, which draws only within an open contour.
            if !open {
                continue;
            }
            let from = current;
            let mut line_to = |point: Point| {
                let delta = point - current;
                distance += (delta.x * delta.x + delta.y * delta.y).sqrt();
                samples.push(Sample {
                    point,
                    distance,
                    start: false,
                });
                current = point;
            };
            match *element {
                PathElement::MoveTo(_) => unreachable!(),
                PathElement::LineTo(to) => line_to(to),
                PathElement::Close => {
                    if from != origin {
                        line_to(origin);
                    }
                    open = false;
                }
                PathElement::QuadTo { ctrl, to } => {
                    for i in 1..steps {
                        let t = i as f32 / steps as f32;
                        line_to(lerp(lerp(from, ctrl, t), lerp(ctrl, to, t), t));
                    }
                    line_to(to);
                }
                PathElement::CubicTo { ctrl1, ctrl2, to } => {
                    for i in 1..steps {
                        let t = i as f32 / steps as f32;
                        let u = 1. - t;
                        let (a, b, c, d) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
                        line_to(Point::new(
                            from.x * a + ctrl1.x * b + ctrl2.x * c + to.x * d,
                            from.y * a + ctrl1.y * b + ctrl2.y * c + to.y * d,
                        ));
                    }
                    line_to(to);
                }
            }
        }
        Self {
            path,
            samples: samples.into(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Conservative bounds, including curve control points.
    pub fn bounds(&self) -> Rect {
        self.path.bounds()
    }

    /// Total length, excluding gaps between contours.
    pub fn length(&self) -> f32 {
        self.samples.last().map_or(0., |s| s.distance)
    }

    /// The point at a fraction of the length, clamped to the path ends.
    /// An empty path has no point. At a contour boundary this returns the
    /// end of the preceding contour.
    pub fn point_at(&self, fraction: f32) -> Option<Point> {
        let distance = fraction.clamp(0., 1.) * self.length();
        let index = self.samples.partition_point(|s| s.distance < distance);
        let end = self.samples.get(index)?;
        if index == 0 || distance == end.distance {
            return Some(end.point);
        }
        let start = self.samples[index - 1];
        Some(lerp(
            start.point,
            end.point,
            (distance - start.distance) / (end.distance - start.distance),
        ))
    }

    fn segments(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.samples
            .windows(2)
            .filter(|s| !s[1].start)
            .map(|s| (s[0].point, s[1].point))
    }

    /// Distance to the nearest point on the outline, or infinity when the
    /// path contains no segments.
    pub fn distance_to(&self, point: Point) -> f32 {
        self.segments()
            .map(|(a, b)| distance_squared(point, a, b))
            .fold(f32::INFINITY, f32::min)
            .sqrt()
    }

    /// Test a round stroke of the given radius in path coordinates.
    pub fn hit_test_stroke(&self, point: Point, radius: f32) -> bool {
        if !radius.is_finite()
            || radius < 0.
            || !self.bounds().inflate(radius, radius).contains(point)
        {
            return false;
        }
        let limit = radius * radius;
        self.segments()
            .any(|(a, b)| distance_squared(point, a, b) <= limit)
    }

    /// A widget hit region sharing the prepared outline. A nonpositive
    /// or nonfinite radius gives an empty region.
    pub fn stroke_region(&self, radius: f32) -> HitRegion {
        if !(radius > 0. && radius.is_finite()) {
            return HitRegion::rect(Rect::ZERO);
        }
        let shared = self.clone();
        HitRegion::custom(self.bounds().inflate(radius, radius), move |p| {
            shared.hit_test_stroke(p, radius)
        })
    }

    /// Whether the outline crosses or touches a rectangle, including when
    /// both ends of a segment lie outside it. Gaps between contours count
    /// as empty space.
    pub fn intersects_rect(&self, rect: Rect) -> bool {
        if rect.is_empty() {
            return false;
        }
        self.segments().any(|(a, b)| {
            let mut enter = 0_f32;
            let mut leave = 1_f32;
            for (origin, delta, lo, hi) in [
                (a.x, b.x - a.x, rect.x(), rect.max_x()),
                (a.y, b.y - a.y, rect.y(), rect.max_y()),
            ] {
                if delta == 0. {
                    if origin < lo || origin > hi {
                        return false;
                    }
                } else {
                    let t0 = (lo - origin) / delta;
                    let t1 = (hi - origin) / delta;
                    enter = enter.max(t0.min(t1));
                    leave = leave.min(t0.max(t1));
                    if enter > leave {
                        return false;
                    }
                }
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contours_are_separate_and_close_adds_the_last_edge() {
        let mut path = Path::builder();
        path.move_to(Point::ZERO)
            .line_to(Point::new(3., 0.))
            .line_to(Point::new(3., 4.))
            .close();
        path.line_to(Point::new(15., 0.)); // ignored until the next move
        path.move_to(Point::new(20., 0.))
            .line_to(Point::new(24., 0.));
        let line = CanvasPath::new(path.build());
        assert_eq!(line.length(), 16.);
        assert_eq!(line.point_at(0.75), Some(Point::ZERO));
        assert_eq!(line.point_at(0.875), Some(Point::new(22., 0.)));
        assert!(!line.hit_test_stroke(Point::new(10., 0.), 0.1));
        assert!(line.hit_test_stroke(Point::new(1.5, 2.), 0.01));
        assert!(line.intersects_rect(Rect::new(1.4, 1.9, 0.2, 0.2)));
        assert!(!line.intersects_rect(Rect::new(8., -1., 3., 2.)));
        assert!(line.stroke_region(2.).contains(Point::new(21., 1.9)));
    }
    #[test]
    fn empty_and_zero_length_paths_have_defined_picking_and_sampling() {
        let empty = CanvasPath::new(Path::new());
        assert_eq!(empty.point_at(0.), None);
        assert!(empty.distance_to(Point::ZERO).is_infinite());
        let mut path = Path::builder();
        path.move_to(Point::ZERO).line_to(Point::ZERO);
        let zero = CanvasPath::new(path.build());
        assert_eq!(zero.point_at(1.), Some(Point::ZERO));
        assert_eq!(zero.distance_to(Point::new(3., 4.)), 5.);
        assert!(zero.hit_test_stroke(Point::new(0., 1.), 1.));
        assert!(!zero.hit_test_stroke(Point::ZERO, -1.));
        assert!(!zero.stroke_region(0.).contains(Point::ZERO));
        assert!(!zero.stroke_region(f32::NAN).contains(Point::ZERO));
    }
    #[test]
    fn prepared_curves_share_the_path_and_use_distance_for_motion() {
        let mut path = Path::builder();
        path.move_to(Point::ZERO)
            .quad_to(Point::new(5., 10.), Point::new(10., 0.))
            .cubic_to(
                Point::new(10., 10.),
                Point::new(20., 10.),
                Point::new(20., 0.),
            );
        let original = path.build();
        let line = CanvasPath::new(original.clone());
        assert_eq!(line.path(), &original);
        assert!(line.distance_to(Point::new(5., 5.)) < 0.0001);
        assert!(line.distance_to(Point::new(15., 7.5)) < 0.0001);
        assert_eq!(line.point_at(-1.), Some(Point::ZERO));
        assert_eq!(line.point_at(2.), Some(Point::new(20., 0.)));
        let shared = line.clone();
        assert!(Arc::ptr_eq(&line.samples, &shared.samples));
        assert!(line.hit_test_stroke(shared.point_at(0.54).unwrap(), 0.001));
    }
}
