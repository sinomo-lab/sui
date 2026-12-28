//! End-to-end checks of grayscale text color, independent of outline shape.
use crate::{TextCompositing, TextCoveragePolicy, WgpuRenderer, capture::RgbaImage};
use std::sync::Arc;
use sui_core::{Color, FontHandle, Point, Rect, Size, Transform, Vector, WindowId};
use sui_scene::{Scene, SceneCommand, SceneFrame};
use sui_text::{TextRun, TextStyle};

fn frame(window: WindowId, size: Size, font: FontHandle) -> SceneFrame {
    let mut frame = SceneFrame::new(window, size);
    Arc::make_mut(&mut frame.font_registry).insert(
        font,
        sui_text::RegisteredFont::from_bytes(sui_text::BUNDLED_NOTO_SANS_REGULAR_FONT.to_vec()),
    );
    frame
}

// Each sample contains unassociated sRGB ink, paper and ink opacity.
fn grid(gpu: &mut WgpuRenderer, samples: &[[u8; 7]], columns: usize, mask: bool) -> RgbaImage {
    let color = |r: u8, g: u8, b: u8, a: u8| {
        Color::rgba(
            r as f32 / 255.,
            g as f32 / 255.,
            b as f32 / 255.,
            a as f32 / 255.,
        )
    };
    let font = FontHandle::new(9052);
    let size = Size::new(
        (columns * 48) as f32,
        (samples.len().div_ceil(columns) * 32) as f32,
    );
    let mut frame = frame(WindowId::new(9052), size, font);
    frame.scene.push(SceneCommand::Clear(Color::TRANSPARENT));
    for (i, &[r, g, b, x, y, z, a]) in samples.iter().enumerate() {
        let left = ((i % columns) * 48) as f32;
        let top = ((i / columns) * 32) as f32;
        if !mask {
            frame.scene.push(SceneCommand::FillRect {
                rect: Rect::new(left, top, 48., 32.),
                brush: color(x, y, z, 255).into(),
            });
        }
        frame.scene.push(SceneCommand::DrawText(TextRun {
            rect: Rect::new(left + 4., top, 44., 32.),
            text: "M@".into(),
            style: TextStyle {
                font: Some(font),
                font_size: 20.,
                line_height: 32.,
                color: if mask {
                    Color::WHITE
                } else {
                    color(r, g, b, a)
                },
                ..TextStyle::default()
            },
        }));
    }
    gpu.render(&frame).unwrap();
    gpu.capture_last_frame_rgba(frame.window_id).unwrap()
}

#[test]
#[ignore = "capture requested by npm run text:compare:colors"]
fn capture_grayscale_color_grid() {
    let Some(dir) = std::env::var_os("SUI_TEXT_COMPARE_OUTPUT") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let bytes = std::fs::read(dir.join("colors.bin")).unwrap();
    let (samples, remainder) = bytes.as_chunks::<7>();
    assert!(remainder.is_empty() && samples.len() == 3200);
    let capture = |gpu: &mut WgpuRenderer, name: &str, mask| {
        let image = grid(gpu, samples, 40, mask);
        std::fs::write(dir.join(format!("{name}.rgba")), image.pixels()).unwrap();
    };
    let mut gpu = WgpuRenderer::new();
    capture(&mut gpu, "mask", true);
    capture(&mut gpu, "linear", false);
    gpu.set_text_coverage_policy(TextCoveragePolicy::Perceptual);
    capture(&mut gpu, "perceptual-linear", false);
    gpu.set_text_compositing(TextCompositing::Srgb);
    capture(&mut gpu, "sui", false);
    gpu.set_text_coverage_policy(TextCoveragePolicy::Linear);
    capture(&mut gpu, "linear-srgb", false);
}

// Integer reference for Skia's premultiplied A8 blitter. Compare against
// the same glyph's linear alpha so outline rasterization cannot hide errors
// in mask selection, opacity or individual color channels.
fn reference_over_rgb(fg: [u8; 3], opacity: u8, bg: [u8; 3], mask: u8) -> [u8; 3] {
    let scale = |channel: u32, a: u32| (channel * (a + 1)) >> 8;
    let alpha = u32::from(opacity);
    let weight = u32::from(mask);
    let dest = 255 - scale(alpha, weight);
    std::array::from_fn(|i| {
        let premul = (u32::from(fg[i]) * alpha + 127) / 255;
        (scale(premul, weight) + scale(u32::from(bg[i]), dest)) as u8
    })
}

