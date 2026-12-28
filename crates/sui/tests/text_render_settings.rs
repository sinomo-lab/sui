//! Build the public rendering API as an application using 0.9.0 literals.
use sui::{
    App, Scene, SceneCommand, TextCompositing, TextRenderCoveragePolicy, TextRenderPolicy,
    WindowRenderOptions, WindowTextSubpixelOrder,
};

#[test]
fn window_options_round_trip_without_a_compositing_field() {
    let base = WindowRenderOptions::new(true, 1.0);
    let WindowRenderOptions {
        feathering_enabled,
        feather_width,
        optical_vertical_text_alignment_enabled,
        text_hinting,
        stem_darkening,
        text_coverage_policy,
        text_subpixel_order,
        use_system_text_smoothing,
        output_color_primaries,
        dynamic_range_mode,
        tone_mapping_mode,
        color_management_mode,
        sdr_content_brightness_nits,
        use_system_sdr_content_brightness,
    } = base;
    let options = WindowRenderOptions {
        feathering_enabled,
        feather_width,
        optical_vertical_text_alignment_enabled,
        text_hinting,
        stem_darkening,
        text_coverage_policy,
        text_subpixel_order,
        use_system_text_smoothing,
        output_color_primaries,
        dynamic_range_mode,
        tone_mapping_mode,
        color_management_mode,
        sdr_content_brightness_nits,
        use_system_sdr_content_brightness,
    };
    let app = App::new().render_options(options).into_application();
    assert_eq!(app.initial_window_render_options(), Some(base));
    assert_eq!(
        app.initial_window_render_settings(),
        Some(base.with_text_compositing(TextCompositing::Linear))
    );
    let browser = options
        .with_text_subpixel_order(WindowTextSubpixelOrder::Rgb)
        .with_browser_text();
    let app = App::new().render_settings(browser).into_application();
    assert_eq!(app.initial_window_render_settings(), Some(browser));
    assert_eq!(app.initial_window_render_options(), Some(browser.options));
    assert_eq!(
        browser.options.text_subpixel_order,
        WindowTextSubpixelOrder::None
    );
    assert!(!browser.options.use_system_text_smoothing);
    assert_eq!(browser.text_compositing, TextCompositing::Srgb);
}

#[test]
fn existing_text_commands_inherit_compositing() {
    let TextRenderPolicy {
        render_mode,
        subpixel_order,
        hinting,
        stem_darkening,
        coverage_policy,
    } = TextRenderPolicy::new().with_coverage_policy(TextRenderCoveragePolicy::Linear);
    let policy = TextRenderPolicy {
        render_mode,
        subpixel_order,
        hinting,
        stem_darkening,
        coverage_policy,
    };
    let mut scene = Scene::new();
    scene.push_text_render_settings(TextRenderPolicy::browser());
    scene.push(SceneCommand::PushTextRenderPolicy { policy });
    scene.push(SceneCommand::PopTextRenderPolicy);
    scene.push(SceneCommand::PopTextRenderPolicy);
    assert_eq!(
        scene.text_render_settings(0),
        Some(TextRenderPolicy::browser())
    );
    let nested = scene.text_render_settings(1).unwrap();
    assert_eq!(nested.policy, policy);
    assert_eq!(nested.compositing, None);
}
