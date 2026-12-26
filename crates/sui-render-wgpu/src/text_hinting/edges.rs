//! Vertical edge placement for the grayscale mask rasterizer.
//!
//! Skia's analytic antialiasing integrates edges between quarter-pixel
//! scanlines. Feeding the original curves straight to Zeno makes small
//! stems and counters noticeably different even with identical hinting.
//! Keep Zeno's area integration, but sample the hinted outline on that grid.
//! See docs/text-system.md for the reference and comparison procedure.

use swash::zeno::{Command, Vector};

fn aligned(mut p: Vector) -> Vector {
    // Screen-space half ties go down, and font coordinates increase upwards.
    p.y = (p.y * 4. - 0.5).ceil() * 0.25;
    p
}

/// Each bisection reduces a quadratic's deviation from its chord by four.
/// Measure curvature in eighths of a pixel, using the larger component
/// plus half the smaller. Bound subdivision even on pathological outlines.
fn segments(deviation: Vector, cubic: bool) -> usize {
    let (x, y) = (deviation.x.abs(), deviation.y.abs());
    let error = ((x.max(y) + x.min(y) * 0.5) * 8.).round() as u32;
    let levels = (u32::BITS - error.leading_zeros()) / 2 + u32::from(cubic);
    1 << levels.clamp(1, 6)
}

/// Sample a monotone section starting at its top. Align the starting
/// point once, then advance relative to it. Reversing a contour must give
/// exactly the same edges in the opposite winding order.
fn section(
    out: &mut Vec<Command>,
    from: Vector,
    to: Vector,
    steps: usize,
    cubic: bool,
    at: impl Fn(f32) -> Vector,
) {
    let reverse = from.y < to.y;
    let (top, bottom) = if reverse { (to, from) } else { (from, to) };
    let start = out.len();
    let mut last = aligned(top);
    let mut raw = top;
    let bias = last.y - top.y;
    let limit = aligned(bottom).y;
    for i in 1..steps {
        let t = if reverse { steps - i } else { i } as f32 / steps as f32;
        let p = at(t);
        let dy = raw.y - p.y;
        let mut next = aligned(Vector::new(p.x, p.y + bias));
        // Long, steep quadratic segments can stop at a pixel row. Move
        // along the segment so the horizontal edge position is preserved.
        if !cubic && dy >= 2. && dy * 64. > (raw.x - p.x).abs() {
            let y = p.y + bias;
            next.y = (y - 0.5).ceil().max(limit).min(last.y);
            next.x += (next.y - y) * (p.x - last.x) / (y - last.y);
        }
        next.y = next.y.max(limit).min(last.y);
        out.push(Command::LineTo(next));
        last = next;
        raw = p;
    }
    if reverse {
        out[start..].reverse();
    }
    out.push(Command::LineTo(aligned(to)));
}

fn quadratic(out: &mut Vec<Command>, a: Vector, b: Vector, c: Vector) {
    let bend = a + c - b * 2.;
    let count = segments(bend * 0.25, false);
    section(out, a, c, count, false, |t| {
        a + (b - a) * (2. * t) + bend * (t * t)
    });
}

fn cubic(out: &mut Vec<Command>, a: Vector, b: Vector, c: Vector, d: Vector) {
    // Leave curves with interior extrema to Zeno, so a loop cannot be
    // flattened into a monotone edge.
    if !(a.y >= b.y && b.y >= c.y && c.y >= d.y || a.y <= b.y && b.y <= c.y && c.y <= d.y) {
        out.push(Command::CurveTo(b, c, aligned(d)));
        return;
    }
    let at = |t: f32| {
        let u = 1. - t;
        a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t)
    };
    let left = at(1. / 3.) - b;
    let right = at(2. / 3.) - c;
    let deviation = Vector::new(
        left.x.abs().max(right.x.abs()),
        left.y.abs().max(right.y.abs()),
    );
    section(out, a, d, segments(deviation, true), true, at);
}

pub(super) fn grayscale_edges<'a>(path: &'a [Command], out: &'a mut Vec<Command>) -> &'a [Command] {
    out.clear();
    let mut prev = Vector::default();
    for &cmd in path {
        // Bound the extra scratch storage for unusually complex outlines.
        if out.len() >= 16_384 {
            return path;
        }
        match cmd {
            Command::MoveTo(p) => {
                out.push(Command::MoveTo(aligned(p)));
                prev = p;
            }
            Command::LineTo(p) => {
                out.push(Command::LineTo(aligned(p)));
                prev = p;
            }
            Command::QuadTo(ctrl, p) => {
                // Split at the vertical extremum before alignment.
                if (ctrl.y - prev.y) * (ctrl.y - p.y) > 0. {
                    let t = (prev.y - ctrl.y) / (prev.y - 2. * ctrl.y + p.y);
                    let left = prev + (ctrl - prev) * t;
                    let right = ctrl + (p - ctrl) * t;
                    let mid = left + (right - left) * t;
                    quadratic(out, prev, left, mid);
                    quadratic(out, mid, right, p);
                } else {
                    quadratic(out, prev, ctrl, p);
                }
                prev = p;
            }
            Command::CurveTo(b, c, p) => {
                cubic(out, prev, b, c, p);
                prev = p;
            }
            Command::Close => out.push(cmd),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_keeps_its_apex_and_fractional_horizontal_endpoints() {
        let a = Vector::new(0.125, 0.1);
        let b = Vector::new(4.125, 4.1);
        let c = Vector::new(8.125, 0.1);
        let path = [Command::MoveTo(a), Command::QuadTo(b, c), Command::Close];
        let mut output = Vec::new();
        let edges = grayscale_edges(&path, &mut output);
        assert_eq!(edges[0], Command::MoveTo(Vector::new(a.x, 0.)));
        assert!(edges.contains(&Command::LineTo(Vector::new(b.x, 2.))));
        assert_eq!(
            edges[edges.len() - 2],
            Command::LineTo(Vector::new(c.x, 0.))
        );
        assert_eq!(edges.last(), Some(&Command::Close));
    }

    #[test]
    fn scanlines_are_identical_for_both_winding_directions() {
        let a = Vector::new(2.125, 20.125);
        let b = Vector::new(1.5, 12.875);
        let c = Vector::new(3.25, -0.125);
        let points = |from, to| {
            let mut edges = Vec::new();
            let path = [Command::MoveTo(from), Command::QuadTo(b, to)];
            grayscale_edges(&path, &mut edges)
                .iter()
                .map(|command| {
                    let (Command::MoveTo(p) | Command::LineTo(p)) = command else {
                        panic!("unexpected curve")
                    };
                    assert_eq!((p.y * 4.).fract(), 0.);
                    *p
                })
                .collect::<Vec<_>>()
        };
        let down = points(a, c);
        assert_eq!(down[0].y, 20.);
        assert_eq!(down.last().unwrap().y, -0.25);
        assert!(down.iter().eq(points(c, a).iter().rev()));
        assert!(down.windows(2).all(|w| w[0].y >= w[1].y));
    }
}
