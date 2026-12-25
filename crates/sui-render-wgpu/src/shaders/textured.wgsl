@group(1) @binding(0)
var image_sampler: sampler;

@group(1) @binding(1)
var image_texture: texture_2d<f32>;

fn fs_shade(in: VsOut) -> vec4<f32> {
    return textureSample(image_texture, image_sampler, in.tex_coords) * in.color;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if !clip_contains(in.position, in.clip) {
        discard;
    }
    return fit_straight(fs_shade(in));
}