#[test]
fn grayscale_text_matches_encoded_source_over_for_colored_ink_and_paper() {
    const COLORS: [[u8; 3]; 12] = [
        [0; 3],
        [255; 3],
        [127; 3],
        [128; 3],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0, 255, 255],
        [255, 0, 255],
        [255, 255, 0],
        [0, 75, 144],
        [32, 64, 128],
    ];
    const ROWS: [usize; 12] = [0, 7, 3, 4, 1, 5, 0, 6, 2, 7, 1, 2];
    let samples = |alpha| {
        COLORS
            .iter()
            .flat_map(|&[r, g, b]| COLORS.map(|[x, y, z]| [r, g, b, x, y, z, alpha]))
            .collect::<Vec<_>>()
    };
    let mut gpu = WgpuRenderer::new();
    let mask = grid(&mut gpu, &samples(255), 12, true);
    gpu.set_text_coverage_policy(TextCoveragePolicy::Perceptual);
    gpu.set_text_compositing(TextCompositing::Srgb);
    let check = |gpu: &mut WgpuRenderer| {
        for a in [0, 63, 128, 255] {
            let actual = grid(gpu, &samples(a), 12, false);
            let mut edges = 0;
            for (p, (&raw, rgb)) in mask
                .pixels()
                .iter()
                .skip(3)
                .step_by(4)
                .zip(actual.pixels().as_chunks::<4>().0.iter())
                .enumerate()
            {
                let (x, y) = (p % 576, p / 576);
                // Skip the antialiased outer edge of the rectangle.
                if x % 48 == 0 || x % 48 == 47 || y % 32 == 0 || y % 32 == 31 {
                    continue;
                }
                let (i, j) = (y / 32, x / 48);
                let m = crate::text_policy::mask_table()[ROWS[i]][usize::from(raw)];
                let expected = reference_over_rgb(COLORS[i], a, COLORS[j], m);
                assert_eq!(rgb[3], 255);
                for k in 0..3 {
                    assert!(
                        rgb[k].abs_diff(expected[k]) <= 3,
                        "ink {:?} at {a} on {:?}, mask {raw}: {rgb:?} vs {expected:?}",
                        COLORS[i],
                        COLORS[j]
                    );
                }
                edges += usize::from((16..240).contains(&raw));
            }
            assert!(edges > 12 * 12 * 20);
        }
    };
    check(&mut gpu);
    if gpu.shared.as_ref().unwrap().dual_source_blending_enabled {
        gpu.shared.as_mut().unwrap().dual_source_blending_enabled = false;
        check(&mut gpu);
    }
}

