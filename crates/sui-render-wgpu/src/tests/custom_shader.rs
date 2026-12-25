use super::support::{assert_rgba_pixel_near, rgba_pixel};
use crate::{MemoryTrimLevel, WgpuExternalTextureRegistry, WgpuRenderer};
use std::sync::Arc;
use sui_core::{Color, ImageHandle, Path, Rect, Size, Transform, WidgetId, WindowId};
use sui_scene::{
    ImageSource, RegisteredImage, Scene, SceneCommand, SceneFrame, SceneLayer, Shader,
};

const IDENTITY: &str = "fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }";
const SOLID: &str = "fn shade(uv: vec2f) -> vec4f { return uniforms.ink; }";
const RED: Color = Color::rgba(1., 0., 0., 1.);
const BLUE: Color = Color::rgba(0., 0., 1., 1.);
const GREEN: Color = Color::rgba(0., 1., 0., 1.);

fn frame() -> SceneFrame {
    SceneFrame::new(WindowId::new(17), Size::new(80., 48.))
}
fn solid(rect: Rect, color: Color) -> SceneCommand {
    SceneCommand::FillRect {
        rect,
        brush: color.into(),
    }
}
fn draw(rect: Rect, shader: Shader, input: Option<Scene>) -> SceneCommand {
    SceneCommand::DrawCustomShader {
        rect,
        shader,
        input: input.map(Arc::new),
    }
}
fn layer(rect: Rect, color: Color, shader: Shader) -> SceneCommand {
    draw(
        rect,
        shader,
        Some([solid(rect, color)].into_iter().collect()),
    )
}

#[test]
fn invalid_sources_and_bindings_are_rejected_before_gpu_use() {
    let base = Shader::new(IDENTITY);
    WgpuRenderer::validate_shader(&base).unwrap();
    for shader in [
        Shader::new("bad wgsl"),
        Shader::new("fn shade(uv:vec2f)->vec4f {return fragment_translation.offset;}"),
        Shader::new("fn shade(uv:vec2f)->vec4f {return textureLoad(sui_child,vec2i(0),0);}"),
        Shader::new("fn shade() -> vec4f { return vec4f(0.0); }"),
        Shader::new("fn shade(uv: vec2f) -> f32 { return uv.x; }"),
        Shader::new("var<private> extra: f32; fn shade(uv: vec2f) -> vec4f {return vec4f(extra);}"),
        Shader::new(format!(
            "@group(2) @binding(0) var t: texture_2d<f32>; {IDENTITY}"
        )),
        Shader::new(format!(
            "@compute @workgroup_size(1) fn extra() {{}} {IDENTITY}"
        )),
        Shader::new(SOLID),
        base.clone().uniform("resolution", [0., 0.]),
        base.clone().uniform("x: f32, extra", 0.1),
        base.clone().uniform("nonfinite", f32::NAN),
        base.clone().texture("child", ImageHandle::new(1)),
        base.clone()
            .uniform("test", 0.2)
            .texture("test", ImageHandle::new(1)),
        (0..33).fold(base.clone(), |s, i| s.uniform(format!("v{i}"), 0.0)),
        (0..5).fold(base, |s, i| s.texture(format!("t{i}"), ImageHandle::new(1))),
    ] {
        assert!(
            WgpuRenderer::validate_shader(&shader).is_err(),
            "{shader:?}"
        );
    }
}

