//! End-to-end checks of grayscale text color, independent of outline shape.
use crate::{TextCoveragePolicy, WgpuRenderer, capture::RgbaImage};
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
    gpu.set_text_coverage_policy(if mask {
        TextCoveragePolicy::Linear
    } else {
        TextCoveragePolicy::Perceptual
    });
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
    let mut gpu = WgpuRenderer::new();
    for (file, mask) in [("sui.rgba", false), ("mask.rgba", true)] {
        let image = grid(&mut gpu, samples, 40, mask);
        std::fs::write(dir.join(file), image.pixels()).unwrap();
    }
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
    let mut gpu = WgpuRenderer::new();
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
    let mut gpu = WgpuRenderer::new();
    let mut direct = WgpuRenderer::new();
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
        let ops = prepare_with_compositor(&f, &mut engine, &mut RetainedCompositorState::default())
            .unwrap();
        let batches = crate::submission::prepare_frame_batches(ops, size, (760, 720));
        assert!(batches.text_instances.len() > 32);
        let copies = batches
            .passes
            .iter()
            .filter(|p| p.text_backdrop.is_some())
            .count();
        assert_eq!(copies, usize::from(mixed));
    }
}