#[test]
fn perceptual_text_follows_a_nonuniform_backdrop_across_translations_and_clips() {
    use sui_core::{Path, WidgetId};
    use sui_scene::{
        Brush, GradientStop, LayerProperties, SceneLayer, SceneLayerDescriptor, SceneLayerId,
    };
    let window = WindowId::new(9053);
    let owner = WidgetId::new(9053);
    let size = Size::new(256., 128.);
    let ink = Color::rgba(0., 1., 1., 1.);
    let bounds = Rect::new(54., 45., 40., 34.);
    let font = FontHandle::new(9053);
    let blank = frame(window, size, font);
    let mut paper = blank.clone();
    paper.scene.push(SceneCommand::FillRect {
        rect: Rect::new(0., 0., size.width, size.height),
        brush: Brush::LinearGradient {
            start: Point::ZERO,
            end: Point::new(size.width, size.height),
            stops: vec![
                GradientStop {
                    offset: 0.,
                    color: Color::rgba(0.95, 0.25, 0., 1.),
                },
                GradientStop {
                    offset: 1.,
                    color: Color::rgba(0.05, 0., 0.75, 1.),
                },
            ],
        },
    });
    let mut reference = WgpuRenderer::new();
    reference.set_text_coverage_policy(TextCoveragePolicy::Linear);
    reference.render(&paper).unwrap();
    let backdrop = reference.capture_last_frame_rgba(window).unwrap();
    let mut gpu = WgpuRenderer::new().with_browser_text();
    for (dx, clipped, retained) in [
        (0., false, false),
        (0., false, true),
        (128., false, true),
        (0., true, true),
        (128., true, true),
    ] {
        let label = |color| {
            SceneCommand::DrawText(TextRun {
                rect: bounds,
                text: "@".into(),
                style: TextStyle {
                    font: Some(font),
                    font_size: 24.,
                    line_height: bounds.height(),
                    color,
                    ..TextStyle::default()
                },
            })
        };
        let mut child = Scene::new();
        let mut flat = blank.clone();
        flat.scene.push(SceneCommand::PushTransform {
            transform: Transform::translation(dx, 0.),
        });
        if clipped {
            let clip = SceneCommand::PushClipPath {
                path: Path::rounded_rect(Rect::new(57., 44., 15., 36.), 5.),
            };
            child.push(clip.clone());
            flat.scene.push(clip);
        }
        child.push(label(ink));
        flat.scene.push(label(Color::WHITE));
        if clipped {
            child.push(SceneCommand::PopClip);
            flat.scene.push(SceneCommand::PopClip);
        }
        flat.scene.push(SceneCommand::PopTransform);
        let descriptor = SceneLayerDescriptor::new(SceneLayerId::from_widget(owner), owner, bounds)
            .with_properties(LayerProperties::new(1., Vector::new(dx, 0.)));
        let mut frame = paper.clone();
        if retained {
            frame
                .scene
                .push(SceneCommand::Layer(SceneLayer::from_descriptor(
                    descriptor, child,
                )));
        } else {
            frame.scene.append(child);
            // A single opaque ramp can supply the destination analytically.
            // Making it cross the glyph forces the snapshot path.
            let needs_copy = |frame: &SceneFrame| {
                let mut engine = crate::text_engine::TextEngine::new().unwrap();
                engine.compositing = TextCompositing::Srgb;
                engine.set_text_coverage_policy(TextCoveragePolicy::Perceptual);
                let ops = crate::tests::support::prepare_with_compositor(
                    frame,
                    &mut engine,
                    &mut crate::retained::RetainedCompositorState::default(),
                )
                .unwrap();
                let prepared = crate::submission::prepare_frame_batches(ops, size, (256, 128));
                assert!(!prepared.text_instances.is_empty());
                prepared.passes.iter().any(|p| p.text_backdrop.is_some())
            };
            assert!(!needs_copy(&frame));
            let mut crossing = paper.clone();
            crossing.scene.push(SceneCommand::FillRect {
                rect: Rect::new(0., 0., 65., 128.),
                brush: Color::BLACK.into(),
            });
            crossing.scene.push(label(ink));
            assert!(needs_copy(&crossing));
        }
        gpu.render(&frame).unwrap();
        reference.render(&flat).unwrap();
        let result = gpu.capture_last_frame_rgba(window).unwrap();
        let raw = reference.capture_last_frame_rgba(window).unwrap();
        let mut edges = 0;
        for (p, ((pixel, bg), mask)) in result
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(backdrop.pixels().as_chunks::<4>().0.iter())
            .zip(raw.pixels().as_chunks::<4>().0.iter())
            .enumerate()
        {
            let m = crate::text_policy::mask_table()[6][usize::from(mask[3])];
            let expected = reference_over_rgb([0, 255, 255], 255, bg[..3].try_into().unwrap(), m);
            assert!(
                pixel.iter().zip(expected).all(|(&v, e)| v.abs_diff(e) <= 3),
                "offset {dx} clip {clipped} at {},{}: {pixel:?} vs {expected:?} on {bg:?}",
                p % 256,
                p / 256
            );
            edges += usize::from((15..240).contains(&m));
        }
        assert!(edges > 30);
    }
}

#[test]
fn sibling_paint_changes_the_destination_under_a_retained_label() {
    use sui_core::WidgetId;
    use sui_scene::SceneLayer;
    let window = WindowId::new(9055);
    let font = FontHandle::new(9055);
    let size = Size::new(180., 60.);
    let label = SceneCommand::DrawText(TextRun {
        rect: Rect::new(16., 12., 130., 30.),
        text: "minimum".into(),
        style: TextStyle {
            font: Some(font),
            font_size: 18.,
            line_height: 30.,
            color: Color::rgba(1., 0.9, 0., 1.),
            ..TextStyle::default()
        },
    });
    let mut text = Scene::new();
    text.push(label.clone());
    let text = SceneCommand::Layer(SceneLayer::new(
        WidgetId::new(9055),
        Rect::new(16., 12., 130., 30.),
        text,
    ));
    let mut gpu = WgpuRenderer::new().with_browser_text();
    let mut direct = WgpuRenderer::new().with_browser_text();
    for color in [Color::BLACK, Color::rgba(0.6, 0.1, 0.8, 1.), Color::WHITE] {
        let mut flat = frame(window, size, font);
        flat.scene.push(SceneCommand::Clear(Color::WHITE));
        let mut layered = flat.clone();
        let bounds = Rect::new(8., 8., 155., 42.);
        let fill = SceneCommand::FillRect {
            rect: bounds,
            brush: color.into(),
        };
        flat.scene.push(fill.clone());
        flat.scene.push(label.clone());
        let mut panel = Scene::new();
        panel.push(fill);
        layered.scene.push(SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(9056),
            bounds,
            panel,
        )));
        layered.scene.push(text.clone());
        gpu.render(&layered).unwrap();
        direct.render(&flat).unwrap();
        crate::tests::support::assert_rgba_images_match(
            &gpu.capture_last_frame_rgba(window).unwrap(),
            &direct.capture_last_frame_rgba(window).unwrap(),
        );
    }
}