#[test]
fn custom_rect_respects_uv_dpi_transform_clip_and_order() {
    let mut renderer = WgpuRenderer::new();
    let mut frame = frame();
    frame.surface_size = Size::new(160., 96.);
    frame.scale_factor = 2.;
    let shader = Shader::new(
        r#"
        fn shade(uv:vec2f)->vec4f {
            if uniforms.size.x != 32. || uniforms.resolution.y != 48. { return vec4f(1.); }
            let right = vec4f(uniforms.right, uniforms.alpha);
            return select(uniforms.left, right, uv.x >= uniforms.cut.x);
        }
        "#,
    )
    .uniform("left", RED)
    .uniform("right", [0., 1., 0.])
    .uniform("alpha", 1.)
    .uniform("cut", [0.5, 0.]);
    frame.scene.extend([
        solid(Rect::new(0., 0., 80., 48.), BLUE),
        SceneCommand::PushClip {
            rect: Rect::new(16., 8., 30., 24.),
        },
        SceneCommand::PushTransform {
            transform: Transform::translation(12., 8.),
        },
        draw(Rect::new(0., 0., 32., 24.), shader, None),
        SceneCommand::PopTransform,
        SceneCommand::PopClip,
        draw(
            Rect::new(33., 11., 4., 4.),
            Shader::new(SOLID).uniform("ink", Color::WHITE),
            None,
        ),
        solid(Rect::new(20., 15., 5., 5.), Color::BLACK),
    ]);
    renderer.render(&frame).unwrap();
    let img = renderer.capture_rgba(frame.window_id).unwrap();
    for (x, y, want) in [
        (27, 25, [0, 0, 255, 255]),
        (54, 25, [255, 0, 0, 255]),
        (57, 25, [0, 255, 0, 255]),
        (70, 25, [255, 255, 255, 255]),
        (45, 35, [0, 0, 0, 255]),
        (89, 20, [0, 0, 255, 255]),
    ] {
        assert_rgba_pixel_near(&img, x, y, want, 1);
    }
    let stats = renderer.last_frame_stats(frame.window_id).unwrap();
    assert_eq!(stats.custom_shader_draws, 2);
    assert_eq!(stats.shader_input_renders, 0);
    assert_eq!(stats.queue_submit_count, 1);
}

#[test]
fn an_outer_clip_limits_output_but_can_sample_the_hidden_half_of_the_child() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let rect = Rect::new(8., 4., 60., 36.);
    let left = Rect::new(8., 4., 30., 36.);
    let right = Rect::new(38., 4., 30., 36.);
    let flip = Shader::new(
        "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(1. - uv.x, uv.y)); }",
    );
    for (color, expected) in [(GREEN, [0, 255, 0, 255]), (RED, [255, 0, 0, 255])] {
        let layer = SceneLayer::new(
            WidgetId::new(42),
            right,
            [solid(right, color)].into_iter().collect(),
        );
        let child = [solid(left, Color::BLACK), SceneCommand::Layer(layer)]
            .into_iter()
            .collect();
        f.scene = [
            solid(Rect::new(0., 0., 80., 48.), BLUE),
            SceneCommand::PushClip { rect: left },
            draw(rect, flip.clone(), Some(child)),
            SceneCommand::PopClip,
        ]
        .into_iter()
        .collect();
        gpu.render(&f).unwrap();
        let image = gpu.capture_rgba(f.window_id).unwrap();
        assert_rgba_pixel_near(&image, 18, 20, expected, 1);
        assert_rgba_pixel_near(&image, 55, 20, [0, 0, 255, 255], 1);
    }
}

#[test]
fn a_hidden_effect_sharing_a_visible_packet_skips_the_input_pass() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let bounds = Rect::new(0., 0., 80., 48.);
    let outside = Rect::new(0., 60., 40., 32.);
    let shader = Shader::new(IDENTITY);
    f.scene.extend([
        solid(bounds, BLUE),
        layer(outside, RED, shader.clone()),
        SceneCommand::PushClip {
            rect: Rect::new(0., 0., 12., 12.),
        },
        layer(Rect::new(20., 20., 20., 20.), RED, shader),
        SceneCommand::PopClip,
    ]);
    gpu.render(&f).unwrap();
    let stats = gpu.last_frame_stats(f.window_id).unwrap();
    assert_eq!(
        (stats.custom_shader_draws, stats.shader_input_renders),
        (0, 0)
    );
    assert_rgba_pixel_near(
        &gpu.capture_rgba(f.window_id).unwrap(),
        25,
        25,
        [0, 0, 255, 255],
        1,
    );
    // The root viewport participates in snapshot reuse.
    f.viewport.height = 100.;
    f.surface_size = f.viewport;
    gpu.render(&f).unwrap();
    assert_eq!(
        gpu.last_frame_stats(f.window_id)
            .unwrap()
            .shader_input_renders,
        1
    );
    assert_rgba_pixel_near(
        &gpu.capture_rgba(f.window_id).unwrap(),
        25,
        75,
        [255, 0, 0, 255],
        1,
    );
}

