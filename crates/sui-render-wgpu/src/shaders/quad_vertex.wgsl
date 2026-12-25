// A quad has its origin, opposite corner and cross-axis components.
// For axis-aligned rectangles the correction is exactly zero.
fn quad_position(corner: vec2f, origin: vec2f, extent: vec4f) -> vec4f {
    let correction = (corner.yx - corner) * (extent.zw - origin);
    return translate_fragment(vec4f(mix(origin, extent.xy, corner) + correction, 0.0, 1.0));
}