#[test]
fn rounding_the_surface_size_does_not_stretch_pixel_aligned_text() {
    let mut gpu = WgpuRenderer::new();
    let font = FontHandle::new(9057);
    let mut render = |height: f32| {
        let mut f = frame(WindowId::new(9057), Size::new(160., height), font);
        f.scale_factor = 2.625;
        f.surface_size = Size::new(420., (height * f.scale_factor).round());
        f.scene.push(SceneCommand::Clear(Color::WHITE));
        f.scene.push(SceneCommand::DrawText(TextRun {
            rect: Rect::new(8., 108., 133., 22.),
            text: "fractional DPI".into(),
            style: TextStyle {
                font: Some(font),
                font_size: 14.,
                line_height: 22.,
                color: Color::BLACK,
                ..TextStyle::default()
            },
        }));
        gpu.render(&f).unwrap();
        gpu.capture_last_frame_rgba(f.window_id).unwrap()
    };
    let exact = render(144.);
    for h in [140., 141., 143.] {
        let rounded = render(h);
        assert!(
            rounded
                .pixels()
                .iter()
                .zip(exact.pixels())
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "height {h}"
        );
    }
}

#[test]
fn retained_text_uses_the_exact_scale_even_when_surface_dimensions_match() {
    use crate::tests::support::{assert_rgba_images_match, rgba_image_diff_count};
    use sui_text::{ShapedText, TextSystem};

    let font = FontHandle::new(9063);
    let mut gpu = WgpuRenderer::new();
    let mut cold = WgpuRenderer::new();
    for shaped in [false, true] {
        let id = WindowId::new(9063 + u64::from(shaped));
        let mut f = frame(id, Size::new(162., 72.), font);
        let run = TextRun {
            rect: Rect::new(11., 2., 140., 50.),
            text: "M@#".into(),
            style: TextStyle {
                font: Some(font),
                font_size: 30.,
                line_height: 40.,
                ..TextStyle::default()
            },
        };
        f.scene.push(SceneCommand::Clear(Color::BLACK));
        if shaped {
            let system = TextSystem::new();
            let layout = system
                .shape_text_run_persistent(None, &run, &f.font_registry)
                .unwrap();
            f.text_layout_registry = system.text_layout_registry();
            f.scene.push(SceneCommand::DrawShapedText(ShapedText::new(
                run.rect.origin,
                &layout,
            )));
        } else {
            f.scene.push(SceneCommand::DrawText(run));
        }
        gpu.render(&f).unwrap();
        let original = gpu.capture_last_frame_rgba(id).unwrap();
        f.scale_factor = 1.0028;
        assert_eq!(
            (f.viewport.width * f.scale_factor).round(),
            f.surface_size.width
        );
        assert_eq!(
            (f.viewport.height * f.scale_factor).round(),
            f.surface_size.height
        );
        gpu.render(&f).unwrap();
        cold.render(&f).unwrap();
        let expected = cold.capture_last_frame_rgba(id).unwrap();
        assert!(rgba_image_diff_count(&original, &expected) > 0);
        assert_rgba_images_match(&gpu.capture_last_frame_rgba(id).unwrap(), &expected);
        gpu.render(&f).unwrap();
        assert_eq!(
            gpu.last_frame_stats(id)
                .unwrap()
                .retained_packet_build_count,
            0
        );
    }
}

