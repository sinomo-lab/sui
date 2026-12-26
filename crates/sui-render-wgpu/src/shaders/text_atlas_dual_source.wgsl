struct FragmentOutput {
    @location(0) @blend_src(0) foreground: vec4<f32>,
    @location(0) @blend_src(1) alpha: vec4<f32>,
};

fn dual_source(foreground: vec3<f32>, alpha: vec3<f32>) -> FragmentOutput {
    var out: FragmentOutput;
    let source_alpha = max(max(alpha.r, alpha.g), alpha.b);
    out.foreground = vec4<f32>(foreground, source_alpha);
    out.alpha = vec4<f32>(alpha, 1.0);
    return out;
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let c = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(
        1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055,
        c * 12.92,
        c <= vec3<f32>(0.0031308));
}

fn lcd_perceptual_coverage(
    raw: vec3<f32>,
    foreground: vec3<f32>,
    packed_background: f32
) -> vec3<f32> {
    let c = clamp(raw, vec3<f32>(0.0), vec3<f32>(1.0));
    let text = linear_to_srgb(foreground);
    let packed = u32(packed_background);
    let background = vec3<f32>(
        f32((packed >> 16u) & 255u),
        f32((packed >> 8u) & 255u),
        f32(packed & 255u)) / 255.0;
    let guessed_bg = vec3<f32>(1.0) - text;
    let guessed_linear = srgb_to_linear(guessed_bg);
    let a = c + c * (vec3<f32>(1.0)-c) * guessed_linear;
    let delta = text-guessed_bg;
    let near = abs(delta) < vec3<f32>(1.0/256.0);
    let divisor = select(delta,vec3<f32>(1.0),near);
    let encoded_alpha = clamp(
        select(
            (linear_to_srgb(foreground * a + guessed_linear * (vec3<f32>(1.0) - a)) - guessed_bg) / divisor,
            a, near),
        vec3<f32>(0.0), vec3<f32>(1.0));
    let bg_linear = srgb_to_linear(background);
    let blend_delta = foreground-bg_linear;
    let same = abs(blend_delta) < vec3<f32>(1e-4);
    let desired = srgb_to_linear(background+(text-background)*encoded_alpha);
    var coverage = clamp(
        select(
            (desired - bg_linear) / select(blend_delta, vec3<f32>(1.0), same),
            c, same),
        vec3<f32>(0.0), vec3<f32>(1.0));
    coverage = select(coverage,vec3<f32>(0.0),c <= vec3<f32>(0.0));
    return select(coverage,vec3<f32>(1.0),c >= vec3<f32>(1.0));
}

fn fs_shade(in: VsOut) -> FragmentOutput {
    let sampled = sample_glyph(in);
    if in.color.a < 0.0 {
        let opacity = -in.color.a;
        // Color/bitmap emoji glyphs carry their own RGB. Linearize the stored sRGB before
        // premultiplying.
        return dual_source(srgb_to_linear(sampled.rgb), vec3<f32>(sampled.a * opacity));
    }

    if in.metadata.x > 0.5 {
        if in.metadata.z > 4.5 {
            return dual_source(in.color.rgb, lcd_perceptual_coverage(sampled.rgb,in.color.rgb,in.metadata.w)*in.color.a);
        }
        let coverage = vec3<f32>(
            apply_text_coverage(sampled.r, in.metadata.z, in.metadata.w, in.curve),
            apply_text_coverage(sampled.g, in.metadata.z, in.metadata.w, in.curve),
            apply_text_coverage(sampled.b, in.metadata.z, in.metadata.w, in.curve),
        );
        return dual_source(in.color.rgb, coverage * in.color.a);
    }

    if in.metadata.y > 0.5 {
        let coverage = apply_text_coverage(
            (sampled.r + sampled.g + sampled.b) / 3.0,
            in.metadata.z,
            in.metadata.w,
            in.curve,
        );
        return dual_source(in.color.rgb, vec3<f32>(coverage * in.color.a));
    }

    let coverage = apply_text_coverage(sampled.a, in.metadata.z, in.metadata.w, in.curve);
    return dual_source(in.color.rgb, vec3<f32>(coverage * in.color.a));
}

@fragment
fn fs_main(in: VsOut) -> FragmentOutput {
    if !clip_contains(in.position, in.clip) {
        discard;
    }
    var out = fs_shade(in);
    out.foreground = vec4<f32>(fit_to_sdr(out.foreground.rgb, SDR_FIT), out.foreground.a);
    return out;
}
