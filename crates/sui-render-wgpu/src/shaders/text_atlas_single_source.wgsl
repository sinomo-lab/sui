fn fs_shade(in: VsOut) -> vec4<f32> {
    let sampled = sample_glyph(in);
    if in.color.a < 0.0 {
        let opacity = -in.color.a;
        let alpha = sampled.a * opacity;
        // Color/bitmap emoji glyphs carry their own RGB. Linearize the stored sRGB and premultiply.
        return vec4<f32>(srgb_to_linear(sampled.rgb) * alpha, alpha);
    }

    // LCD is disabled before atlas preparation without dual-source blending.
    // Fail closed to grayscale if a subpixel atlas instance still arrives;
    // one alpha cannot attenuate destination RGB independently.
    if in.metadata.y > 0.5 {
        let coverage = apply_text_coverage(
            (sampled.r + sampled.g + sampled.b) / 3.0,
            in.metadata.z,
            in.metadata.w,
            in.curve,
        );
        let alpha = in.color.a * coverage;
        return vec4<f32>(in.color.rgb * alpha, alpha);
    }

    let coverage = apply_text_coverage(sampled.a, in.metadata.z, in.metadata.w, in.curve);
    if in.backdrop.w != LINEAR_BLEND {
        return grayscale_over_color(in, coverage);
    }
    let alpha = in.color.a * coverage;
    return vec4<f32>(in.color.rgb * alpha, alpha);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if !clip_contains(in.position, in.clip) {
        discard;
    }
    return fit_premultiplied(fs_shade(in));
}
