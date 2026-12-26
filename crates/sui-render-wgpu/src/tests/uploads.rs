use crate::output::{ColorManagementMode, OutputStrategy, RequestedToneMappingMode};
use crate::tests::support::assert_rgba_pixel_near;
use crate::{RendererFrameStats, WgpuRenderer};
use sui_core::{Color, Rect, Size, WindowId};
use sui_scene::{SceneCommand, SceneFrame};

fn frame(window: WindowId, color: Color, rect_count: usize) -> SceneFrame {
    let mut frame = SceneFrame::new(window, Size::new(32.0, 32.0));
    frame.scene.push(SceneCommand::Clear(Color::BLACK));
    for index in 0..rect_count {
        let width = 32.0 / rect_count as f32;
        frame.scene.push(SceneCommand::FillRect {
            rect: Rect::new(index as f32 * width, 0.0, width, 32.0),
            brush: color.into(),
        });
    }
    frame
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn background_device_preparation_preserves_output_and_initializes_once() {
    let window = WindowId::new(8961);
    let content = frame(window, Color::WHITE, 8);
    let mut lazy = WgpuRenderer::new();
    lazy.render(&content).unwrap();
    let expected = lazy.capture_rgba(window).unwrap();
    let mut prepared = WgpuRenderer::new();
    let registry = crate::WgpuExternalTextureRegistry::default();
    prepared.set_external_texture_registry(registry.clone());
    prepared.prepare_device();
    prepared.prepare_device();
    assert!(registry.context().is_none());
    prepared.render(&content).unwrap();
    assert!(registry.context().is_some());
    let stats = prepared.last_frame_stats(window).unwrap();
    assert!(stats.device_prepare_time_us > 0);
    assert!(stats.command_finish_time_us <= stats.queue_submit_time_us);
    assert_eq!(
        expected.pixels(),
        prepared.capture_rgba(window).unwrap().pixels()
    );
    prepared.prepare_device();
    prepared.render(&content).unwrap();
    let stats = prepared.last_frame_stats(window).unwrap();
    assert_eq!(stats.device_prepare_time_us, 0);
    assert_eq!(stats.device_prepare_wait_time_us, 0);
    assert!(prepared.device_preparation.is_none());
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn pipeline_preparation_deduplicates_and_respects_target_format() {
    use crate::gpu::PipelineKind;
    use crate::output::SdrFit;
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let shared = renderer.shared.as_mut().unwrap();
    shared.offscreen = false;
    shared.pipelines.clear();
    let hdr = wgpu::TextureFormat::Rgba16Float;
    let sdr = wgpu::TextureFormat::Rgba8UnormSrgb;
    let key = (hdr, PipelineKind::WidgetShader, SdrFit::None, false);
    shared.prepare_pipelines(hdr, &mut renderer.pipeline_workers);
    let job = shared.preparing[&key].clone();
    let clear = shared.preparing[&(hdr, PipelineKind::ClearRect, SdrFit::None, false)].clone();
    shared.prepare_pipelines(hdr, &mut renderer.pipeline_workers);
    assert_eq!(shared.preparing.len(), 3);
    let clear_pipeline = shared.clear_rect_pipeline(hdr);
    assert_eq!(clear.get(), Some(clear_pipeline));
    assert!(std::sync::Arc::ptr_eq(&job, &shared.preparing[&key]));
    let pipeline = shared.widget_shader_pipeline(hdr).clone();
    assert_eq!(job.get(), Some(&pipeline));
    shared.prepare_pipelines(hdr, &mut renderer.pipeline_workers);
    assert_eq!(shared.preparing.len(), 1);
    shared.prepare_pipelines(sdr, &mut renderer.pipeline_workers);
    assert_eq!(shared.preparing.len(), 4);
    assert_ne!(shared.widget_shader_pipeline(sdr), &pipeline);
    assert_eq!(shared.widget_shader_pipeline(hdr), &pipeline);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn dropping_a_renderer_finishes_background_pipeline_work() {
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let shared = renderer.shared.as_mut().unwrap();
    shared.offscreen = false;
    shared.pipelines.clear();
    shared.prepare_pipelines(
        wgpu::TextureFormat::Rgba16Float,
        &mut renderer.pipeline_workers,
    );
    let jobs = shared.preparing.clone();
    assert_eq!(jobs.len(), 3);

    // A host may exit as soon as its first frame is presented, before any
    // of these pipelines are requested by another draw.
    drop(renderer);
    for job in jobs.values() {
        assert!(
            job.get().is_some(),
            "pipeline is still compiling after shutdown"
        );
        assert_eq!(std::sync::Arc::strong_count(job), 1);
    }
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn first_frame_pipelines_are_reused_only_for_the_prepared_variant() {
    use crate::gpu::PipelineKind;
    use crate::output::SdrFit;
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let shared = renderer.shared.as_mut().unwrap();
    shared.offscreen = false;
    shared.pipelines.clear();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    shared.prepare_initial_pipelines(format, &mut renderer.pipeline_workers);
    let jobs = shared.preparing.clone();
    assert_eq!(jobs.len(), 3);
    shared.prepare_initial_pipelines(format, &mut renderer.pipeline_workers);
    shared.sdr_fit = SdrFit::RollOff;
    let other = shared.rounded_rect_pipeline(format).clone();
    assert_eq!(shared.preparing.len(), 3);
    shared.sdr_fit = SdrFit::Clip;
    for kind in [
        PipelineKind::RoundedRect,
        PipelineKind::TextAtlas,
        PipelineKind::AnalyticPath,
    ] {
        let dual = kind == PipelineKind::TextAtlas && shared.dual_source_blending_enabled;
        let job = &jobs[&(format, kind, SdrFit::Clip, dual)];
        let pipeline = shared.pipeline_for(format, kind);
        assert_eq!(job.get(), Some(pipeline));
        assert_ne!(pipeline, &other);
    }
    shared.prepare_initial_pipelines(format, &mut renderer.pipeline_workers);
    assert!(shared.preparing.is_empty());
}

#[test]
fn procedural_grid_matches_clipped_circles_and_repeats_at_far_edge() {
    use sui_core::Vector;
    use sui_scene::WidgetShader;
    let window = WindowId::new(8980);
    let mut renderer = WgpuRenderer::new();
    for scale in [1.0, 1.5, 2.0] {
        let mut grid = SceneFrame::new(window, Size::new(96., 64.));
        grid.surface_size = Size::new(96. * scale, 64. * scale);
        grid.scale_factor = scale;
        grid.scene.push(SceneCommand::Clear(Color::BLACK));
        grid.scene.push(SceneCommand::PushClip {
            rect: Rect::new(12., 4., 68., 58.),
        });
        let mut reference = grid.clone();
        grid.scene.push(SceneCommand::DrawShaderRect {
            rect: Rect::new(0., 0., 96., 64.),
            shader: WidgetShader::DotGrid {
                origin: Vector::new(-3.5, 4.5),
                axis: Vector::new(16., 0.),
                radius: 1.25,
                color: Color::WHITE,
            },
        });
        for y in 0..4 {
            for x in 1..6 {
                reference.scene.push(SceneCommand::FillRoundedRect {
                    rect: Rect::new(x as f32 * 16. - 4.75, y as f32 * 16. + 3.25, 2.5, 2.5),
                    radii: [1.25; 4],
                    brush: Color::WHITE.into(),
                    border: None,
                    shadow: None,
                });
            }
        }
        grid.scene.push(SceneCommand::PopClip);
        reference.scene.push(SceneCommand::PopClip);
        renderer.render(&grid).unwrap();
        let image = renderer.capture_rgba(window).unwrap();
        renderer.render(&reference).unwrap();
        crate::tests::support::assert_rgba_images_match(
            &image,
            &renderer.capture_rgba(window).unwrap(),
        );
    }
}

#[test]
fn partial_image_upload_survives_skipped_revisions_and_old_frames() {
    use sui_core::ImageHandle;
    use sui_scene::{ImageSource, RegisteredImage};
    let mut renderer = WgpuRenderer::new();
    let window = WindowId::new(8981);
    let base = RegisteredImage::from_rgba8(32, 32, vec![0; 32 * 32 * 4])
        .unwrap()
        .without_mipmaps();
    let patch = base
        .with_rgba8_region(6, 4, 5, 7, [255, 0, 0, 255].repeat(35))
        .unwrap();
    let skipped = patch
        .with_rgba8_region(8, 5, 1, 1, vec![0, 255, 0, 255])
        .unwrap();
    let newest = skipped
        .with_rgba8_region(28, 29, 1, 1, vec![0, 0, 255, 255])
        .unwrap();
    let draw = |image: &RegisteredImage| {
        let mut scene = frame(window, Color::BLACK, 1);
        let handle = ImageHandle::new(41);
        std::sync::Arc::make_mut(&mut scene.image_registry).insert(handle, image.clone());
        scene.scene.push(SceneCommand::DrawImage {
            rect: Rect::new(0., 0., 32., 32.),
            source: ImageSource::new(handle),
        });
        scene
    };
    for (image, red, green, blue) in [
        (&base, 0, 0, 0),
        (&patch, 255, 0, 0),
        (&newest, 0, 255, 255),
        (&patch, 255, 0, 0),
    ] {
        renderer.render(&draw(image)).unwrap();
        let capture = renderer.capture_rgba(window).unwrap();
        assert_rgba_pixel_near(&capture, 8, 5, [red, green, 0, 255], 1);
        assert_rgba_pixel_near(&capture, 28, 29, [0, 0, blue, 255], 1);
        assert_rgba_pixel_near(&capture, 5, 5, [0, 0, 0, 255], 1);
    }
}

#[test]
fn optimization_regression_unchanged_vertices_are_not_uploaded_again() {
    let mut renderer = WgpuRenderer::new();
    let window = WindowId::new(8951);
    let content = frame(window, Color::WHITE, 64);
    renderer.render(&content).unwrap();
    assert!(
        renderer
            .last_frame_stats(window)
            .unwrap()
            .uploaded_vertex_bytes
            > 0
    );
    let original = renderer.capture_rgba(window).unwrap();
    renderer.render(&content).unwrap();
    assert_eq!(
        renderer
            .last_frame_stats(window)
            .unwrap()
            .uploaded_vertex_bytes,
        0
    );
    assert!(original.pixels() == renderer.capture_rgba(window).unwrap().pixels());
}

#[test]
fn local_vertex_changes_upload_a_subrange_and_preserve_other_geometry() {
    let window = WindowId::new(8956);
    let mut renderer = WgpuRenderer::new();
    let mut scene = frame(window, Color::WHITE, 8);
    renderer.render(&scene).unwrap();
    let full_bytes = renderer
        .last_frame_stats(window)
        .unwrap()
        .uploaded_vertex_bytes;
    let mut updated = frame(window, Color::WHITE, 8);
    // Rebuild the same geometry with one changed color in the middle.
    updated.scene.clear();
    updated.scene.push(SceneCommand::Clear(Color::BLACK));
    for i in 0..8 {
        updated.scene.push(SceneCommand::FillRect {
            rect: Rect::new(i as f32 * 4.0, 0.0, 4.0, 32.0),
            brush: if i == 4 { Color::BLACK } else { Color::WHITE }.into(),
        });
    }
    renderer.render(&updated).unwrap();
    let changed_bytes = renderer
        .last_frame_stats(window)
        .unwrap()
        .uploaded_vertex_bytes;
    assert!(changed_bytes > 0 && changed_bytes < full_bytes);
    assert_rgba_pixel_near(
        &renderer.capture_rgba(window).unwrap(),
        18,
        16,
        [0, 0, 0, 255],
        1,
    );
    let mut reference = WgpuRenderer::new();
    reference.render(&updated).unwrap();
    crate::tests::support::assert_rgba_images_match(
        &renderer.capture_rgba(window).unwrap(),
        &reference.capture_rgba(window).unwrap(),
    );
    // Growth and shrink must also update bytes beyond the old logical length.
    for count in [2, 64, 8] {
        scene = frame(window, Color::WHITE, count);
        renderer.render(&scene).unwrap();
        reference.render(&scene).unwrap();
        crate::tests::support::assert_rgba_images_match(
            &renderer.capture_rgba(window).unwrap(),
            &reference.capture_rgba(window).unwrap(),
        );
    }
}

#[test]
fn vertex_allocations_are_reused_across_changes_empty_frames_and_growth() {
    // Inspects per-packet buffers, which fragment grouping would merge.
    crate::submission::FRAGMENT_GROUPING_DISABLED.with(|disabled| disabled.set(true));
    let mut renderer = WgpuRenderer::new();
    let window = WindowId::new(8901);
    renderer
        .render(&frame(window, Color::srgba(1.0, 0.0, 0.0, 1.0), 1))
        .unwrap();
    let original = renderer.frame_resources.fragments[&window]
        [&crate::retained::RetainedPacketId {
            container: crate::retained::CompositionContainerId::Root,
            segment_index: 0,
        }]
        .extended
        .buffer
        .clone()
        .unwrap();
    renderer
        .render(&frame(window, Color::srgba(0.0, 1.0, 0.0, 1.0), 1))
        .unwrap();
    assert_eq!(
        renderer.frame_resources.fragments[&window][&crate::retained::RetainedPacketId {
            container: crate::retained::CompositionContainerId::Root,
            segment_index: 0
        }]
            .extended
            .buffer
            .as_ref(),
        Some(&original)
    );
    assert_rgba_pixel_near(
        &renderer.capture_rgba(window).unwrap(),
        16,
        16,
        [0, 255, 0, 255],
        1,
    );

    renderer.render(&frame(window, Color::BLACK, 0)).unwrap();
    renderer.render(&frame(window, Color::WHITE, 1)).unwrap();
    assert_eq!(
        renderer.frame_resources.fragments[&window][&crate::retained::RetainedPacketId {
            container: crate::retained::CompositionContainerId::Root,
            segment_index: 0
        }]
            .extended
            .buffer
            .as_ref(),
        Some(&original)
    );
    renderer.render(&frame(window, Color::WHITE, 32)).unwrap();
    let grown = renderer.frame_resources.fragments[&window][&crate::retained::RetainedPacketId {
        container: crate::retained::CompositionContainerId::Root,
        segment_index: 0,
    }]
        .extended
        .buffer
        .clone()
        .unwrap();
    assert_ne!(original, grown);
    assert!(grown.size() > original.size());
    renderer
        .render(&frame(window, Color::srgba(0.0, 0.0, 1.0, 1.0), 1))
        .unwrap();
    assert_eq!(
        renderer.frame_resources.fragments[&window][&crate::retained::RetainedPacketId {
            container: crate::retained::CompositionContainerId::Root,
            segment_index: 0
        }]
            .extended
            .buffer
            .as_ref(),
        Some(&grown)
    );
    assert_rgba_pixel_near(
        &renderer.capture_rgba(window).unwrap(),
        16,
        16,
        [0, 0, 255, 255],
        1,
    );
}

#[test]
fn separate_draws_select_nonzero_instances_from_the_bound_stream() {
    use crate::draw::PreparedDrawKind;
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let window = WindowId::new(8974);
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let target = renderer
        .ensure_offscreen_target(window, (48, 16), format)
        .unwrap();
    let mut content = SceneFrame::new(window, Size::new(48.0, 16.0));
    for (index, color) in [
        Color::srgba(1.0, 0.0, 0.0, 1.0),
        Color::srgba(0.0, 1.0, 0.0, 1.0),
        Color::srgba(0.0, 0.0, 1.0, 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        content.scene.push(SceneCommand::FillRoundedRect {
            rect: Rect::new(index as f32 * 16.0, 0.0, 16.0, 16.0),
            radii: [2.0; 4],
            brush: color.into(),
            border: None,
            shadow: None,
        });
    }
    let mut prepared = renderer.prepare_scene_submission(&content).unwrap();
    // Split one batch without moving the underlying instances. Every
    // draw after the first must use its own start in the same buffer.
    let draws = &mut prepared.encodable_passes[0].pass.draws;
    let draw = draws.pop().unwrap();
    assert!(matches!(draw.kind, PreparedDrawKind::RoundedRect));
    assert_eq!(draw.vertices.len, 3);
    for i in 0..3 {
        let mut single = draw;
        single.vertices.start += i;
        single.vertices.len = 1;
        draws.push(single);
    }
    renderer
        .submit_prepared_scene(prepared, format, &target)
        .unwrap();
    let pixels = renderer.capture_rgba(window).unwrap();
    assert_rgba_pixel_near(&pixels, 8, 8, [255, 0, 0, 255], 1);
    assert_rgba_pixel_near(&pixels, 24, 8, [0, 255, 0, 255], 1);
    assert_rgba_pixel_near(&pixels, 40, 8, [0, 0, 255, 255], 1);
}

#[test]
fn abandoned_encoder_keeps_staged_copies_for_the_cached_retry() {
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let window = WindowId::new(8971);
    let content = frame(window, Color::srgba(0.0, 1.0, 0.0, 1.0), 4);
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let target = renderer
        .ensure_offscreen_target(window, (32, 32), format)
        .unwrap();

    let mut failed = renderer.prepare_scene_submission(&content).unwrap();
    for batch in &mut failed.encodable_passes {
        batch.solid_buffer = None;
    }
    let staged = renderer.frame_resources.uploads.bytes_written;
    assert!(staged > 0);
    assert!(
        renderer
            .submit_prepared_scene(failed, format, &target)
            .is_err()
    );

    // The CPU shadows already contain the new bytes. There will be no
    // second upload if the original copies were lost with the encoder.
    let retry = renderer.prepare_scene_submission(&content).unwrap();
    assert_eq!(renderer.frame_resources.uploads.bytes_written, staged);
    let stats = renderer
        .submit_prepared_scene(retry, format, &target)
        .unwrap();
    assert_eq!(stats.queue_submit_count, 1);
    assert_rgba_pixel_near(
        &renderer.capture_rgba(window).unwrap(),
        16,
        16,
        [0, 255, 0, 255],
        1,
    );
}

#[test]
fn translation_uploads_follow_slot_contents_and_window_lifetime() {
    use crate::resources::{FRAGMENT_TRANSLATION_SIZE, PreparedFragmentTranslations};
    use sui_core::Vector;
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let first = WindowId::new(8972);
    let second = WindowId::new(8973);
    let zero = Vector::ZERO;
    let a = Vector::new(8.0, 12.0);
    let b = Vector::new(-4.0, 10.0);
    let mut stage = |window, offsets: &[Vector], size| {
        let resources = &mut renderer.frame_resources;
        let before = resources.uploads.bytes_written;
        let translations = PreparedFragmentTranslations::prepare(
            renderer.shared.as_ref().unwrap(),
            &mut resources.fragment_translations,
            &mut resources.uploads,
            window,
            offsets.iter().copied(),
            Size::new(32.0, 32.0),
            size,
            1.,
        );
        assert_eq!(translations.offset(zero), 0);
        for offset in offsets {
            assert_eq!(translations.offset(*offset) == 0, *offset == zero);
        }
        resources.uploads.bytes_written - before
    };
    let size = (32, 32);
    assert_eq!(stage(first, &[zero], size), FRAGMENT_TRANSLATION_SIZE);
    assert_eq!(stage(first, &[zero, zero], size), 0);
    assert!(stage(first, &[a, b], size) > 0);
    assert_eq!(stage(first, &[zero, a, b, a], size), 0);
    assert_eq!(stage(first, &[zero], size), 0);
    assert_eq!(stage(first, &[a, b], size), 0);
    assert_eq!(stage(first, &[a, a], size), 0);
    assert_eq!(
        stage(first, &[a, Vector::new(8.0, 9.0)], size),
        FRAGMENT_TRANSLATION_SIZE
    );
    assert!(stage(first, &[a], (64, 64)) > 0);
    assert_eq!(stage(first, &[a], (64, 64)), 0);
    assert!(stage(second, &[a], (64, 64)) > 0);
    let encoder = renderer.frame_encoder();
    renderer.submit_frame_encoder(encoder, &mut RendererFrameStats::default());
    renderer.remove_window(first);
    assert!(
        !renderer
            .frame_resources
            .fragment_translations
            .contains_key(&first)
    );
    assert!(
        renderer
            .frame_resources
            .fragment_translations
            .contains_key(&second)
    );
}

#[test]
fn queued_window_uploads_remain_independent_and_are_released_on_close() {
    let mut renderer = WgpuRenderer::new();
    let first = WindowId::new(8902);
    let second = WindowId::new(8903);
    renderer
        .render(&frame(first, Color::srgba(1.0, 0.0, 0.0, 1.0), 1))
        .unwrap();
    renderer
        .render(&frame(second, Color::srgba(0.0, 0.0, 1.0, 1.0), 1))
        .unwrap();
    renderer
        .render(&frame(first, Color::srgba(0.0, 1.0, 0.0, 1.0), 1))
        .unwrap();
    assert_rgba_pixel_near(
        &renderer.capture_rgba(first).unwrap(),
        16,
        16,
        [0, 255, 0, 255],
        1,
    );
    assert_rgba_pixel_near(
        &renderer.capture_rgba(second).unwrap(),
        16,
        16,
        [0, 0, 255, 255],
        1,
    );
    renderer.remove_window(first);
    assert!(!renderer.frame_resources.fragments.contains_key(&first));
    assert!(
        !renderer
            .frame_resources
            .output_transforms
            .contains_key(&first)
    );
    assert!(renderer.frame_resources.fragments.contains_key(&second));
}

#[test]
fn output_resources_reuse_bindings_but_update_color_policy_and_resized_source() {
    let mut renderer = WgpuRenderer::new();
    let window = WindowId::new(8904);
    let initial = frame(window, Color::linear_rgba(4.0, 0.0, 0.0, 1.0), 1);
    renderer.render(&initial).unwrap();
    let uniform_buffer = renderer.frame_resources.output_transforms[&window]
        .buffer
        .clone();
    let bind_group = renderer.frame_resources.output_transforms[&window]
        .bind_group
        .clone();
    renderer.render(&initial).unwrap();
    assert_eq!(
        renderer.frame_resources.output_transforms[&window].buffer,
        uniform_buffer
    );
    assert_eq!(
        renderer.frame_resources.output_transforms[&window].bind_group,
        bind_group
    );

    let source = renderer.intermediate_targets[&window].view.clone();
    let destination = renderer.offscreen_targets[&window].view.clone();
    renderer
        .submit_output_transform_pass(
            window,
            &source,
            &destination,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            OutputStrategy::SdrSurface {
                format: wgpu::TextureFormat::Bgra8UnormSrgb,
            },
            RequestedToneMappingMode::Reinhard,
            ColorManagementMode::default().sdr_content_brightness_nits,
            None,
            &mut RendererFrameStats::default(),
        )
        .unwrap();
    assert_eq!(
        renderer.frame_resources.output_transforms[&window].buffer,
        uniform_buffer
    );
    assert_eq!(
        renderer.frame_resources.output_transforms[&window].bind_group,
        bind_group
    );
    let captured = renderer.capture_rgba(window).unwrap();
    let pixel = &captured.pixels()[0..4];
    // Reinhard turns the red highlight's extra energy toward white.
    assert!(
        pixel[0] == 255 && pixel[1] < 255 && pixel[1] > 200,
        "tone mapping must update the reused uniform: {pixel:?}"
    );

    let mut resized = frame(window, Color::WHITE, 1);
    resized.viewport = Size::new(64.0, 64.0);
    resized.surface_size = resized.viewport;
    renderer.render(&resized).unwrap();
    assert_ne!(
        renderer.frame_resources.output_transforms[&window].bind_group,
        bind_group
    );
    assert_rgba_pixel_near(&renderer.capture_rgba(window).unwrap(), 16, 16, [255; 4], 1);
}

#[test]
fn growing_text_keeps_other_packet_allocations_and_uploads_local() {
    // Inspects per-packet buffers, which fragment grouping would merge.
    crate::submission::FRAGMENT_GROUPING_DISABLED.with(|disabled| disabled.set(true));
    use crate::retained::{CompositionContainerId, RetainedPacketId};
    use crate::tests::support::assert_rgba_images_match;
    let window = WindowId::new(8962);
    let mut renderer = WgpuRenderer::new();
    let mut reference = WgpuRenderer::new();
    reference
        .compositors
        .entry(window)
        .or_default()
        .packet_draw_limit = usize::MAX;
    let make = |grow| {
        let mut frame = SceneFrame::new(window, Size::new(480.0, 160.0));
        frame.scene.push(SceneCommand::Clear(Color::BLACK));
        for index in 0..64 {
            frame.scene.push(SceneCommand::Label {
                rect: Rect::new(
                    (index % 8) as f32 * 60.0,
                    (index / 8) as f32 * 20.0,
                    59.0,
                    20.0,
                ),
                text: if grow && index == 0 { "AAAA" } else { "A" }.into(),
                color: Color::WHITE,
            });
        }
        frame
    };
    renderer.render(&make(false)).unwrap();
    let full_upload = renderer
        .last_frame_stats(window)
        .unwrap()
        .uploaded_vertex_bytes;
    let stable = RetainedPacketId {
        container: CompositionContainerId::Root,
        segment_index: 2,
    };
    let buffer = renderer.frame_resources.fragments[&window][&stable]
        .text
        .buffer
        .clone();
    for grow in [true, false, true] {
        let frame = make(grow);
        renderer.render(&frame).unwrap();
        reference.render(&frame).unwrap();
        assert_eq!(
            renderer.frame_resources.fragments[&window][&stable]
                .text
                .buffer,
            buffer
        );
        let stats = renderer.last_frame_stats(window).unwrap();
        assert!(
            stats.uploaded_vertex_bytes < full_upload / 2,
            "{} of {} bytes uploaded",
            stats.uploaded_vertex_bytes,
            full_upload
        );
        assert_rgba_images_match(
            &renderer.capture_rgba(window).unwrap(),
            &reference.capture_rgba(window).unwrap(),
        );
    }
    renderer
        .render(&SceneFrame::new(window, Size::new(480.0, 160.0)))
        .unwrap();
    assert!(renderer.frame_resources.fragments[&window].is_empty());
}

#[test]
fn initialization_diagnostics_distinguish_cold_and_reused_resources() {
    let window = WindowId::new(8963);
    let mut renderer = WgpuRenderer::new();
    let content = frame(window, Color::WHITE, 1);
    renderer.render(&content).unwrap();
    // The first frame prepares a device. It may be the one renderers without
    // a window share, with pipelines other renderers compiled on it, so this
    // renderer need not compile any; whatever it compiles, it reports.
    let cold = renderer.last_frame_stats(window).unwrap();
    assert!(cold.device_prepare_time_us > 0);
    assert_eq!(
        cold.pipeline_create_count > 0,
        cold.pipeline_create_time_us > 0
    );
    renderer.render(&content).unwrap();
    let warm = renderer.last_frame_stats(window).unwrap();
    assert_eq!(warm.device_prepare_time_us, 0);
    assert_eq!(warm.pipeline_create_count, 0);
    assert_eq!(warm.pipeline_create_time_us, 0);
    assert_eq!(warm.text_engine_init_time_us, 0);
    let mut disabled = WgpuRenderer::new();
    disabled.set_runtime_diagnostics_enabled(false);
    disabled.render(&content).unwrap();
    let disabled = disabled.last_frame_stats(window).unwrap();
    assert_eq!(disabled.device_prepare_time_us, 0);
    assert_eq!(disabled.pipeline_create_time_us, 0);
    assert_eq!(disabled.pipeline_create_count, 0);
    assert_eq!(disabled.text_engine_init_time_us, 0);
    assert_eq!(disabled.target_prepare_time_us, 0);
}

#[test]
fn combined_scene_and_output_submission_matches_separate_passes() {
    use crate::tests::support::assert_rgba_images_match;
    let window = WindowId::new(8968);
    let mut combined = WgpuRenderer::new();
    let mut separate = WgpuRenderer::new();
    for revision in 0usize..4 {
        let mut content = frame(
            window,
            if revision.is_multiple_of(2) {
                Color::WHITE
            } else {
                Color::BLACK
            },
            12,
        );
        content.scene.push(SceneCommand::Label {
            rect: Rect::new(0.0, 0.0, 32.0, 30.0),
            text: format!("A{revision}"),
            color: Color::srgba(0.7, 0.2, 0.3, 0.8),
        });
        if revision == 2 {
            for renderer in [&mut combined, &mut separate] {
                renderer.text_engine.as_mut().unwrap().atlas.mask.pages[0].clear_for_reuse();
                renderer.text_engine.as_mut().unwrap().glyph_cache.clear();
            }
        }
        combined.render(&content).unwrap();
        separate.ensure_shared(None).unwrap();
        let destination = separate
            .ensure_offscreen_target(window, (32, 32), wgpu::TextureFormat::Bgra8UnormSrgb)
            .unwrap();
        let prepared = separate.prepare_scene_submission(&content).unwrap();
        let intermediate = separate
            .ensure_intermediate_target(window, (32, 32))
            .unwrap();
        let mut stats = separate
            .submit_prepared_scene(prepared, wgpu::TextureFormat::Rgba16Float, &intermediate)
            .unwrap();
        separate
            .submit_output_transform_pass(
                window,
                &intermediate,
                &destination,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                OutputStrategy::SdrSurface {
                    format: wgpu::TextureFormat::Bgra8UnormSrgb,
                },
                RequestedToneMappingMode::Clamp,
                ColorManagementMode::default().sdr_content_brightness_nits,
                None,
                &mut stats,
            )
            .unwrap();
        assert_eq!(
            combined
                .last_frame_stats(window)
                .unwrap()
                .queue_submit_count,
            1
        );
        assert_eq!(stats.queue_submit_count, 2);
        assert_rgba_images_match(
            &combined.capture_rgba(window).unwrap(),
            &separate.capture_rgba(window).unwrap(),
        );
    }
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn grouped_fragments_batch_across_packets_and_rebuild_only_the_edited_group() {
    use crate::tests::support::assert_rgba_images_match;
    // Clipped cells in many 16-command packets: differing clips and packets
    // used to need separate draw calls.
    let grid = |window: WindowId, highlighted: usize| {
        let mut frame = SceneFrame::new(window, Size::new(256.0, 256.0));
        frame.scene.push(SceneCommand::Clear(Color::BLACK));
        for index in 0..256 {
            let rect = Rect::new(
                (index % 16) as f32 * 16.0,
                (index / 16) as f32 * 16.0,
                14.0,
                14.0,
            );
            frame.scene.push(SceneCommand::PushClip {
                rect: rect.inflate(-2.0, -2.0),
            });
            frame.scene.push(SceneCommand::FillRect {
                rect,
                brush: if index == highlighted {
                    Color::srgba(1.0, 0.8, 0.1, 1.0)
                } else {
                    Color::srgba(0.2, 0.4, 0.9, 1.0)
                }
                .into(),
            });
            frame.scene.push(SceneCommand::PopClip);
        }
        frame
    };
    let window = WindowId::new(8990);
    let mut renderer = WgpuRenderer::new();
    renderer.render(&grid(window, 0)).unwrap();
    let initial = renderer.last_frame_stats(window).unwrap();
    assert!(
        initial.draw_count < 4,
        "{} draws for one batchable grid",
        initial.draw_count
    );

    renderer.render(&grid(window, 0)).unwrap();
    let unchanged = renderer.last_frame_stats(window).unwrap();
    assert_eq!(unchanged.prepared_fragment_build_count, 0);
    assert_eq!(unchanged.uploaded_vertex_bytes, 0);

    renderer.render(&grid(window, 200)).unwrap();
    let edited = renderer.last_frame_stats(window).unwrap();
    assert_eq!(edited.prepared_fragment_build_count, 1);
    assert!(edited.uploaded_vertex_bytes < initial.uploaded_vertex_bytes);

    let mut fresh = WgpuRenderer::new();
    fresh.render(&grid(window, 200)).unwrap();
    assert_rgba_images_match(
        &fresh.capture_last_frame_rgba(window).unwrap(),
        &renderer.capture_last_frame_rgba(window).unwrap(),
    );
}
