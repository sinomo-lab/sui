
struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) glyph_coords: vec2<f32>,
    @location(2) @interpolate(flat) metadata: vec4<f32>,
    @location(3) @interpolate(flat) layer: u32,
    @location(4) @interpolate(flat) uv_min: vec2<f32>,
    @location(5) @interpolate(flat) uv_max: vec2<f32>,
    @location(6) @interpolate(flat) atlas_kind: u32,
    @location(7) @interpolate(flat) clip: vec4<f32>,
    @location(8) @interpolate(flat) curve: vec4<f32>,
};

@group(1) @binding(0)
var text_atlas_sampler: sampler;

// Single-channel coverage for grayscale glyphs.
@group(1) @binding(1)
var text_atlas_mask: texture_2d_array<f32>;

// RGBA for color glyphs and LCD subpixel masks.
@group(1) @binding(2)
var text_atlas_color: texture_2d_array<f32>;

@vertex
fn vs_main(
    @location(0) local_pos: vec2<f32>,
    @location(1) top_left: vec2<f32>,
    @location(2) x_axis: vec2<f32>,
    @location(3) y_axis: vec2<f32>,
    @location(4) uv_min: vec2<f32>,
    @location(5) uv_max: vec2<f32>,
    @location(6) color: vec4<f32>,
    @location(7) coverage_flags: vec4<u32>,
    @location(8) coverage_parameter: f32,
    @location(9) layer: u32,
    @location(10) clip: vec4<f32>,
) -> VsOut {
    var out: VsOut;
    out.position = translate_fragment(vec4<f32>(top_left + local_pos.x * x_axis + local_pos.y * y_axis, 0.0, 1.0));
    out.clip = translate_clip(clip);
    out.color = color;
    out.glyph_coords = local_pos;
    // Three bits select the policy. Grayscale perceptual text also
    // carries five bits of size-dependent contrast in the same byte.
    let policy = coverage_flags.z & 7u;
    out.metadata = vec4<f32>(
        f32(coverage_flags.x),
        f32(coverage_flags.y),
        f32(policy),
        coverage_parameter,
    );
    out.layer = layer;
    out.uv_min = uv_min;
    out.uv_max = uv_max;
    out.atlas_kind = coverage_flags.w;
    // Perceptual endpoints are constant across a glyph. Unpack and
    // linearize them here instead of at every covered fragment.
    if policy == 4u {
        // Once the endpoint colors have been unpacked, their parameter
        // slot is free for the contrast strength.
        out.metadata.w = f32(coverage_flags.z >> 3u) / 31.0;
        let foreground = floor(coverage_parameter / 4096.0) / 4095.0;
        let background = (coverage_parameter % 4096.0) / 4095.0;
        let endpoints = srgb_to_linear(vec3<f32>(foreground, background, 0.0));
        out.curve = vec4<f32>(
            pow(foreground, TEXT_PERCEPTUAL_GAMMA),
            pow(background, TEXT_PERCEPTUAL_GAMMA),
            endpoints.xy,
        );
    }
    return out;
}

fn srgb_to_linear(color: vec3<f32>) -> vec3<f32> {
    let low = color / 12.92;
    let high = pow((color + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, color <= vec3<f32>(0.04045));
}

fn apply_text_coverage(coverage: f32, policy: f32, parameter: f32, curve: vec4<f32>) -> f32 {
    let c = clamp(coverage, 0.0, 1.0);
    if policy < 0.5 {
        return c;
    }
    if policy < 1.5 {
        return pow(c, max(parameter, 1e-4));
    }
    if policy < 2.5 {
        let amount = clamp(parameter, 0.0, 1.0);
        return c + (c * (1.0 - c) * amount);
    }
    if policy < 3.5 {
        return (2.0 * c) - (c * c);
    }
    if policy < 4.5 {
        // Skia-style perceptual gamma/contrast for a linear-light target.
        if c <= 0.0 || c >= 1.0 { return c; }
        // Steepen the edge near mid-coverage without clipping thin
        // strokes or filling counters. Endpoints and 1/3 stay fixed.
        let mask = c + parameter * c * (1.0 - c) * (0.75 * c - 0.25);
        let a = mask + mask * (1.0 - mask) * TEXT_PERCEPTUAL_CONTRAST * curve.y;
        let endpoints = curve.zw;
        if abs(endpoints.x - endpoints.y) < 1e-4 { return a; }
        let value = pow(curve.x * a + curve.y * (1.0 - a), 1.0 / TEXT_PERCEPTUAL_GAMMA);
        let linear = srgb_to_linear(vec3<f32>(value)).x;
        return clamp((linear - endpoints.y) / (endpoints.x - endpoints.y), 0.0, 1.0);
    }
    return c;
}

// Atlas bounds are integer texels. Recover them from packed UNORM16 values
// before interpolation, so packing error cannot blur pixel-aligned text.
// Keep bilinear filtering for transforms, but exclude neighbouring glyphs.
fn glyph_atlas_uv(in: VsOut, atlas_size: vec2<f32>) -> vec2<f32> {
    let texel_min = round(in.uv_min * atlas_size);
    let texel_max = round(in.uv_max * atlas_size);
    let texel = clamp(mix(texel_min, texel_max, in.glyph_coords),
        texel_min + vec2<f32>(0.5), texel_max - vec2<f32>(0.5));
    return texel / atlas_size;
}

// Mask glyphs return their coverage in every channel; color and LCD glyphs
// are RGBA. An explicit level (the atlases have no mips) keeps sampling legal
// inside this non-uniform branch.
fn sample_glyph(in: VsOut) -> vec4<f32> {
    if in.atlas_kind == 1u {
        let size = vec2<f32>(textureDimensions(text_atlas_color));
        return textureSampleLevel(text_atlas_color, text_atlas_sampler,
            glyph_atlas_uv(in, size), i32(in.layer), 0.0);
    }
    let size = vec2<f32>(textureDimensions(text_atlas_mask));
    let coverage = textureSampleLevel(text_atlas_mask, text_atlas_sampler,
        glyph_atlas_uv(in, size), i32(in.layer), 0.0).r;
    return vec4<f32>(coverage);
}
