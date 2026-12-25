use crate::WgpuRenderer;
use crate::damage::RedrawRegion;
use crate::submission::LAST_REDRAW_REGION;
use crate::tests::support::assert_rgba_images_match;
use std::sync::Arc;
use sui_core::{Color, Rect, Size, Vector, WidgetId, WindowId};
use sui_scene::{
    ImageRegistry, Scene, SceneCommand, SceneFrame, SceneLayer, SceneLayerDescriptor, SceneLayerId,
};

const CELLS: usize = 256;

/// A grid of clipped cells, `hidden` left out, plus a small layer at `badge`.
fn grid(
    window: WindowId,
    images: &Arc<ImageRegistry>,
    highlighted: usize,
    hidden: Option<usize>,
    badge: Vector,
) -> SceneFrame {
    let mut frame = SceneFrame::new(window, Size::new(256.0, 272.0));
    frame.image_registry = Arc::clone(images);
    frame.scene.push(SceneCommand::Clear(Color::WHITE));
    for index in (0..CELLS).filter(|index| Some(*index) != hidden) {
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
                Color::srgba(0.2, 0.4, 0.9, 0.8)
            }
            .into(),
        });
        frame.scene.push(SceneCommand::PopClip);
    }
    let id = WidgetId::new(77);
    let bounds = Rect::new(8.0 + badge.x, 258.0 + badge.y, 24.0, 10.0);
    let mut layer = Scene::new();
    layer.push(SceneCommand::FillRect {
        rect: bounds,
        brush: Color::srgba(0.9, 0.1, 0.3, 0.7).into(),
    });
    frame
        .scene
        .push(SceneCommand::Layer(SceneLayer::from_descriptor(
            SceneLayerDescriptor::new(SceneLayerId::from_widget(id), id, bounds)
                .with_content_bounds(bounds)
                .with_paint_bounds(bounds),
            layer,
        )));
    frame
}

