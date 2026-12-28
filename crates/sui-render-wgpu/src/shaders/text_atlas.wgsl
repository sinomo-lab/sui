
struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    // xy are glyph UV, z is the optional gradient coordinate.
    @location(1) glyph_coords: vec3<f32>,
    @location(2) @interpolate(flat) metadata: vec4<f32>,
    @location(3) @interpolate(flat) layer: u32,
    @location(4) @interpolate(flat) uv_min: vec2<f32>,
    @location(5) @interpolate(flat) uv_max: vec2<f32>,
    @location(6) @interpolate(flat) atlas_kind: u32,
    @location(7) @interpolate(flat) clip: vec4<f32>,
    @location(8) @interpolate(flat) curve: vec4<f32>,
    // xyz is the linear backdrop. w is its RGB8 value, or a sentinel below.
    @location(9) @interpolate(flat) backdrop: vec4<f32>,
};

@group(1) @binding(0)
var text_atlas_sampler: sampler;

// Single-channel coverage for grayscale glyphs.
@group(1) @binding(1)
var text_atlas_mask: texture_2d_array<f32>;

// RGBA for color glyphs and LCD subpixel masks.
@group(1) @binding(2)
var text_atlas_color: texture_2d_array<f32>;

// Eight rows of 256 A8 samples, four bytes per u32 with the low byte
// first. Keeping this in the atlas bind group avoids color-specific glyphs.
@group(1) @binding(3)
var<uniform> mask_table: array<vec4<u32>, 128>;

// A snapshot of the scene under text that has no single known background.
@group(1) @binding(4)
var text_backdrop: texture_2d<f32>;

fn mask_byte(c: f32, row: u32) -> f32 {
    let i = u32(round(clamp(c, 0.0, 1.0) * 255.0));
    let word = mask_table[row * 16u + (i >> 4u)][(i >> 2u) & 3u];
    return f32((word >> ((i & 3u) * 8u)) & 255u);
}

fn unpack_rgb8(packed: f32) -> vec3<f32> {
    let p = u32(packed);
    return vec3<f32>(vec3<u32>((p >> 16u) & 255u, (p >> 8u) & 255u, p & 255u));
}

const LINEAR_BLEND = -2.0;
const SAMPLE_BACKDROP = -1.0;

fn premul_bytes(rgb: vec3<f32>, opacity: f32) -> vec4<f32> {
    let alpha = round(opacity * 255.0);
    return vec4<f32>(round(rgb * (alpha / 255.0)), alpha);
}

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
    // Undo framebuffer extent rounding about the top-left corner after
    // retained translation, or the atlas will be resampled near the edges.
    let delta = (out.position.xy - vec2<f32>(-1.0, 1.0)) * fragment_translation.text_scale_delta;
    out.position += vec4<f32>(delta, 0.0, 0.0);
    out.clip = translate_clip(clip);
    out.color = color;
    out.glyph_coords = vec3<f32>(local_pos, 0.0);
    let policy = coverage_flags.z & 7u;
    out.metadata = vec4<f32>(
        f32(coverage_flags.x),
        f32(coverage_flags.y),
        f32(policy),
        coverage_parameter,
    );
    // The page fits in one byte. On the sRGB path the upper bits
    // carry the background independently of the mask parameter.
    out.layer = layer & 255u;
    out.backdrop.w = LINEAR_BLEND;
    out.uv_min = uv_min;
    out.uv_max = uv_max;
    out.atlas_kind = coverage_flags.w;
    if policy == 4u {
        let foreground = floor(coverage_parameter / 4096.0) / 4095.0;
        let background = (coverage_parameter % 4096.0) / 4095.0;
        let endpoints = vec2<f32>(foreground, background);
        out.curve = vec4<f32>(endpoints, srgb_to_linear(vec3<f32>(endpoints, 0.0)).xy);
    } else if policy == 7u {
        out.curve.w = f32((coverage_flags.z >> 3u) & 7u);
    }
    if (coverage_flags.z & 64u) != 0u {
        if out.atlas_kind == 2u {
            // text_gradient.rs packs the ramp increments as two SNORM16s.
            let packed = (layer & 0xffff0000u) | coverage_flags.x | (coverage_flags.y << 8u);
            let local = local_pos + delta / vec2<f32>(x_axis.x, y_axis.y);
            out.glyph_coords.z = color.z + dot(local, unpack2x16snorm(packed));
            out.metadata = vec4<f32>(0.0, 0.0, f32(policy), 0.0);
            out.backdrop = vec4<f32>(srgb_to_linear(unpack_rgb8(color.x) / 255.0), 0.0);
            out.curve = vec4<f32>(srgb_to_linear(unpack_rgb8(color.y) / 255.0), out.curve.w);
            out.color = premul_bytes(unpack_rgb8(coverage_parameter), color.a);
        } else if (coverage_flags.z & 128u) != 0u {
            // Keep the original ink until we know if this pixel is SDR.
            out.backdrop.w = SAMPLE_BACKDROP;
        } else {
            let packed = f32(layer >> 8u);
            out.backdrop = vec4<f32>(srgb_to_linear(unpack_rgb8(packed) / 255.0), packed);
            if coverage_flags.y == 0u {
                out.color = premul_bytes(round(linear_to_srgb(color.rgb) * 255.0), color.a);
            }
        }
    }
    return out;
}

