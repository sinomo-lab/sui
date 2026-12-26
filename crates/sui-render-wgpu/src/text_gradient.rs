//! Keep ordinary two-stop gradients and their labels in one render pass.
//! Work on the final, disposable packet before draw reordering, so the
//! gradient and text already have their inherited transforms and opacity.
//! This does not change the glyph atlas or the cached source instances.

use crate::{
    draw::{DrawOpArena, DrawOpKind},
    gpu::{TextAtlasInstance, Vertex},
    text_engine::SAMPLE_BACKDROP,
    text_policy::pack_background,
};
use sui_core::Color;

// Maps local NDC into the same linear ramp as gradient_rect.wgsl.
struct Ramp {
    origin: [f32; 2],
    scale: [f32; 2],
    local: [f32; 2],
    half: [f32; 2],
    start: [f32; 2],
    projection: [f32; 2],
    stops: [f32; 2],
}

impl Ramp {
    fn new(v: &[Vertex], fb: (u32, u32)) -> Option<Self> {
        // A single unclipped, axis-aligned quad. Multiple gradient
        // bands and the edge of a rounded rect require real pixels.
        let [a, b, c, _, _, d] = v else { return None };
        if a.position[1] != b.position[1]
            || a.position[0] != c.position[0]
            || a.shader_params[2] != 0.
            || a.shader_params2 != [0.; 4]
            || a.shader_params[3] > 1.
        {
            return None;
        }
        let packed = |[r, g, b, a]: [f32; 4]| {
            (a == 1. && [r, g, b].iter().all(|x| (0.0..=1.0).contains(x)))
                .then(|| pack_background(Color::linear_rgba(r, g, b, a)))
        };
        let [x, y, u, v] = a.shader_params3;
        let dx = u - x;
        let dy = v - y;
        let l2 = dx * dx + dy * dy;
        if l2 < 1. || !l2.is_finite() {
            return None;
        }
        let scale: [f32; 2] = std::array::from_fn(|i| {
            (d.tex_coords[i] - a.tex_coords[i]) / (d.position[i] - a.position[i])
        });
        // Exclude the antialiased fringe and any half-pixel adjustment
        // from projecting text into a rounded framebuffer.
        let margin =
            (scale[0].abs() / fb.0 as f32 + scale[1].abs() / fb.1 as f32).max(a.shader_params[3]);
        if !margin.is_finite() {
            return None;
        }
        Some(Self {
            origin: a.position,
            scale,
            local: a.tex_coords,
            // Account for NDC rounding at both ends of the glyph.
            // Otherwise rows with exactly one pixel of clearance can
            // switch in and out of the same batch as they move.
            half: std::array::from_fn(|i| {
                let roundoff = 2. * f32::EPSILON * scale[i].abs();
                a.shader_params[i] - margin + roundoff
            }),
            start: [x, y],
            projection: [dx / l2, dy / l2],
            stops: [packed(a.color)? as f32, packed(a.shader_params4)? as f32],
        })
    }

    fn encode(&self, g: &mut TextAtlasInstance, last_ink: &mut Option<([f32; 3], f32)>) {
        // A gradient needs the parameter slot. Leave parameterized
        // coverage curves on the general destination-sampling path.
        if !matches!(g.coverage_flags[2] & 7, 0 | 3 | 7)
            || g.x_axis[1] != 0.
            || g.y_axis[0] != 0.
            || g.x_axis[0] == 0.
            || g.y_axis[1] == 0.
        {
            return;
        }
        let [x, y]: [f32; 2] = std::array::from_fn(|i| {
            (g.top_left[i] - self.origin[i]) * self.scale[i] + self.local[i]
        });
        let w = g.x_axis[0] * self.scale[0];
        let h = g.y_axis[1] * self.scale[1];
        if x.abs().max((x + w).abs()) > self.half[0] || y.abs().max((y + h).abs()) > self.half[1] {
            return;
        }
        let dx = w * self.projection[0];
        let dy = h * self.projection[1];
        if dx.abs() > 1. || dy.abs() > 1. {
            return;
        }
        // With an opaque SDR gradient, all three colors fit in RGB8.
        // Keep the existing instance stride. The three color fields
        // become the two stops and the gradient coordinate at top left.
        let [red, green, blue, _] = g.color;
        let rgb = [red, green, blue];
        g.coverage_parameter = match *last_ink {
            Some((previous, packed)) if previous == rgb => packed,
            _ => {
                let packed = pack_background(Color::linear_rgba(red, green, blue, 1.)) as f32;
                *last_ink = Some((rgb, packed));
                packed
            }
        };
        g.color[0] = self.stops[0];
        g.color[1] = self.stops[1];
        g.color[2] =
            (x - self.start[0]) * self.projection[0] + (y - self.start[1]) * self.projection[1];
        // Store the two changes across the quad as SNORM16 in the
        // unused LCD flags and high half of the page index.
        let sx = ((dx * 32767.).round() as i16).to_le_bytes();
        g.coverage_flags[0] = sx[0];
        g.coverage_flags[1] = sx[1];
        g.layer |= u32::from((dy * 32767.).round() as i16 as u16) << 16;
        g.coverage_flags[2] &= !SAMPLE_BACKDROP;
        g.coverage_flags[3] = GRADIENT_MASK;
    }
}

// Mask atlas with a gradient backdrop. See text_atlas.wgsl.
const GRADIENT_MASK: u8 = 2;

pub(crate) fn resolve_simple_gradients(draw_ops: &mut DrawOpArena, fb: (u32, u32)) {
    // Compute a ramp only when a glyph actually needs an sRGB backdrop.
    let mut candidate = None;
    let mut ramp: Option<Ramp> = None;
    let mut last_ink = None;
    // Only consecutive text draws can share the known ramp. Any other
    // paint may have changed the destination.
    for op in &draw_ops.draw_ops {
        let span = op.vertices.range();
        let range = span.start as usize..span.end as usize;
        if op.kind == DrawOpKind::TextAtlas {
            if candidate.is_none() && ramp.is_none() {
                continue;
            }
            for g in &mut draw_ops.text_instances[range] {
                if !g.needs_backdrop() {
                    continue;
                }
                if let Some(vertices) = candidate.take() {
                    ramp = Ramp::new(vertices, fb);
                }
                let Some(ramp) = &ramp else { break };
                ramp.encode(g, &mut last_ink);
            }
        } else if op.kind == DrawOpKind::GradientRect
            && op.clip_rect.is_none()
            && draw_ops.clip_states[op.clip_state_index]
                .clip_paths
                .is_empty()
        {
            candidate = Some(&draw_ops.scene_vertices[range]);
            ramp = None;
        } else {
            candidate = None;
            ramp = None;
        }
    }
}