fn last_region() -> RedrawRegion {
    LAST_REDRAW_REGION
        .with(|last| last.get())
        .expect("a frame was encoded")
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn swapchain_draws_reseed_before_reusing_pixels_after_a_full_redraw() {
    let window = WindowId::new(9310);
    let size = (256, 272);
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mut renderer = WgpuRenderer::new();
    renderer.ensure_shared(None).unwrap();
    let mut reference = WgpuRenderer::new();
    reference.ensure_shared(None).unwrap();
    let reference_view = reference
        .ensure_offscreen_target(window, size, format)
        .unwrap();
    let images = Arc::new(ImageRegistry::new());
    let replacement = Arc::new(ImageRegistry::new());
    let final_images = Arc::new(ImageRegistry::new());
    for (index, (registry, highlight, direct)) in [
        (&images, 100, false),
        (&images, 37, false),
        (&replacement, 170, true),
        (&final_images, 100, true),
        (&final_images, 100, false),
        (&final_images, 37, false),
        (&final_images, 37, false),
    ]
    .into_iter()
    .enumerate()
    {
        // Each acquired surface can start with completely different pixels.
        let surface =
            renderer
                .shared
                .as_ref()
                .unwrap()
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("test swapchain image"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
        let view = surface.create_view(&Default::default());
        let frame = grid(window, registry, highlight, None, Vector::ZERO);
        let prepared = renderer.prepare_scene_submission(&frame).unwrap();
        let stats = renderer
            .submit_swapchain_scene(window, prepared, format, &surface, &view)
            .unwrap();
        assert_eq!(stats.queue_submit_count, 1);
        assert_eq!(
            renderer.frame_resources.target_contents[&window]
                .target
                .is_none(),
            direct
        );
        match index {
            1 | 5 => assert!(matches!(last_region(), RedrawRegion::Partial(_))),
            6 => assert_eq!(last_region(), RedrawRegion::Nothing),
            _ => assert_eq!(last_region(), RedrawRegion::Full),
        }
        let prepared = reference.prepare_scene_submission(&frame).unwrap();
        reference
            .submit_prepared_scene(prepared, format, &reference_view)
            .unwrap();
        let read = |renderer: &WgpuRenderer, target: &wgpu::Texture| {
            renderer
                .readback_target_bytes(target, size, 4, "swapchain comparison")
                .unwrap()
        };
        assert!(
            read(&renderer, &surface)
                == read(&reference, &reference.offscreen_targets[&window].texture),
            "swapchain pixels differ on frame {index}"
        );
    }
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn partial_redraw_matches_full_redraw_through_edits_removals_and_moves() {
    let window = WindowId::new(9300);
    let images = Arc::new(ImageRegistry::new());
    let mut renderer = WgpuRenderer::new();
    // Cells away from the first packet, which also holds the full-window
    // background and so damages everything when it changes.
    let frames = [
        (grid(window, &images, 100, None, Vector::ZERO), None),
        (
            grid(window, &images, 100, None, Vector::ZERO),
            Some("nothing"),
        ),
        (
            grid(window, &images, 37, None, Vector::ZERO),
            Some("partial"),
        ),
        // Removing a cell shifts later packet boundaries, so it may redraw
        // more; only the pixels are checked.
        (
            grid(window, &images, 37, Some(120), Vector::ZERO),
            Some("any"),
        ),
        (
            grid(window, &images, 37, Some(120), Vector::new(40.0, 0.0)),
            Some("partial"),
        ),
        (
            grid(window, &images, 37, None, Vector::new(40.0, 0.0)),
            Some("any"),
        ),
    ];
    for (index, (frame, expected)) in frames.iter().enumerate() {
        renderer.render(frame).unwrap();
        let region = last_region();
        match expected {
            None => assert_eq!(region, RedrawRegion::Full, "frame {index}"),
            Some("nothing") => assert_eq!(region, RedrawRegion::Nothing, "frame {index}"),
            Some("any") => {}
            Some(_) => assert!(
                matches!(region, RedrawRegion::Partial(damage)
                    if u64::from(damage.max_x - damage.min_x)
                        * u64::from(damage.max_y - damage.min_y)
                        < 256 * 272 / 2),
                "frame {index} redrew {region:?}"
            ),
        }
        let pixels = renderer.capture_last_frame_rgba(window).unwrap();
        let mut fresh = WgpuRenderer::new();
        fresh.render(frame).unwrap();
        assert_rgba_images_match(&fresh.capture_last_frame_rgba(window).unwrap(), &pixels);
    }
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn partial_redraw_falls_back_to_full_redraw_when_inputs_change() {
    let window = WindowId::new(9301);
    let images = Arc::new(ImageRegistry::new());
    let mut renderer = WgpuRenderer::new();
    renderer
        .render(&grid(window, &images, 0, None, Vector::ZERO))
        .unwrap();

    // A different image registry may have changed pixels behind any image.
    let updated_images = Arc::new(ImageRegistry::new());
    renderer
        .render(&grid(window, &updated_images, 0, None, Vector::ZERO))
        .unwrap();
    assert_eq!(last_region(), RedrawRegion::Full);

    // A different size needs a new target.
    let mut resized = grid(window, &updated_images, 0, None, Vector::ZERO);
    resized.viewport = Size::new(240.0, 272.0);
    resized.surface_size = resized.viewport;
    renderer.render(&resized).unwrap();
    assert_eq!(last_region(), RedrawRegion::Full);
}

#[test]
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn trimmed_memory_is_rebuilt_without_changing_frames() {
    let window = WindowId::new(9302);
    let images = Arc::new(ImageRegistry::new());
    let mut renderer = WgpuRenderer::new();
    let fresh_pixels = |frame: &SceneFrame| {
        let mut fresh = WgpuRenderer::new();
        fresh.render(frame).unwrap();
        fresh.capture_last_frame_rgba(window).unwrap()
    };

    let first = grid(window, &images, 100, None, Vector::ZERO);
    renderer.render(&first).unwrap();

    // Backgrounding keeps the retained scene, so nothing is rebuilt.
    renderer.trim_memory(crate::MemoryTrimLevel::Background);
    renderer.render(&first).unwrap();
    assert_eq!(
        renderer
            .last_frame_stats(window)
            .unwrap()
            .retained_packet_build_count,
        0
    );
    assert_rgba_images_match(
        &fresh_pixels(&first),
        &renderer.capture_last_frame_rgba(window).unwrap(),
    );

    // Memory pressure frees the retained scene; the next frame rebuilds it.
    renderer.trim_memory(crate::MemoryTrimLevel::Critical);
    let edited = grid(window, &images, 37, None, Vector::ZERO);
    renderer.render(&edited).unwrap();
    assert!(
        renderer
            .last_frame_stats(window)
            .unwrap()
            .retained_packet_build_count
            > 0
    );
    assert_eq!(last_region(), RedrawRegion::Full);
    assert_rgba_images_match(
        &fresh_pixels(&edited),
        &renderer.capture_last_frame_rgba(window).unwrap(),
    );
}