fn srgb_to_linear(color: vec3<f32>) -> vec3<f32> {
    let low = color / 12.92;
    let high = pow((color + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, color <= vec3<f32>(0.04045));
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let c = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(
        1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055,
        c * 12.92,
        c <= vec3<f32>(0.0031308));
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
        let row = u32(round(curve.x * 255.0)) >> 5u;
        let a = mask_byte(c, row) / 255.0;
        let delta = curve.z - curve.w;
        if a <= 0.0 || a >= 1.0 || abs(delta) < 1e-4 { return a; }
        let value = srgb_to_linear(vec3<f32>(mix(curve.y, curve.x, a))).x;
        return clamp((value - curve.w) / delta, 0.0, 1.0);
    }
    if policy == 7.0 {
        return mask_byte(c, u32(curve.w)) / 255.0;
    }
    return c;
}

// Reproduce A8 coverage over an opaque SDR color in encoded sRGB,
// including the byte rounding of premultiplied source-over. SUI blends in
// linear light, so a scalar adjustment to alpha alone cannot reproduce RGB.
fn grayscale_over_color(input: VsOut, coverage: f32) -> vec4<f32> {
    if coverage <= 0.0 { return vec4<f32>(0.0); }
    var ink = input.color;
    var bg = input.backdrop.xyz;
    var paper: vec3<f32>;
    if input.atlas_kind == 2u {
        bg = mix(bg, input.curve.xyz, clamp(input.glyph_coords.z, 0.0, 1.0));
        paper = round(linear_to_srgb(bg) * 255.0);
    } else if input.backdrop.w == SAMPLE_BACKDROP {
        // A transparent binding also covers targets without copy support.
        let coord = vec2<u32>(input.position.xy) % textureDimensions(text_backdrop);
        let pixel = textureLoad(text_backdrop, vec2<i32>(coord), 0);
        if pixel.a < 1.0 || any(pixel.rgb < vec3<f32>(0.0)) || any(pixel.rgb > vec3<f32>(1.0)) {
            return vec4<f32>(ink.rgb, 1.0) * (ink.a * coverage);
        }
        ink = premul_bytes(round(linear_to_srgb(ink.rgb) * 255.0), ink.a);
        bg = pixel.rgb;
        paper = round(linear_to_srgb(bg) * 255.0);
    } else {
        paper = unpack_rgb8(input.backdrop.w);
    }
    let mask = round(coverage * 255.0);
    let src = floor(ink * ((mask + 1.0) / 256.0));
    if src.a == 0.0 { return vec4<f32>(0.0); }
    let encoded = src.rgb + floor(paper * ((256.0 - src.a) / 256.0));
    let blended = srgb_to_linear(encoded / 255.0);
    // Find a common opacity a that keeps the premultiplied source
    // target - bg * (1 - a) in [0,a] for every channel. This works even
    // on single-source devices and keeps transparent texels untouched.
    let change = blended - bg;
    let room = select(bg, vec3<f32>(1.0) - bg, change > vec3<f32>(0.0));
    let needed = abs(change) / max(room, vec3<f32>(1e-7));
    let a = min(max(max(needed.x, needed.y), max(needed.z, src.a / 255.0)), 1.0);
    return vec4<f32>(clamp(change + a * bg, vec3<f32>(0.0), vec3<f32>(a)), a);
}

// Atlas bounds are integer texels. Recover them from packed UNORM16 values
// before interpolation, so packing error cannot blur pixel-aligned text.
// Keep bilinear filtering for transforms, but exclude neighbouring glyphs.
fn glyph_atlas_uv(in: VsOut, atlas_size: vec2<f32>) -> vec2<f32> {
    let texel_min = round(in.uv_min * atlas_size);
    let texel_max = round(in.uv_max * atlas_size);
    let extent = texel_max - texel_min;
    let local = clamp(in.glyph_coords.xy * extent,
        vec2<f32>(0.5), extent - vec2<f32>(0.5));
    return (texel_min + round(local * 256.0) / 256.0) / atlas_size;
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