#[test]
fn a_font_registration_rebuilds_raw_text_packets_and_keeps_shaped_text() {
    use crate::tests::support::{assert_rgba_images_match, rgba_image_diff_count};
    use sui_core::WidgetId;
    use sui_scene::SceneLayer;
    use sui_text::{FontFamilyStack, RegisteredFont, ShapedText, TextSystem};

    let id = WindowId::new(9065);
    let mut f = frame(id, Size::new(240., 64.), FontHandle::new(1));
    let run = TextRun {
        rect: Rect::new(8., 4., 52., 48.),
        text: "1".into(),
        style: TextStyle {
            font_families: Some(FontFamilyStack::new("SUI Test Emoji", &[])),
            font_size: 32.,
            line_height: 40.,
            ..TextStyle::default()
        },
    };
    // The first packet uses the same original layout on both frames.
    let system = TextSystem::new();
    let shaped = system
        .shape_text_run_persistent(None, &run, &f.font_registry)
        .unwrap();
    f.text_layout_registry = system.text_layout_registry();
    f.scene.push(SceneCommand::Clear(Color::BLACK));
    f.scene.push(SceneCommand::DrawShapedText(ShapedText::new(
        Point::new(160., 4.),
        &shaped,
    )));
    let layer = |id, rect, command| {
        SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(id),
            rect,
            [command].into_iter().collect(),
        ))
    };
    f.scene
        .push(layer(1, run.rect, SceneCommand::DrawText(run)));
    let rect = Rect::new(72., 4., 72., 48.);
    f.scene.push(layer(
        2,
        rect,
        SceneCommand::Label {
            rect,
            text: "Label".into(),
            color: Color::WHITE,
        },
    ));

    let mut gpu = WgpuRenderer::new();
    gpu.render(&f).unwrap();
    let original = gpu.capture_last_frame_rgba(id).unwrap();
    Arc::make_mut(&mut f.font_registry).insert(
        FontHandle::new(2),
        RegisteredFont::from_bytes(include_bytes!("fixtures/sui-colr-v1.ttc").to_vec()),
    );
    gpu.render(&f).unwrap();
    assert_eq!(
        gpu.last_frame_stats(id)
            .unwrap()
            .retained_packet_build_count,
        2
    );
    let mut cold = WgpuRenderer::new();
    cold.render(&f).unwrap();
    let expected = cold.capture_last_frame_rgba(id).unwrap();
    assert!(rgba_image_diff_count(&original, &expected) > 0);
    assert_rgba_images_match(&gpu.capture_last_frame_rgba(id).unwrap(), &expected);
    gpu.render(&f).unwrap();
    assert_eq!(
        gpu.last_frame_stats(id)
            .unwrap()
            .retained_packet_build_count,
        0
    );
}

#[test]
fn gradient_rows_keep_the_same_backdrop_batches_across_pixel_positions() {
    use crate::{retained::RetainedCompositorState, tests::support::prepare_with_compositor};
    use sui_scene::{Brush, GradientStop};
    let font = FontHandle::new(9058);
    let size = Size::new(760., 720.);
    let mut engine = crate::text_engine::TextEngine::new().unwrap();
    for mixed in [false, true] {
        let mut f = frame(WindowId::new(9058), size, font);
        for row in 0..32 {
            let y = row as f32 * 22.;
            // With one pixel of clearance, a round trip through NDC can
            // make the same glyph appear just inside or outside the ramp.
            let mut stops = vec![
                GradientStop {
                    offset: 0.,
                    color: Color::WHITE,
                },
                GradientStop {
                    offset: 1.,
                    color: Color::BLACK,
                },
            ];
            if mixed && row % 2 == 0 {
                stops.insert(
                    1,
                    GradientStop {
                        offset: 0.5,
                        color: Color::rgba(1., 0., 0., 1.),
                    },
                );
            }
            f.scene.push(SceneCommand::FillRect {
                rect: Rect::new(0., y, 760., 22.),
                brush: Brush::LinearGradient {
                    start: Point::ZERO,
                    end: Point::new(760., 720.),
                    stops,
                },
            });
            f.scene.push(SceneCommand::DrawText(TextRun {
                rect: Rect::new(6., y, 750., 22.),
                text: "Typography 0123 @ gyp".into(),
                style: TextStyle {
                    font: Some(font),
                    font_size: 16.,
                    line_height: 22.,
                    ..TextStyle::default()
                },
            }));
        }
        for compositing in [TextCompositing::Linear, TextCompositing::Srgb] {
            for coverage in [TextCoveragePolicy::Linear, TextCoveragePolicy::Perceptual] {
                engine.compositing = compositing;
                engine.set_text_coverage_policy(coverage);
                let ops = prepare_with_compositor(
                    &f,
                    &mut engine,
                    &mut RetainedCompositorState::default(),
                )
                .unwrap();
                let batches = crate::submission::prepare_frame_batches(ops, size, (760, 720));
                assert!(batches.text_instances.len() > 32);
                let copies = batches
                    .passes
                    .iter()
                    .filter(|p| p.text_backdrop.is_some())
                    .count();
                assert_eq!(
                    copies,
                    usize::from(mixed && compositing == TextCompositing::Srgb)
                );
            }
        }
    }
}