#[test]
fn subtree_samples_local_pixels_and_reuses_input_when_only_uniform_changes() {
    let mut renderer = WgpuRenderer::new();
    let mut frame = frame();
    let rect = Rect::new(12., 4., 48., 36.);
    let effect = Shader::new(
        "fn shade(uv:vec2f)->vec4f { return sample_child(vec2f(mix(uv.x, 1.0 - uv.x, uniforms.flip), uv.y)); }",
    );
    let mut input: Scene = [solid(rect, RED), solid(Rect::new(36., 4., 24., 36.), GREEN)]
        .into_iter()
        .collect();
    for (step, flip) in [0., 1., 1., 0.].into_iter().enumerate() {
        if step == 2 {
            input.push(solid(Rect::new(36., 4., 24., 36.), BLUE));
        }
        frame.scene = [
            solid(Rect::new(0., 0., 80., 48.), Color::BLACK),
            SceneCommand::PushClipPath {
                path: Path::rounded_rect(rect, 12.),
            },
            draw(
                rect,
                effect.clone().uniform("flip", flip),
                Some(input.clone()),
            ),
            SceneCommand::PopClip,
        ]
        .into_iter()
        .collect();
        renderer.render(&frame).unwrap();
        let img = renderer.capture_rgba(frame.window_id).unwrap();
        let stats = renderer.last_frame_stats(frame.window_id).unwrap();
        assert_eq!(
            stats.shader_input_renders,
            usize::from(step % 2 == 0),
            "step {step}"
        );
        assert_eq!(stats.shader_input_reuses, step % 2, "step {step}");
        assert_eq!(stats.queue_submit_count, 1);
        if step > 0 {
            assert_eq!(stats.pipeline_create_count, 0);
        }
        let (left, right) = if flip == 0. { (23, 52) } else { (52, 23) };
        assert_rgba_pixel_near(&img, left, 20, [255, 0, 0, 255], 1);
        assert_rgba_pixel_near(
            &img,
            right,
            20,
            if step < 2 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            },
            1,
        );
        assert_rgba_pixel_near(&img, 12, 4, [0, 0, 0, 255], 1);
    }
}

#[test]
fn independent_sibling_effects_and_nested_passes_preserve_alpha() {
    let mut renderer = WgpuRenderer::new();
    let mut frame = frame();
    let a = Rect::new(5., 7., 30., 30.);
    let b = Rect::new(42., 7., 30., 30.);
    let shader = Shader::new(IDENTITY);
    let inside = [layer(a, Color::rgba(1., 0., 0., 0.5), shader.clone())]
        .into_iter()
        .collect();
    let mut nested = SceneLayer::new(WidgetId::new(5), a, inside);
    nested.descriptor.properties.opacity = 0.5;
    frame.scene.extend([
        solid(Rect::new(0., 0., 80., 48.), BLUE),
        draw(
            a,
            shader.clone(),
            Some([SceneCommand::Layer(nested)].into_iter().collect()),
        ),
        layer(b, GREEN, shader),
        solid(Rect::new(22., 18., 4., 4.), Color::WHITE),
    ]);
    renderer.render(&frame).unwrap();
    let stats = renderer.last_frame_stats(frame.window_id).unwrap();
    assert_eq!(stats.shader_input_renders, 3);
    assert_eq!(stats.queue_submit_count, 1);
    let img = renderer.capture_rgba(frame.window_id).unwrap();
    assert_rgba_pixel_near(&img, 14, 20, [137, 0, 225, 255], 2);
    assert_rgba_pixel_near(&img, 54, 20, [0, 255, 0, 255], 1);
    assert_rgba_pixel_near(&img, 23, 20, [255; 4], 1);
    assert_eq!(rgba_pixel(&img, 78, 42), [0, 0, 255, 255]);
}