// Draw into the normal FP16 working surface. Check linear values before
// tone mapping, including negative channels from wide-gamut primaries.
fn swatch(ink: Color, paper: Color) -> SceneFrame {
    let font = FontHandle::new(9060);
    let mut f = frame(WindowId::new(9060), Size::new(80., 48.), font);
    f.scene.push(SceneCommand::Clear(paper));
    f.scene.push(SceneCommand::DrawText(TextRun {
        rect: Rect::new(6., 2., 72., 44.),
        text: "M@".into(),
        style: TextStyle {
            font: Some(font),
            font_size: 32.,
            line_height: 44.,
            color: ink,
            ..TextStyle::default()
        },
    }));
    f
}

fn linear_pixels(gpu: &mut WgpuRenderer, frame: &SceneFrame) -> Vec<[f32; 4]> {
    gpu.render(frame).unwrap();
    gpu.capture_hdr_intermediate_rgba_f32(frame.window_id)
        .unwrap()
        .pixels()
        .as_chunks::<4>()
        .0
        .to_vec()
}

#[test]
fn default_text_uses_linear_source_over_for_sdr_p3_hdr_and_transparency() {
    let mut gpu = WgpuRenderer::new();
    assert_eq!(gpu.text_compositing(), TextCompositing::Linear);
    assert_eq!(gpu.text_coverage_policy(), TextCoveragePolicy::Linear);
    let mask = linear_pixels(&mut gpu, &swatch(Color::WHITE, Color::TRANSPARENT));
    assert!(mask.iter().any(|p| p[3] == 1.));
    assert!(mask.iter().any(|p| (0.2..0.8).contains(&p[3])));
    let p3 = Color::display_p3(1., 0., 0., 0.62);
    let hdr = Color::linear_rgba(3.5, 1.25, 0.125, 0.6);
    let ink = Color::rgba(0.9, 0.3, 0.05, 0.5);
    for (fg, bg) in [
        (Color::rgba(1., 1., 1., 0.5), Color::BLACK),
        (ink, Color::rgba(0.07, 0.58, 0.83, 1.)),
        (ink, Color::TRANSPARENT),
        (ink, Color::rgba(0.25, 0.47, 0.73, 0.38)),
        (p3, Color::TRANSPARENT),
        (p3, Color::linear_display_p3(0., 0.8, 1., 1.)),
        (hdr, Color::BLACK),
        (ink, Color::linear_rgba(2.5, 1.25, 0.25, 1.)),
    ] {
        let pixels = linear_pixels(&mut gpu, &swatch(fg, bg));
        let [r, g, b, a] = crate::output::shader_color(fg);
        let [x, y, z, w] = crate::output::shader_color(bg);
        for (i, (pixel, m)) in pixels.iter().zip(&mask).enumerate() {
            let alpha = m[3] * a;
            let source = [r, g, b, 1.];
            let paper = [x, y, z, 1.];
            for k in 0..4 {
                let expected = source[k] * alpha + paper[k] * w * (1. - alpha);
                assert!(
                    (pixel[k] - expected).abs() <= 0.002 * expected.abs().max(1.),
                    "ink {fg:?}, paper {bg:?} at {i} channel {k} got {} expected {expected}",
                    pixel[k]
                );
            }
        }
    }
}

#[test]
fn masks_and_compositing_are_independent_and_reuse_the_atlas() {
    let mut gpu = WgpuRenderer::new();
    gpu.set_runtime_diagnostics_enabled(true);
    let mask_frame = swatch(Color::WHITE, Color::TRANSPARENT);
    let raw = linear_pixels(&mut gpu, &mask_frame);
    let fg = [255, 255, 0];
    let bg = [0, 0, 255];
    let ink = Color::rgba(1., 1., 0., 128. / 255.);
    let mut f = swatch(ink, Color::rgba(0., 0., 1., 1.));
    f.font_registry = mask_frame.font_registry.clone();
    let mut check = |policy: TextCoveragePolicy, compositing| {
        gpu.set_text_coverage_policy(policy);
        gpu.set_text_compositing(compositing);
        let pixels = linear_pixels(&mut gpu, &f);
        let stats = gpu.last_frame_stats(f.window_id).unwrap();
        assert_eq!(stats.text_atlas_miss_count, 0);
        assert_eq!(stats.text_atlas_upload_bytes, 0);
        let resolved = policy.resolved_for_text_color(ink);
        for (pixel, mask) in pixels.iter().zip(&raw) {
            // Recover the exact atlas byte from the FP16 reference.
            let coverage = resolved.apply((mask[3] * 255.).round() / 255.);
            let a = coverage * (128. / 255.);
            let expected = match compositing {
                TextCompositing::Linear => [a, a, 1. - a],
                TextCompositing::Srgb => {
                    reference_over_rgb(fg, 128, bg, (coverage * 255.).round() as u8).map(|v| {
                        Color::rgba(v as f32 / 255., 0., 0., 1.)
                            .to_linear_srgb()
                            .red
                    })
                }
            };
            for k in 0..3 {
                assert!(
                    (pixel[k] - expected[k]).abs() < 0.002,
                    "{policy:?} {compositing:?} at {mask:?} got {pixel:?} expected {expected:?}"
                );
            }
        }
    };
    for policy in [
        TextCoveragePolicy::Linear,
        TextCoveragePolicy::Perceptual,
        TextCoveragePolicy::Gamma(1.5),
        TextCoveragePolicy::CoverageBoost(0.4),
        TextCoveragePolicy::TwoCoverageMinusCoverageSq,
    ] {
        check(policy, TextCompositing::Linear);
        check(policy, TextCompositing::Srgb);
    }
    check(TextCoveragePolicy::Linear, TextCompositing::Linear);
}