#[test]
fn registered_images_and_external_updates_are_visible_in_shaders() {
    let registry = WgpuExternalTextureRegistry::new();
    let mut renderer = WgpuRenderer::new().with_external_texture_registry(registry.clone());
    let mut frame = frame();
    renderer.render(&frame).unwrap();
    let (a, b) = (ImageHandle::new(41), ImageHandle::new(42));
    let images = Arc::make_mut(&mut frame.image_registry);
    images.insert(
        a,
        RegisteredImage::from_rgba8(1, 1, vec![255, 0, 0, 255]).unwrap(),
    );
    images.insert_external(
        b,
        registry
            .upload_rgba8(b, 1, 1, Arc::from([0, 255, 0, 255]), 1)
            .unwrap(),
    );
    let r = Rect::new(10., 8., 60., 30.);
    let shader = Shader::new(
        "fn shade(uv:vec2f)->vec4f {return select(sample_logo(uv),sample_child(uv),uv.x>0.5);}",
    )
    .texture("logo", a);
    let input = [SceneCommand::DrawImage {
        rect: r,
        source: ImageSource::new(b),
    }]
    .into_iter()
    .collect();
    frame.scene.push(draw(r, shader, Some(input)));
    for i in 0..2 {
        if i == 1 {
            registry
                .upload_rgba8(b, 1, 1, Arc::from([0, 0, 255, 255]), 2)
                .unwrap();
        }
        renderer.render(&frame).unwrap();
        let image = renderer.capture_rgba(frame.window_id).unwrap();
        assert_rgba_pixel_near(&image, 18, 20, [255, 0, 0, 255], 1);
        assert_rgba_pixel_near(
            &image,
            55,
            20,
            if i == 0 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            },
            1,
        );
    }
}

#[test]
fn invalid_shader_or_image_does_not_poison_the_next_frame() {
    let mut renderer = WgpuRenderer::new();
    let mut frame = frame();
    let r = Rect::new(0., 0., 32., 32.);
    for bad in [
        Shader::new("broken"),
        Shader::new(IDENTITY).texture("noise", ImageHandle::new(999)),
    ] {
        frame.scene = [layer(r, RED, bad)].into_iter().collect();
        assert!(renderer.render(&frame).is_err());
    }
    frame.scene = [layer(r, GREEN, Shader::new(IDENTITY))]
        .into_iter()
        .collect();
    renderer.render(&frame).unwrap();
    assert_rgba_pixel_near(
        &renderer.capture_rgba(frame.window_id).unwrap(),
        14,
        14,
        [0, 255, 0, 255],
        1,
    );
    renderer.trim_memory(MemoryTrimLevel::Critical);
    assert!(renderer.custom_shaders.is_none());
    renderer.render(&frame).unwrap();
    assert_eq!(
        renderer
            .last_frame_stats(frame.window_id)
            .unwrap()
            .shader_input_renders,
        1
    );
    let SceneCommand::DrawCustomShader {
        input: Some(input), ..
    } = &frame.scene.commands()[0]
    else {
        unreachable!()
    };
    let retained = Arc::downgrade(input);
    renderer.remove_window(frame.window_id);
    drop(frame);
    assert!(
        retained.upgrade().is_none(),
        "window close retained the child scene"
    );
}