#[test]
fn nested_text_scopes_override_one_setting_and_restore_the_outer_policy() {
    use sui_core::WidgetId;
    use sui_scene::{SceneLayer, TextRenderCoveragePolicy, TextRenderPolicy};
    let mut gpu = WgpuRenderer::new();
    let mut f = swatch(Color::rgba(1., 1., 0., 0.5), Color::rgba(0., 0., 1., 1.));
    let label = f.scene.commands()[1].clone();
    let paper = f.scene.commands()[0].clone();
    let mut baseline = Vec::new();
    for policy in [
        sui_scene::TextRenderSettings::default(),
        TextRenderPolicy::browser(),
        TextRenderPolicy::browser().with_compositing(TextCompositing::Linear),
        TextRenderPolicy::browser().with_coverage_policy(TextRenderCoveragePolicy::Linear),
    ] {
        f.scene = Scene::new();
        f.scene.push(paper.clone());
        f.scene.push_text_render_settings(policy);
        f.scene.push(label.clone());
        f.scene.push(SceneCommand::PopTextRenderPolicy);
        baseline.push(linear_pixels(&mut gpu, &f));
    }
    assert_ne!(baseline[0], baseline[2]);
    assert_ne!(baseline[1], baseline[3]);
    let at = |row: u32| {
        let dy = 48. * row as f32;
        let mut scene = Scene::new();
        scene.push(SceneCommand::PushTransform {
            transform: Transform::translation(0., dy),
        });
        scene.push(label.clone());
        scene.push(SceneCommand::PopTransform);
        SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(100 + u64::from(row)),
            Rect::new(0., dy, 80., 48.),
            scene,
        ))
    };
    f.viewport.height = 48. * 5.;
    f.surface_size = f.viewport;
    f.scene = Scene::new();
    f.scene.push(paper);
    f.scene
        .push_text_render_settings(TextRenderPolicy::browser());
    f.scene.push(at(0));
    f.scene.push_text_render_settings(
        TextRenderPolicy::new().with_compositing(TextCompositing::Linear),
    );
    f.scene.extend([
        at(1),
        SceneCommand::PopTextRenderPolicy,
        SceneCommand::PushTextRenderPolicy {
            policy: TextRenderPolicy::new().with_coverage_policy(TextRenderCoveragePolicy::Linear),
        },
        at(2),
        SceneCommand::PopTextRenderPolicy,
        at(3),
        SceneCommand::PopTextRenderPolicy,
        at(4),
    ]);
    let pixels = linear_pixels(&mut gpu, &f);
    for (i, expected) in [1, 2, 3, 1, 0].into_iter().enumerate() {
        let row = &pixels[i * 80 * 48..(i + 1) * 80 * 48];
        assert!(
            row.iter()
                .zip(&baseline[expected])
                .all(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002)),
            "row {i}"
        );
    }
}