#[test]
fn retained_effect_keeps_transformed_input_in_its_own_space() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let r = Rect::new(24., 8., 32., 32.);
    let input = [
        SceneCommand::PushTransform {
            transform: Transform::scale(2., 2.),
        },
        solid(Rect::new(12., 4., 8., 16.), RED),
        solid(Rect::new(20., 4., 8., 16.), BLUE),
        SceneCommand::PopTransform,
    ]
    .into_iter()
    .collect();
    let scene: Scene = [draw(r, Shader::new(IDENTITY), Some(input))]
        .into_iter()
        .collect();
    f.scene = scene.clone();
    gpu.render(&f).unwrap();
    let direct = gpu.capture_rgba(f.window_id).unwrap();
    assert_rgba_pixel_near(&direct, 27, 16, [255, 0, 0, 255], 1);
    assert_rgba_pixel_near(&direct, 47, 16, [0, 0, 255, 255], 1);
    let mut layer = SceneLayer::new(WidgetId::new(99), r, scene);
    for dx in [0., 8.] {
        layer.descriptor.properties.translation.x = dx;
        f.scene = [SceneCommand::Layer(layer.clone())].into_iter().collect();
        gpu.render(&f).unwrap();
        let img = gpu.capture_rgba(f.window_id).unwrap();
        assert_rgba_pixel_near(&img, 27 + dx as u32, 16, [255, 0, 0, 255], 1);
        assert_rgba_pixel_near(&img, 47 + dx as u32, 16, [0, 0, 255, 255], 1);
        assert_rgba_pixel_near(&img, 23 + dx as u32, 16, [0; 4], 1);
    }
}

#[test]
fn adjacent_procedural_quads_batch_without_aliasing_different_uniforms() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let red = Shader::new(SOLID).uniform("ink", RED);
    let blue = red.clone().uniform("ink", BLUE);
    for i in 0..8 {
        let ink = if i < 6 { red.clone() } else { blue.clone() };
        f.scene
            .push(draw(Rect::new(i as f32 * 10., 0., 10., 40.), ink, None));
    }
    gpu.render(&f).unwrap();
    let stats = gpu.last_frame_stats(f.window_id).unwrap();
    assert_eq!(stats.draw_count, 2);
    let img = gpu.capture_rgba(f.window_id).unwrap();
    assert_rgba_pixel_near(&img, 58, 12, [255, 0, 0, 255], 1);
    assert_rgba_pixel_near(&img, 61, 12, [0, 0, 255, 255], 1);
}

#[test]
fn image_revision_changes_refresh_only_effects_that_sample_it() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let id = ImageHandle::new(51);
    let a = Rect::new(2., 2., 32., 32.);
    let b = Rect::new(42., 2., 32., 32.);
    let input = [SceneCommand::DrawImage {
        rect: a,
        source: ImageSource::new(id),
    }]
    .into_iter()
    .collect();
    f.scene.extend([
        draw(a, Shader::new(IDENTITY), Some(input)),
        layer(b, GREEN, Shader::new(IDENTITY)),
    ]);
    for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        Arc::make_mut(&mut f.image_registry)
            .insert(id, RegisteredImage::from_rgba8(1, 1, color).unwrap());
        gpu.render(&f).unwrap();
        let img = gpu.capture_rgba(f.window_id).unwrap();
        assert_rgba_pixel_near(&img, 12, 12, color, 1);
        assert_rgba_pixel_near(&img, 50, 12, [0, 255, 0, 255], 1);
    }
    let st = gpu.last_frame_stats(f.window_id).unwrap();
    assert_eq!((st.shader_input_renders, st.shader_input_reuses), (1, 1));
}