#[test]
fn a_scope_only_blend_change_reaches_packets_layers_and_shader_inputs() {
    use sui_core::WidgetId;
    use sui_scene::{SceneLayer, TextRenderPolicy};

    let mut gpu = WgpuRenderer::new();
    let mut f = swatch(Color::rgba(1., 1., 1., 0.5), Color::BLACK);
    let text = f.scene.commands()[1].clone();
    let bounds = Rect::from_origin_size(Point::ZERO, f.viewport);
    let mut layer = Scene::new();
    layer.push(text.clone());
    for draw in [
        text,
        SceneCommand::Layer(SceneLayer::new(WidgetId::new(100), bounds, layer)),
        SceneCommand::DrawCustomShader {
            rect: bounds,
            shader: sui_scene::Shader::new("fn shade(uv:vec2f)->vec4f {return sample_child(uv);}"),
            input: Some(Arc::new(f.scene.clone())),
        },
    ] {
        let mut previous: Option<Scene> = None;
        for (space, expected) in [
            (TextCompositing::Linear, 0.5),
            (TextCompositing::Srgb, 0.21586),
            (TextCompositing::Linear, 0.5),
        ] {
            f.scene = Scene::new();
            f.scene.push(SceneCommand::Clear(Color::BLACK));
            f.scene
                .push_text_render_settings(TextRenderPolicy::new().with_compositing(space));
            f.scene.push(draw.clone());
            f.scene.push(SceneCommand::PopTextRenderPolicy);
            if let Some(old) = &previous {
                assert_eq!(old.commands(), f.scene.commands());
                assert_ne!(old, &f.scene);
            }
            previous = Some(f.scene.clone());
            for _ in 0..2 {
                let pixels = linear_pixels(&mut gpu, &f);
                let peak = pixels.iter().map(|p| p[0]).fold(0_f32, f32::max);
                assert!(
                    (peak - expected).abs() < 0.002,
                    "{} with {space:?} reached {peak}",
                    draw.diagnostic_name()
                );
            }
        }
    }
}

#[test]
fn changing_window_text_compositing_refreshes_a_cached_shader_input() {
    let mut gpu = WgpuRenderer::new();
    let mut f = swatch(Color::rgba(1., 1., 1., 0.5), Color::BLACK);
    let child = std::mem::take(&mut f.scene);
    f.scene.push(SceneCommand::DrawCustomShader {
        rect: Rect::from_origin_size(Point::ZERO, f.viewport),
        shader: sui_scene::Shader::new("fn shade(uv:vec2f)->vec4f {return sample_child(uv);}"),
        input: Some(Arc::new(child)),
    });
    for (mode, peak) in [
        (None, 0.5),
        (Some(TextCompositing::Srgb), 0.21586),
        (None, 0.5),
    ] {
        gpu.set_runtime_text_compositing_override(mode);
        let pixels = linear_pixels(&mut gpu, &f);
        let max = pixels.iter().map(|p| p[0]).fold(0_f32, f32::max);
        assert!((max - peak).abs() < 0.002, "{mode:?} max {max}");
        assert_eq!(
            gpu.last_frame_stats(f.window_id)
                .unwrap()
                .shader_input_renders,
            1
        );
    }
}

#[test]
fn srgb_preserves_linear_results_when_ink_or_paper_is_outside_opaque_sdr() {
    use sui_scene::{Brush, GradientStop};
    let mut gpu = WgpuRenderer::new();
    let accent = Color::rgba(0.97, 0.36, 0.28, 0.413);
    let hdr = Color::linear_rgba(3.0, 0.75, 0.08, 1.);
    let p3 = Color::display_p3(0., 1., 0., 1.);
    for (ink, paper) in [
        (accent, Color::TRANSPARENT),
        (accent, Color::rgba(0.2, 0.3, 0.5, 0.62)),
        (accent, hdr),
        (accent, p3),
        (hdr, Color::BLACK),
        (p3, Color::WHITE),
    ] {
        let solid = swatch(ink, paper);
        let mut gradient = solid.clone();
        gradient.scene = [
            SceneCommand::Clear(Color::TRANSPARENT),
            SceneCommand::FillRect {
                rect: Rect::from_origin_size(Point::ZERO, solid.viewport),
                brush: Brush::LinearGradient {
                    start: Point::ZERO,
                    end: Point::new(80., 48.),
                    stops: vec![
                        GradientStop {
                            offset: 0.,
                            color: paper,
                        },
                        GradientStop {
                            offset: 1.,
                            color: paper,
                        },
                    ],
                },
            },
            solid.scene.commands()[1].clone(),
        ]
        .into_iter()
        .collect();
        for f in [&solid, &gradient] {
            for mask in [
                TextCoveragePolicy::Linear,
                TextCoveragePolicy::Perceptual,
                TextCoveragePolicy::Gamma(2.),
            ] {
                gpu.set_text_coverage_policy(mask);
                gpu.set_text_compositing(TextCompositing::Linear);
                let reference = linear_pixels(&mut gpu, f);
                gpu.set_text_compositing(TextCompositing::Srgb);
                let pixels = linear_pixels(&mut gpu, f);
                assert!(
                    pixels
                        .iter()
                        .zip(reference)
                        .all(|(a, b)| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.002)),
                    "{ink:?} on {paper:?}, mask {mask:?}"
                );
            }
        }
    }
}