#[test]
fn oversized_and_deep_inputs_fail_without_invalidating_a_second_window() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let a = Rect::new(4., 5., 30., 22.);
    f.scene.push(layer(a, RED, Shader::new(IDENTITY)));
    gpu.render(&f).unwrap();
    let mut other = frame();
    other.window_id = WindowId::new(81);
    let big = Rect::new(0., 0., 1e7, 100.);
    other.scene.push(layer(big, GREEN, Shader::new(IDENTITY)));
    assert!(
        gpu.render(&other)
            .unwrap_err()
            .to_string()
            .contains("texture limit")
    );
    let mut input = Scene::new();
    for _ in 0..9 {
        input = [draw(a, Shader::new(IDENTITY), Some(input))]
            .into_iter()
            .collect();
    }
    other.scene = input;
    assert!(
        gpu.render(&other)
            .unwrap_err()
            .to_string()
            .contains("nested")
    );
    f.scene = [layer(
        a,
        RED,
        Shader::new("fn shade(uv:vec2f)->vec4f {return sample_child(uv).bgra;}"),
    )]
    .into_iter()
    .collect();
    gpu.render(&f).unwrap();
    assert_eq!(
        gpu.last_frame_stats(f.window_id)
            .unwrap()
            .shader_input_reuses,
        1
    );
    assert_rgba_pixel_near(
        &gpu.capture_rgba(f.window_id).unwrap(),
        14,
        12,
        [0, 0, 255, 255],
        1,
    );
}

#[test]
fn identity_effects_share_the_window_atlas_and_match_unfiltered_text() {
    use sui_text::{TextRun, TextStyle};
    let mut original = frame();
    original.viewport = Size::new(300., 80.);
    original.surface_size = original.viewport;
    let mut filtered = original.clone();
    for (i, text) in ["parent", "first", "second"].iter().enumerate() {
        let rect = Rect::new(i as f32 * 100., 0., 100., 80.);
        let text = SceneCommand::DrawText(TextRun {
            rect: Rect::new(rect.x() + 6., rect.y() + 12., 88., 40.),
            text: text.to_string(),
            style: TextStyle {
                font_size: 19.,
                line_height: 26.,
                ..TextStyle::new(Color::WHITE)
            },
        });
        let scene: Scene = [solid(rect, Color::BLACK), text].into_iter().collect();
        original.scene.append_ref(&scene);
        if i == 0 {
            filtered.scene.append(scene);
        } else {
            filtered
                .scene
                .push(draw(rect, Shader::new(IDENTITY), Some(scene)));
        }
    }
    let mut gpu = WgpuRenderer::new();
    gpu.render(&filtered).unwrap();
    let result = gpu.capture_rgba(filtered.window_id).unwrap();
    let stats = gpu.last_frame_stats(filtered.window_id).unwrap();
    assert_eq!(stats.shader_input_renders, 2);
    assert_eq!(stats.queue_submit_count, 1);
    let epoch = gpu.text_engine.as_ref().unwrap().frame_counter;
    assert_eq!(epoch, 1, "isolated passes advanced the atlas clock");
    gpu.render(&original).unwrap();
    let baseline = gpu.capture_rgba(original.window_id).unwrap();
    super::support::assert_rgba_images_match(&baseline, &result);
    assert_eq!(
        gpu.last_frame_stats(original.window_id)
            .unwrap()
            .text_atlas_miss_count,
        0
    );
}

#[test]
fn changing_pixel_density_resizes_the_source_texture() {
    let mut gpu = WgpuRenderer::new();
    let mut f = frame();
    let r = Rect::new(10., 10., 20., 24.);
    let shader = Shader::new(
        "fn shade(uv:vec2f)->vec4f { return vec4f(uniforms.resolution.x / 40., 0., 0., 1.) * sample_child(uv); }",
    );
    f.scene.push(layer(r, Color::WHITE, shader));
    gpu.render(&f).unwrap();
    assert_rgba_pixel_near(
        &gpu.capture_rgba(f.window_id).unwrap(),
        15,
        15,
        [188, 0, 0, 255],
        2,
    );
    f.scale_factor = 2.;
    f.surface_size = Size::new(160., 96.);
    gpu.render(&f).unwrap();
    assert_rgba_pixel_near(
        &gpu.capture_rgba(f.window_id).unwrap(),
        30,
        30,
        [255, 0, 0, 255],
        1,
    );
    assert_eq!(
        gpu.last_frame_stats(f.window_id)
            .unwrap()
            .shader_input_renders,
        1
    );
}
