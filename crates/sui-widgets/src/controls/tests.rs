use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::{
    BUILTIN_ICON_GLYPHS, Button, ButtonAppearance, CARET_BLINK_PERIOD_SECONDS, Checkbox,
    ChoiceAppearance, DateTimeInput, DefaultTheme, FieldAppearance, Icon, IconButton,
    IconButtonPaint, IconGlyph, InteractionPreview, Label, Link, NumberInput, PasswordInput,
    RadioButton, RadioGroup, Select, Separator, Slider, Switch, TextArea, TextInput,
    paint_icon_button, rect_is_finite,
};
use crate::{
    HdrThemeMode, SemanticColorToken, SemanticTone, WidgetLuminanceRole, resolve_luminance_role,
};
use crate::{
    containers::{Align, SizedBox, Stack},
    selection::SelectionScope,
    text_align::{Elision, TextOverflow},
    text_command::{TEXT_COMMAND, TextCommand},
};
use sui_core::{
    Color, CustomEvent, Event, ImeEvent, KeyState, KeyboardEvent, LocalUrlOpenerBackend, Modifiers,
    Point, PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerKind, Rect,
    Result, SemanticsAction, SemanticsActionRequest, SemanticsRole, SemanticsTextRange,
    SemanticsValue, Size, ToggleState, Vector, WidgetId, WindowEvent,
};
use sui_layout::{Alignment, Constraints, Padding as TestPadding};
use sui_reactive::Signal;
use sui_render_wgpu::{RgbaImage, WgpuRenderer};
use sui_runtime::{
    Application, ArrangeCtx, CommandDelivery, CommandTarget, EventCtx, MeasureCtx, PaintCtx,
    RenderOutput, Runtime, SemanticsCtx, SingleChild, Widget, WidgetPodMutVisitor,
    WidgetPodVisitor, WindowBuilder, WindowRenderOptions, clear_window_render_options,
    set_window_render_options,
};
use sui_scene::{
    Brush, LayerCompositionMode, SceneCommand, SceneLayerDescriptor, SceneLayerUpdateKind,
};
use sui_text::{FontFeature, FontRegistry, TextStyle, TextSystem};

fn hover_duration() -> f64 {
    DefaultTheme::default().motion.hover_duration()
}

fn press_duration() -> f64 {
    DefaultTheme::default().motion.press_duration()
}

fn toggle_duration() -> f64 {
    DefaultTheme::default().motion.toggle_duration()
}

fn focus_duration() -> f64 {
    DefaultTheme::default().motion.focus_duration()
}

fn entrance_duration() -> f64 {
    DefaultTheme::default().motion.entrance_duration()
}

fn slow_normal_motion_theme() -> DefaultTheme {
    let mut theme = DefaultTheme::default();
    theme.motion.duration_fast = 0.0;
    theme.motion.duration_normal = 0.6;
    theme
}

fn slow_toggle_theme() -> DefaultTheme {
    slow_normal_motion_theme()
}

/// Where the test icon's ink starts in the 24-unit icon square.
const TEST_ICON_INSET: f32 = 4.0;

/// Stands in for an application's icon set: every icon is the same stroked
/// box, so a test can find where and in what color an icon was painted.
struct TestIcons;

impl sui_runtime::IconSet for TestIcons {
    fn paint(&self, _name: &str, ctx: &mut PaintCtx, bounds: Rect, color: Color) -> bool {
        let pixels_per_point = ctx.dpi().pixels_per_point().max(f32::EPSILON);
        let side = bounds.width().min(bounds.height());
        let side = (side * pixels_per_point).round().max(1.0) / pixels_per_point;
        let x = ((bounds.x() + (bounds.width() - side) * 0.5) * pixels_per_point).round()
            / pixels_per_point;
        let y = ((bounds.y() + (bounds.height() - side) * 0.5) * pixels_per_point).round()
            / pixels_per_point;
        let scale = side / 24.0;
        let near = TEST_ICON_INSET * scale;
        let far = (24.0 - TEST_ICON_INSET) * scale;
        let mut path = sui_core::PathBuilder::new();
        path.move_to(Point::new(x + near, y + near));
        path.line_to(Point::new(x + far, y + near));
        path.line_to(Point::new(x + far, y + far));
        path.line_to(Point::new(x + near, y + far));
        path.close();
        ctx.stroke(
            path.build(),
            color,
            sui_scene::StrokeStyle::new(2.0 * scale)
                .with_cap(sui_scene::StrokeCap::Round)
                .with_join(sui_scene::StrokeJoin::Round),
        );
        true
    }
}

fn build_runtime<W>(root: W) -> (Runtime, sui_core::WindowId)
where
    W: Widget + 'static,
{
    sui_runtime::install_icon_set(TestIcons);
    let runtime = Application::new()
        .window(WindowBuilder::new().title("Controls").root(root))
        .build()
        .unwrap();
    let window_id = runtime.window_ids()[0];
    (runtime, window_id)
}

fn render<W>(root: W) -> RenderOutput
where
    W: Widget + 'static,
{
    let (mut runtime, window_id) = build_runtime(root);
    runtime.render(window_id).unwrap()
}

fn render_isolated<W>(root: W) -> RenderOutput
where
    W: Widget + 'static,
{
    sui_runtime::install_icon_set(TestIcons);
    let mut runtime = Application::new()
        .window(
            WindowBuilder::new()
                .title("Unused")
                .root(Label::new("Unused")),
        )
        .window(WindowBuilder::new().title("Controls").root(root))
        .build()
        .unwrap();
    let window_id = runtime.window_ids()[1];
    runtime.render(window_id).unwrap()
}

fn render_rgba<W>(root: W, feathering_enabled: bool) -> (RenderOutput, RgbaImage)
where
    W: Widget + 'static,
{
    let (mut runtime, window_id) = build_runtime(root);
    let output = runtime.render(window_id).unwrap();
    let mut renderer = WgpuRenderer::default();
    if feathering_enabled {
        renderer.set_feather_width(1.0);
        renderer.set_feathering_enabled(true);
    }
    renderer.render(&output.frame).unwrap();
    let image = renderer.capture_last_frame_rgba(window_id).unwrap();
    (output, image)
}

fn dark_pixel_count(image: &RgbaImage, rect: Rect, max_channel: u8) -> usize {
    let min_x = rect.x().floor().max(0.0) as u32;
    let min_y = rect.y().floor().max(0.0) as u32;
    let max_x = rect.max_x().ceil().min(image.width() as f32) as u32;
    let max_y = rect.max_y().ceil().min(image.height() as f32) as u32;
    let pixels = image.pixels();
    let width = image.width() as usize;

    let mut count = 0usize;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let index = ((y as usize * width) + x as usize) * 4;
            let red = pixels[index];
            let green = pixels[index + 1];
            let blue = pixels[index + 2];
            let alpha = pixels[index + 3];
            if alpha != 0 && red <= max_channel && green <= max_channel && blue <= max_channel {
                count += 1;
            }
        }
    }

    count
}

fn bright_pixel_count(image: &RgbaImage, rect: Rect, min_channel: u8) -> usize {
    let min_x = rect.x().floor().max(0.0) as u32;
    let min_y = rect.y().floor().max(0.0) as u32;
    let max_x = rect.max_x().ceil().min(image.width() as f32) as u32;
    let max_y = rect.max_y().ceil().min(image.height() as f32) as u32;
    let pixels = image.pixels();
    let width = image.width() as usize;

    let mut count = 0usize;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let index = ((y as usize * width) + x as usize) * 4;
            let red = pixels[index];
            let green = pixels[index + 1];
            let blue = pixels[index + 2];
            let alpha = pixels[index + 3];
            if alpha > 200 && red >= min_channel && green >= min_channel && blue >= min_channel {
                count += 1;
            }
        }
    }

    count
}

fn first_text_run(output: &RenderOutput) -> sui_text::TextRun {
    output
        .frame
        .scene
        .commands()
        .iter()
        .find_map(|command| match command {
            SceneCommand::DrawText(text) => Some(text.clone()),
            SceneCommand::DrawShapedText(text) => text
                .resolve(output.frame.text_layout_registry.as_ref())
                .map(|layout| {
                    let mut style = layout.style().clone();
                    if let Some(color) = text.color_override {
                        style.color = color;
                    }
                    sui_text::TextRun {
                        rect: shaped_text_run_rect(text.origin, layout),
                        text: layout.text().to_string(),
                        style,
                    }
                }),
            _ => None,
        })
        .expect("text draw command present")
}

fn shaped_text_run_rect(origin: Point, layout: &sui_text::TextLayout) -> Rect {
    let measurement = layout.measurement();
    let bounds = measurement.bounds;
    let width = if bounds.width().is_finite() && bounds.width() > 0.0 {
        bounds.width()
    } else {
        measurement.width
    };
    Rect::new(
        origin.x + bounds.x(),
        origin.y + ((layout.box_size().height - measurement.height).max(0.0) * 0.5),
        width,
        layout.style().line_height.max(measurement.height),
    )
}

fn first_shaped_text(output: &RenderOutput) -> &sui_text::ShapedText {
    output
        .frame
        .scene
        .commands()
        .iter()
        .find_map(|command| match command {
            SceneCommand::DrawShapedText(text) => Some(text),
            _ => None,
        })
        .expect("shaped text draw command present")
}

fn solid_fill_colors(output: &RenderOutput) -> Vec<Color> {
    let mut colors = Vec::new();
    output
        .frame
        .scene
        .visit_commands(&mut |command| match command {
            SceneCommand::FillRect {
                brush: Brush::Solid(color),
                ..
            }
            | SceneCommand::FillPath {
                brush: Brush::Solid(color),
                ..
            } => colors.push(*color),
            _ => {}
        });
    colors
}

fn solid_stroke_colors(output: &RenderOutput) -> Vec<Color> {
    let mut colors = Vec::new();
    output
        .frame
        .scene
        .visit_commands(&mut |command| match command {
            SceneCommand::StrokeRect {
                brush: Brush::Solid(color),
                ..
            }
            | SceneCommand::StrokePath {
                brush: Brush::Solid(color),
                ..
            } => colors.push(*color),
            _ => {}
        });
    colors
}

fn non_tabler_stroke_colors(output: &RenderOutput) -> Vec<Color> {
    let mut colors = Vec::new();
    output
        .frame
        .scene
        .visit_commands(&mut |command| match command {
            SceneCommand::StrokeRect {
                brush: Brush::Solid(color),
                ..
            } => colors.push(*color),
            SceneCommand::StrokePath {
                brush: Brush::Solid(color),
                stroke,
                ..
            } if stroke.cap != sui_scene::StrokeCap::Round
                || stroke.join != sui_scene::StrokeJoin::Round =>
            {
                colors.push(*color);
            }
            _ => {}
        });
    colors
}

fn solid_stroke_path_bounds(output: &RenderOutput, expected_color: Color) -> Vec<Rect> {
    let mut bounds = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::StrokePath {
            path,
            brush: Brush::Solid(color),
            ..
        } = command
            && *color == expected_color
        {
            bounds.push(path.bounds());
        }
    });
    bounds
}

const INVALIDATE_EXTERNAL_SLIDER_VALUE_KIND: &str = "invalidate-external-slider-value";

struct ExternalValueInvalidationHost {
    child: SingleChild,
}

impl ExternalValueInvalidationHost {
    fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            child: SingleChild::new(child),
        }
    }
}

impl Widget for ExternalValueInvalidationHost {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Custom(custom) = event
            && custom.kind == INVALIDATE_EXTERNAL_SLIDER_VALUE_KIND
        {
            ctx.request_paint();
            ctx.request_semantics();
            ctx.set_handled();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

fn slider_thumb_center_x(output: &RenderOutput, expected_color: Color) -> f32 {
    let mut thumb_bounds = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::FillPath {
            path,
            brush: Brush::Solid(color),
        } = command
            && *color == expected_color
        {
            let bounds = path.bounds();
            if bounds.width() > 8.0
                && bounds.height() > 8.0
                && (bounds.width() - bounds.height()).abs() < 1.0
            {
                thumb_bounds.push(bounds);
            }
        }
    });
    let thumb = thumb_bounds
        .into_iter()
        .max_by(|left, right| left.width().total_cmp(&right.width()))
        .expect("slider thumb fill should be present");
    thumb.x() + thumb.width() * 0.5
}

fn assert_rect_approx_eq(actual: Rect, expected: Rect) {
    const TOLERANCE: f32 = 0.01;
    assert!(
        (actual.x() - expected.x()).abs() <= TOLERANCE
            && (actual.y() - expected.y()).abs() <= TOLERANCE
            && (actual.width() - expected.width()).abs() <= TOLERANCE
            && (actual.height() - expected.height()).abs() <= TOLERANCE,
        "rect mismatch: actual={actual:?}, expected={expected:?}"
    );
}

fn icon_strokes(output: &RenderOutput) -> Vec<(Rect, Color, sui_scene::StrokeStyle)> {
    let mut strokes = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::StrokePath {
            path,
            brush: Brush::Solid(color),
            stroke,
        } = command
            && stroke.cap == sui_scene::StrokeCap::Round
            && stroke.join == sui_scene::StrokeJoin::Round
        {
            strokes.push((path.bounds(), *color, *stroke));
        }
    });
    strokes
}

fn first_icon_rect(output: &RenderOutput, _glyph: IconGlyph) -> Rect {
    let (ink_bounds, _, stroke) = icon_strokes(output)
        .into_iter()
        .next()
        .expect("the icon should paint as a stroked path");
    // Recover the icon square from the ink of the test icon.
    let scale = stroke.width / 2.0;
    let side = 24.0 * scale;
    Rect::new(
        ink_bounds.x() - TEST_ICON_INSET * scale,
        ink_bounds.y() - TEST_ICON_INSET * scale,
        side,
        side,
    )
}

fn assert_color_approx_eq(actual: Color, expected: Color) {
    const CHANNEL_TOLERANCE: f32 = 1.0 / 255.0;
    assert_eq!(actual.space, expected.space);
    assert!(
        (actual.red - expected.red).abs() <= CHANNEL_TOLERANCE
            && (actual.green - expected.green).abs() <= CHANNEL_TOLERANCE
            && (actual.blue - expected.blue).abs() <= CHANNEL_TOLERANCE
            && (actual.alpha - expected.alpha).abs() <= CHANNEL_TOLERANCE,
        "color {actual:?} did not match {expected:?} within one channel step"
    );
}

fn text_run_for(output: &RenderOutput, text: &str) -> sui_text::TextRun {
    let mut found = None;
    output.frame.scene.visit_commands(&mut |command| {
        if found.is_some() {
            return;
        }
        found = match command {
            SceneCommand::DrawText(run) if run.text == text => Some(run.clone()),
            SceneCommand::DrawShapedText(run) => run
                .resolve(output.frame.text_layout_registry.as_ref())
                .filter(|layout| layout.text() == text)
                .map(|layout| {
                    let mut style = layout.style().clone();
                    if let Some(color) = run.color_override {
                        style.color = color;
                    }
                    sui_text::TextRun {
                        rect: shaped_text_run_rect(run.origin, layout),
                        text: layout.text().to_string(),
                        style,
                    }
                }),
            SceneCommand::DrawShapedTextWindow(run) => run
                .resolve(output.frame.text_layout_registry.as_ref())
                .filter(|layout| layout.text() == text)
                .map(|layout| {
                    let mut style = layout.style().clone();
                    if let Some(color) = run.color_override {
                        style.color = color;
                    }
                    sui_text::TextRun {
                        rect: run.translated_bounds(),
                        text: layout.text().to_string(),
                        style,
                    }
                }),
            _ => None,
        };
    });
    found.expect("text draw command present")
}

fn draw_clip_rect_for(output: &RenderOutput, text: &str) -> Rect {
    let mut stack = Vec::new();
    let mut found = None;
    output.frame.scene.visit_commands(&mut |command| {
        if found.is_some() {
            return;
        }
        match command {
            SceneCommand::PushClip { rect } => stack.push(*rect),
            SceneCommand::PopClip => {
                stack.pop();
            }
            SceneCommand::DrawText(run) if run.text == text => {
                found = stack.last().copied();
            }
            SceneCommand::DrawShapedText(run)
                if run
                    .resolve(output.frame.text_layout_registry.as_ref())
                    .is_some_and(|layout| layout.text() == text) =>
            {
                found = stack.last().copied();
            }
            SceneCommand::DrawShapedTextWindow(run)
                if run
                    .resolve(output.frame.text_layout_registry.as_ref())
                    .is_some_and(|layout| layout.text() == text) =>
            {
                found = stack.last().copied();
            }
            _ => {}
        }
    });
    found.expect("text draw command should have an active clip")
}

fn shaped_text_layout_for(output: &RenderOutput, text: &str) -> sui_text::TextLayout {
    let mut found = None;
    output.frame.scene.visit_commands(&mut |command| {
        if found.is_some() {
            return;
        }
        found = match command {
            SceneCommand::DrawShapedText(run) => run
                .resolve(output.frame.text_layout_registry.as_ref())
                .filter(|layout| layout.text() == text)
                .cloned(),
            SceneCommand::DrawShapedTextWindow(run) => run
                .resolve(output.frame.text_layout_registry.as_ref())
                .filter(|layout| layout.text() == text)
                .cloned(),
            _ => None,
        };
    });
    found.expect("shaped text layout present")
}

fn visual_center(measurement: sui_text::TextMeasurement, optical_centering: bool) -> f32 {
    let top = if optical_centering {
        -measurement.cap_height.unwrap_or(measurement.ascent)
    } else {
        -measurement.ascent
    };
    let bottom = if optical_centering {
        measurement.descent * 0.5
    } else {
        measurement.descent
    };

    (top + bottom) * 0.5
}

fn optical_visual_center(measurement: sui_text::TextMeasurement) -> f32 {
    visual_center(measurement, true)
}

fn text_run_layout(run: &sui_text::TextRun) -> sui_text::TextLayout {
    TextSystem::new()
        .shape_text(
            run.text.clone(),
            Size::new(f32::INFINITY, run.rect.height().max(1.0)),
            run.style.clone(),
            &FontRegistry::new(),
        )
        .expect("text run should shape")
}

fn text_run_visual_center(run: &sui_text::TextRun) -> f32 {
    let layout = text_run_layout(run);
    let line = layout
        .lines()
        .first()
        .expect("text run should contain a line");
    run.rect.y() + line.baseline + optical_visual_center(layout.measurement())
}

fn assert_tall_body_text_centered(
    output: &RenderOutput,
    text: &str,
    theme: DefaultTheme,
    expected_center_y: f32,
) {
    let run = text_run_for(output, text);
    let layout = shaped_text_layout_for(output, text);

    assert_eq!(run.style.font_size, theme.typography.body_font_size);
    assert_eq!(run.style.line_height, theme.typography.body_line_height);
    assert!(
        (text_run_visual_center(&run) - expected_center_y).abs() < 0.75,
        "{text} visual center should match {expected_center_y}; rect={:?}, measurement={:?}",
        run.rect,
        layout.measurement()
    );
}

fn layer_descriptor_for(output: &RenderOutput, owner: WidgetId) -> Option<SceneLayerDescriptor> {
    let mut descriptor = None;
    output.frame.scene.visit_layers(&mut |layer| {
        if layer.widget_id() == owner {
            descriptor = Some(layer.descriptor.clone());
        }
    });
    descriptor
}

fn overlay_layer_descriptor(output: &RenderOutput) -> Option<SceneLayerDescriptor> {
    let mut descriptor = None;
    output.frame.scene.visit_layers(&mut |layer| {
        if layer.descriptor.composition_mode == LayerCompositionMode::Overlay {
            descriptor = Some(layer.descriptor.clone());
        }
    });
    descriptor
}

fn overlay_layer_owner(output: &RenderOutput) -> Option<WidgetId> {
    let mut owner = None;
    output.frame.scene.visit_layers(&mut |layer| {
        if layer.descriptor.composition_mode == LayerCompositionMode::Overlay {
            owner = Some(layer.widget_id());
        }
    });
    owner
}

fn primary_pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
    let mut buttons = PointerButtons::NONE;
    if pressed {
        buttons.insert(PointerButton::Primary);
    }

    Event::Pointer(PointerEvent {
        pointer_id: 1,
        kind,
        position,
        delta: Vector::ZERO,
        scroll_delta: None,
        button: Some(PointerButton::Primary),
        buttons,
        modifiers: Modifiers::NONE,
        pointer_kind: PointerKind::Mouse,
        is_primary: true,
    })
}

fn secondary_pointer_down(position: Point) -> Event {
    let mut buttons = PointerButtons::NONE;
    buttons.insert(PointerButton::Secondary);
    Event::Pointer(PointerEvent {
        pointer_id: 2,
        kind: PointerEventKind::Down,
        position,
        delta: Vector::ZERO,
        scroll_delta: None,
        button: Some(PointerButton::Secondary),
        buttons,
        modifiers: Modifiers::NONE,
        pointer_kind: PointerKind::Mouse,
        is_primary: true,
    })
}

fn command_key(key: &str) -> Event {
    let mut event = KeyboardEvent::new(key, KeyState::Pressed);
    event.modifiers.control = true;
    Event::Keyboard(event)
}

fn key_without_text(key: &str) -> Event {
    let mut event = KeyboardEvent::new(key, KeyState::Pressed);
    event.text = None;
    Event::Keyboard(event)
}

fn handle_ready_events(runtime: &mut Runtime) -> Result<usize> {
    let ready = runtime.drain_ready_events();
    let count = ready.len();
    for (ready_window, event) in ready {
        runtime.handle_event(ready_window, event)?;
    }
    Ok(count)
}

#[test]
fn label_paints_text_and_exposes_text_semantics() {
    let output = render(Label::new("Hello SUI").color(Color::rgba(0.8, 0.9, 1.0, 1.0)));

    assert!(output.frame.viewport.height >= 16.0);
    assert!(matches!(
        output.frame.scene.commands()[0],
        SceneCommand::DrawShapedText(_)
    ));
    assert_eq!(output.semantics[0].role, SemanticsRole::Text);
    assert_eq!(output.semantics[0].name.as_deref(), Some("Hello SUI"));
}

#[test]
fn a_label_theme_supplies_defaults_whatever_the_builder_order() {
    let theme = DefaultTheme::dark();
    let red = Color::rgba(0.9, 0.1, 0.1, 1.0);
    // A color set before or after the theme survives it.
    for label in [
        Label::new("Before").color(red).font_size(21.0).theme(theme),
        Label::new("Before").theme(theme).color(red).font_size(21.0),
    ] {
        let run = first_text_run(&render(label));
        assert_eq!(run.style.color, red);
        assert_eq!(run.style.font_size, 21.0);
    }
    // A text style set on the label wins over the theme in either order.
    let own = TextStyle {
        font_size: 11.0,
        line_height: 15.0,
        color: red,
        ..TextStyle::default()
    };
    for label in [
        Label::new("Own").text_style(own.clone()).theme(theme),
        Label::new("Own").theme(theme).text_style(own.clone()),
    ] {
        assert_eq!(first_text_run(&render(label)).style.font_size, 11.0);
    }
    // Without either, the label takes the theme's body style.
    let run = first_text_run(&render(Label::new("Themed").theme(theme)));
    assert_eq!(run.style.color, theme.body_text_style().color);
}

#[test]
fn a_label_follows_a_live_theme() -> Result<()> {
    let theme = Rc::new(Cell::new(DefaultTheme::default()));
    let reader = Rc::clone(&theme);
    let (mut runtime, window_id) =
        build_runtime(Label::new("Live").theme_when(move || reader.get()));
    let light = first_text_run(&runtime.render(window_id)?).style.color;
    theme.set(DefaultTheme::dark());
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 120.0))),
    )?;
    let dark = first_text_run(&runtime.render(window_id)?).style.color;
    assert_eq!(light, DefaultTheme::default().body_text_style().color);
    assert_eq!(dark, DefaultTheme::dark().body_text_style().color);
    Ok(())
}

#[test]
fn label_style_when_reads_current_style_for_layout_and_paint() -> Result<()> {
    let initial_color = Color::rgba(0.2, 0.4, 0.8, 1.0);
    let updated_color = Color::rgba(0.8, 0.3, 0.2, 1.0);
    let style = Rc::new(RefCell::new(TextStyle {
        font_size: 12.0,
        line_height: 17.0,
        color: initial_color,
        ..TextStyle::default()
    }));
    let style_reader = Rc::clone(&style);
    let (mut runtime, window_id) = build_runtime(
        Label::new("Reactive style").text_style_when(move || style_reader.borrow().clone()),
    );

    let initial = runtime.render(window_id)?;
    let initial_run = first_text_run(&initial);
    assert_eq!(initial_run.style.font_size, 12.0);
    assert_eq!(initial_run.style.line_height, 17.0);
    assert_eq!(initial_run.style.color, initial_color);

    *style.borrow_mut() = TextStyle {
        font_size: 19.0,
        line_height: 27.0,
        color: updated_color,
        ..TextStyle::default()
    };
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 120.0))),
    )?;
    let updated = runtime.render(window_id)?;
    let updated_run = first_text_run(&updated);
    assert_eq!(updated_run.style.font_size, 19.0);
    assert_eq!(updated_run.style.line_height, 27.0);
    assert_eq!(updated_run.style.color, updated_color);
    assert!(updated_run.rect.height() > initial_run.rect.height());
    Ok(())
}

#[test]
fn label_style_builders_follow_last_whole_style_and_property_precedence() {
    let static_color = Color::rgba(0.2, 0.3, 0.4, 1.0);
    let dynamic_color = Color::rgba(0.5, 0.6, 0.7, 1.0);
    let override_color = Color::rgba(0.8, 0.2, 0.4, 1.0);
    let static_style = TextStyle {
        font_size: 13.0,
        line_height: 18.0,
        color: static_color,
        ..TextStyle::default()
    };
    let dynamic_style = TextStyle {
        font_size: 17.0,
        line_height: 25.0,
        color: dynamic_color,
        ..TextStyle::default()
    };

    let dynamic_wins = Label::new("Dynamic")
        .text_style(static_style.clone())
        .text_style_when({
            let dynamic_style = dynamic_style.clone();
            move || dynamic_style.clone()
        })
        .resolved_style();
    assert_eq!(dynamic_wins.font_size, 17.0);
    assert_eq!(dynamic_wins.line_height, 25.0);
    assert_eq!(dynamic_wins.color, dynamic_color);

    let static_wins = Label::new("Static")
        .text_style_when({
            let dynamic_style = dynamic_style.clone();
            move || dynamic_style.clone()
        })
        .text_style(static_style.clone())
        .resolved_style();
    assert_eq!(static_wins.font_size, 13.0);
    assert_eq!(static_wins.line_height, 18.0);
    assert_eq!(static_wins.color, static_color);

    let property_overrides = Label::new("Overrides")
        .text_style_when(move || dynamic_style.clone())
        .font_size(21.0)
        .line_height(29.0)
        .color(override_color)
        .resolved_style();
    assert_eq!(property_overrides.font_size, 21.0);
    assert_eq!(property_overrides.line_height, 29.0);
    assert_eq!(property_overrides.color, override_color);
}

#[test]
fn icon_color_when_uses_external_color() -> Result<()> {
    let color = Rc::new(RefCell::new(Color::rgba(0.2, 0.5, 0.9, 1.0)));
    let reader = Rc::clone(&color);
    let (mut runtime, window_id) = build_runtime(
        Icon::new(IconGlyph::Sparkles)
            .size(24.0)
            .semantic_name("Agent")
            .color_when(move || *reader.borrow()),
    );

    let output = runtime.render(window_id)?;
    assert!(
        icon_strokes(&output)
            .iter()
            .any(|(_, stroke_color, _)| *stroke_color == Color::rgba(0.2, 0.5, 0.9, 1.0))
    );

    assert!(
        output
            .semantics
            .iter()
            .any(|node| node.role == SemanticsRole::Image && node.name.as_deref() == Some("Agent"))
    );
    Ok(())
}

#[test]
fn selectable_label_syncs_selected_text_to_scope() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) =
        build_runtime(Label::new("Hello SUI").selectable(selection.clone()));
    let output = runtime.render(window_id)?;
    let label = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some("Hello SUI"))
        .expect("selectable label semantics should exist");
    let center = Point::new(
        label.bounds.x() + 4.0,
        label.bounds.y() + label.bounds.height() * 0.5,
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, center, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, center, false),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;

    assert_eq!(selection.selected_text().as_deref(), Some("Hello SUI"));
    Ok(())
}

#[test]
fn selectable_label_copy_shortcut_is_app_managed_by_default() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) =
        build_runtime(Label::new("Hello SUI").selectable(selection.clone()));
    let output = runtime.render(window_id)?;
    let label = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some("Hello SUI"))
        .expect("selectable label semantics should exist");
    let label_id = label.id;
    let center = Point::new(
        label.bounds.x() + 4.0,
        label.bounds.y() + label.bounds.height() * 0.5,
    );

    runtime.handle_event(window_id, secondary_pointer_down(center))?;
    let focused = runtime.render(window_id)?;
    let label = focused
        .semantics
        .iter()
        .find(|node| node.id == label_id)
        .expect("selectable label semantics should remain present");
    assert!(
        label.state.focused,
        "right click should focus selectable text"
    );
    assert!(!label.actions.contains(&SemanticsAction::Copy));

    runtime.handle_event(window_id, command_key("a"))?;
    assert_eq!(
        selection.selected_text().as_deref(),
        Some("Hello SUI"),
        "selectable labels should still publish selection state"
    );

    runtime.clipboard().set_text("app-owned");
    runtime.handle_event(window_id, command_key("c"))?;
    assert_eq!(runtime.clipboard().text().as_deref(), Some("app-owned"));

    runtime.clipboard().set_text("");
    runtime.handle_command(
        CommandTarget::FocusedWidget(window_id),
        CommandDelivery::Directed,
        TEXT_COMMAND,
        TextCommand::Copy,
    );
    assert_eq!(runtime.clipboard().text().as_deref(), Some("Hello SUI"));

    Ok(())
}

#[test]
fn selectable_label_can_opt_into_widget_managed_copy() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        Label::new("Hello SUI")
            .selectable(selection)
            .copy_to_clipboard(true),
    );
    let output = runtime.render(window_id)?;
    let label = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some("Hello SUI"))
        .expect("selectable label semantics should exist");
    let label_id = label.id;
    let center = Point::new(
        label.bounds.x() + 4.0,
        label.bounds.y() + label.bounds.height() * 0.5,
    );

    runtime.handle_event(window_id, secondary_pointer_down(center))?;
    let focused = runtime.render(window_id)?;
    let label = focused
        .semantics
        .iter()
        .find(|node| node.id == label_id)
        .expect("selectable label semantics should remain present");
    assert!(label.actions.contains(&SemanticsAction::Copy));

    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("c"))?;
    assert_eq!(runtime.clipboard().text().as_deref(), Some("Hello SUI"));

    runtime.clipboard().set_text("");
    assert!(runtime.handle_semantics_action(window_id, label_id, SemanticsActionRequest::Copy,)?);
    assert_eq!(runtime.clipboard().text().as_deref(), Some("Hello SUI"));
    Ok(())
}

#[test]
fn selectable_labels_sharing_scope_replace_previous_selection() -> Result<()> {
    let selection = SelectionScope::new();
    let root = Stack::vertical()
        .gap(4.0)
        .with_child(Label::new("First").selectable(selection.clone()))
        .with_child(Label::new("Second").selectable(selection.clone()));
    let (mut runtime, window_id) = build_runtime(root);
    let output = runtime.render(window_id)?;
    let first = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some("First"))
        .expect("first label semantics should exist")
        .bounds;
    let second = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some("Second"))
        .expect("second label semantics should exist")
        .bounds;

    let first_center = Point::new(first.x() + 2.0, first.y() + first.height() * 0.5);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, first_center, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, first_center, false),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    assert_eq!(selection.selected_text().as_deref(), Some("First"));

    let second_center = Point::new(second.x() + 2.0, second.y() + second.height() * 0.5);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, second_center, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, second_center, false),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;

    assert_eq!(selection.selected_text().as_deref(), Some("Second"));
    Ok(())
}

#[test]
fn label_dynamic_text_updates_named_semantic_value() -> Result<()> {
    let text = Rc::new(RefCell::new("Zoom 25%".to_string()));
    let text_reader = Rc::clone(&text);
    let (mut runtime, window_id) = build_runtime(
        Label::new("Zoom --")
            .text_when(move || text_reader.borrow().clone())
            .semantic_name("Zoom level"),
    );

    let output = runtime.render(window_id)?;
    assert_eq!(output.semantics[0].role, SemanticsRole::Text);
    assert_eq!(output.semantics[0].name.as_deref(), Some("Zoom level"));
    assert_eq!(
        output.semantics[0].value,
        Some(SemanticsValue::Text("Zoom 25%".to_string()))
    );

    *text.borrow_mut() = "Zoom 50%".to_string();
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 80.0))),
    )?;
    let output = runtime.render(window_id)?;
    assert_eq!(
        output.semantics[0].value,
        Some(SemanticsValue::Text("Zoom 50%".to_string()))
    );
    Ok(())
}

#[test]
fn control_labels_follow_label_when_readers() -> Result<()> {
    let label = Rc::new(RefCell::new("Save".to_string()));
    let reader = || {
        let label = Rc::clone(&label);
        move || label.borrow().clone()
    };
    let (mut runtime, window_id) = build_runtime(
        crate::Flex::new(sui_layout::Axis::Vertical)
            .align_items(Alignment::Start)
            .with_child(Button::new("--").label_when(reader()))
            .with_child(Checkbox::new("--").label_when(reader()))
            .with_child(Switch::new("--").label_when(reader()))
            .with_child(RadioButton::new("--").label_when(reader())),
    );

    let names = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .filter_map(|node| node.name.clone())
            .collect::<Vec<_>>()
    };
    let output = runtime.render(window_id)?;
    assert_eq!(names(&output), ["Save", "Save", "Save", "Save"]);

    *label.borrow_mut() = "Saved".to_string();
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 240.0))),
    )?;
    let output = runtime.render(window_id)?;
    assert_eq!(names(&output), ["Saved", "Saved", "Saved", "Saved"]);
    Ok(())
}

#[test]
fn label_probes_and_committed_measurements_borrow_observable_text() {
    use std::sync::Arc;
    use sui_reactive::{Observable, Observer, SourceId, Subscription};

    struct Source {
        value: Signal<String>,
        clones: Rc<Cell<usize>>,
    }
    impl Observable<String> for Source {
        fn source_id(&self) -> SourceId {
            self.value.source_id()
        }
        fn source_name(&self) -> Arc<str> {
            self.value.source_name()
        }
        fn get(&self) -> String {
            self.clones.set(self.clones.get() + 1);
            self.value.get()
        }
        fn read(&self, reader: &mut dyn FnMut(&String)) {
            self.value.with(reader)
        }
        fn subscribe(&self, observer: Observer) -> Subscription {
            self.value.subscribe(observer)
        }
    }

    let mut ctx = MeasureCtx::with_layout(
        sui_core::WindowId::new(u64::MAX - 30),
        WidgetId::new(u64::MAX - 30),
        Rect::ZERO,
        sui_layout::LayoutContext::new(
            sui_core::DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(sui_scene::ImageRegistry::new()),
        ),
    );
    let value = Signal::new("Borrowed text".to_string());
    let clones = Rc::new(Cell::new(0));
    let mut label = Label::new("").text_from(Source {
        value: value.clone(),
        clones: clones.clone(),
    });
    let initial = clones.get();
    for text in [
        "Borrowed text",
        "Line one\nLine two",
        "A sentence that wraps in a small space",
    ] {
        value.set(text.to_string());
        let mut plain = Label::new(text);
        assert_eq!(
            label.intrinsic_size(&mut ctx, sui_layout::Axis::Horizontal, 20.0),
            plain.intrinsic_size(&mut ctx, sui_layout::Axis::Horizontal, 20.0),
        );
        for constraints in [
            Constraints::UNBOUNDED,
            Constraints::new(Size::ZERO, Size::new(68.0, f32::INFINITY)),
        ] {
            assert_eq!(
                label.measure_size(&mut ctx, constraints),
                plain.measure_size(&mut ctx, constraints)
            );
            assert_eq!(
                label.measure(&mut ctx, constraints),
                plain.measure(&mut ctx, constraints)
            );
        }
    }
    assert_eq!(clones.get(), initial);
}

#[test]
fn signal_label_keeps_the_initial_text_and_releases_replaced_sources() {
    let source = Signal::new(String::from("initial"));
    let mut label = Label::new("").text_from(source.clone());
    source.set(String::from("later"));
    assert_eq!(label.text(), "initial");
    assert_eq!(render(label).semantics[0].name.as_deref(), Some("later"));

    label = Label::new("")
        .text_from(source.clone())
        .text_when(|| "reader".into());
    assert_eq!(render(label).semantics[0].name.as_deref(), Some("reader"));
    let mut fixed = Label::new("").text_from(source.clone());
    fixed.set_text("fixed");
    source.set(String::from("unrelated"));
    assert_eq!(render(fixed).semantics[0].name.as_deref(), Some("fixed"));
}

#[test]
fn label_observable_text_invalidates_without_window_refresh() -> Result<()> {
    let text = Signal::named("zoom_label", "Zoom 25%".to_string());
    let (mut runtime, window_id) = build_runtime(
        Label::new("Zoom --")
            .text_from(text.clone())
            .semantic_name("Zoom level"),
    );

    let output = runtime.render(window_id)?;
    assert_eq!(
        output.semantics[0].value,
        Some(SemanticsValue::Text("Zoom 25%".to_string()))
    );

    assert!(text.set("Zoom 50%".to_string()));
    let output = runtime.render(window_id)?;
    assert_eq!(
        output.semantics[0].value,
        Some(SemanticsValue::Text("Zoom 50%".to_string()))
    );
    assert!(
        output
            .diagnostics
            .reactive_invalidations
            .iter()
            .any(|sample| sample.source_name == "zoom_label")
    );
    Ok(())
}

#[test]
fn link_exposes_link_semantics_and_activates_on_click() -> Result<()> {
    let opened = Rc::new(RefCell::new(None::<String>));
    let opened_for_link = Rc::clone(&opened);
    let (mut runtime, window_id) = build_runtime(
        Link::new("Open login", "https://example.test/device").on_open(move |url| {
            *opened_for_link.borrow_mut() = Some(url.to_string());
        }),
    );

    let output = runtime.render(window_id)?;
    let link = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Link)
        .expect("link semantics should be present");
    assert_eq!(link.name.as_deref(), Some("Open login"));
    assert_eq!(
        link.value,
        Some(SemanticsValue::Text(
            "https://example.test/device".to_string()
        ))
    );
    assert!(link.actions.contains(&SemanticsAction::Focus));
    assert!(link.actions.contains(&SemanticsAction::Activate));

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;
    assert_eq!(
        opened.borrow().as_deref(),
        Some("https://example.test/device")
    );
    Ok(())
}

#[test]
fn link_callbacks_open_urls_through_the_platform() -> Result<()> {
    let open = |ctx: &mut EventCtx, url: &str| {
        ctx.open_url(url);
    };
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .with_child(Link::new("Inert", "https://example.test/inert"))
            .with_child(
                Link::new("External", "https://example.test/external").on_open_with_ctx(open),
            )
            .with_child(Link::new("Local file", "file:///etc/passwd").on_open_with_ctx(open)),
    );
    let opened = LocalUrlOpenerBackend::new();
    runtime.set_url_opener_backend(opened.clone());

    let output = runtime.render(window_id)?;
    let link = |name: &str| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Link && node.name.as_deref() == Some(name))
            .expect("link semantics present")
            .clone()
    };
    // Clicking External last leaves it focused for the keyboard check below.
    for name in ["Inert", "Local file", "External"] {
        let bounds = link(name).bounds;
        let start = Point::new(bounds.x() + 4.0, bounds.y() + bounds.height() * 0.5);
        click(&mut runtime, window_id, start)?;
    }
    // A link without a callback opens nothing, and the policy refuses `file:`.
    assert_eq!(opened.opened(), ["https://example.test/external"]);

    // Keyboard and assistive activation run the same callback.
    runtime.handle_event(window_id, key_without_text("Enter"))?;
    runtime.handle_semantics_action(
        window_id,
        link("External").id,
        SemanticsActionRequest::Activate,
    )?;
    assert_eq!(opened.opened(), ["https://example.test/external"; 3]);
    Ok(())
}

#[test]
fn radio_buttons_and_links_name_themselves_the_conventional_way() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .with_child(RadioButton::new("Small").semantic_name("Small size"))
            .with_child(Link::from_url("https://example.test/a").url("https://example.test/b")),
    );
    let output = runtime.render(window_id)?;
    let radio = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioButton)
        .expect("radio semantics present");
    assert_eq!(radio.name.as_deref(), Some("Small size"));
    let link = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Link)
        .expect("link semantics present");
    assert_eq!(link.name.as_deref(), Some("https://example.test/a"));
    assert_eq!(
        link.value,
        Some(SemanticsValue::Text("https://example.test/b".to_string()))
    );
    Ok(())
}

#[test]
fn link_with_empty_url_collapses_out_of_semantics() {
    let output = render(
        SizedBox::new()
            .width(160.0)
            .height(24.0)
            .child(Link::new("Open login", "")),
    );

    assert!(
        output
            .semantics
            .iter()
            .all(|node| node.role != SemanticsRole::Link)
    );
}

#[test]
fn label_measures_wrapped_height_when_width_is_constrained() {
    let output = render(SizedBox::new().width(96.0).child(Label::new(
        "This label should wrap onto multiple lines when its layout width is constrained.",
    )));

    assert!(output.frame.viewport.height > DefaultTheme::default().typography.body_line_height);
}

#[test]
fn wrapped_label_materializes_only_its_final_layout_and_keeps_selection_geometry() {
    let text = "A wrapped selectable label should reuse preparation across its measurement passes.";
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new()
            .width(96.0)
            .child(Label::new(text).selectable(SelectionScope::new())),
    );
    sui_runtime::set_window_scene_statistics_detail_mode(
        window_id,
        sui_runtime::SceneStatisticsDetailMode::Detailed,
    );
    let output = runtime.render(window_id).unwrap();
    let layout = shaped_text_layout_for(&output, text);
    assert!(layout.lines().len() > 1);
    assert_eq!(output.diagnostics.text_caches.runtime_layout.misses, 1);
    assert!(
        layout
            .glyphs()
            .iter()
            .all(|glyph| glyph.origin_y.is_finite())
    );
    assert!(layout.selection_rects(0..text.len()).len() > 1);
    let label = output
        .semantics
        .iter()
        .find(|node| node.name.as_deref() == Some(text))
        .unwrap();
    assert!(label.bounds.height() >= layout.measurement().height);
}

#[test]
fn single_line_label_keeps_long_titles_and_line_breaks_within_one_row() {
    let text = "Validate and finish the Todo app\nalready present in this workspace.";
    let output = render(
        SizedBox::new()
            .width(96.0)
            .child(Label::new(text).single_line(true)),
    );
    let layout = shaped_text_layout_for(&output, &text.replace('\n', " "));
    assert_eq!(layout.lines().len(), 1);
    let label = output
        .semantics
        .iter()
        .find(|node| node.name.as_deref() == Some(text))
        .unwrap();
    assert_eq!(
        label.bounds.height(),
        DefaultTheme::default().typography.body_line_height
    );
    assert_eq!(label.bounds.width(), 96.0);
    let mut clipped = false;
    output.frame.scene.visit_commands(&mut |command| {
        if matches!(command, SceneCommand::PushClip { rect } if *rect == label.bounds) {
            clipped = true;
        }
    });
    assert!(
        clipped,
        "long titles must not paint over neighboring controls"
    );
}

#[test]
fn label_measures_explicit_multiline_text_height() {
    let text = "First line\nSecond line";
    let output = render(Label::new(text));
    let layout = shaped_text_layout_for(&output, text);
    let label = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some(text))
        .expect("label semantics should exist");

    assert_eq!(layout.lines().len(), 2);
    assert!(label.bounds.height() >= layout.measurement().height - 0.01);
    assert!(label.bounds.height() > DefaultTheme::default().typography.body_line_height);
}

#[test]
fn label_centers_explicit_multiline_text_as_a_block() {
    let text = "First line\nSecond line";
    let output = render(
        SizedBox::new()
            .width(180.0)
            .height(96.0)
            .child(Label::new(text)),
    );
    let shaped = first_shaped_text(&output);
    let layout = shaped_text_layout_for(&output, text);
    let expected_origin_y =
        (output.frame.viewport.height - layout.measurement().height).max(0.0) * 0.5;

    assert_eq!(layout.lines().len(), 2);
    assert!(
        (shaped.origin.y - expected_origin_y).abs() < 0.75,
        "multiline label origin should block-center at {expected_origin_y}, got {}",
        shaped.origin.y
    );
}

#[test]
fn label_visual_center_matches_tall_allocation_center() {
    let output = render(
        SizedBox::new()
            .width(160.0)
            .height(48.0)
            .child(Label::new("Body")),
    );
    let text = text_run_for(&output, "Body");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("label text should shape");
    let line = layout
        .lines()
        .first()
        .expect("label text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let allocation_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - allocation_center).abs() < 0.75);
}

#[test]
fn label_preserves_tall_measurement_in_compact_line_box() {
    let mut style = DefaultTheme::default().body_text_style();
    style.font_size = 30.0;
    style.line_height = 10.0;

    let output = render(
        SizedBox::new()
            .width(160.0)
            .height(48.0)
            .child(Label::new("Body").text_style(style.clone())),
    );
    let text = text_run_for(&output, "Body");
    let layout = shaped_text_layout_for(&output, "Body");
    let allocation_center = output.frame.viewport.height * 0.5;

    assert_eq!(text.style.font_size, style.font_size);
    assert_eq!(text.style.line_height, style.line_height);
    assert!(text.rect.height() >= layout.measurement().height - 0.01);
    assert!(text.rect.height() > text.style.line_height);
    assert!((text_run_visual_center(&text) - allocation_center).abs() < 0.75);
}

#[test]
fn label_window_option_keeps_geometric_label_centered() {
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new()
            .width(160.0)
            .height(48.0)
            .child(Label::new("Body")),
    );
    set_window_render_options(
        window_id,
        WindowRenderOptions::new(true, 1.0).with_optical_vertical_text_alignment_enabled(false),
    );
    let output = runtime.render(window_id).unwrap();
    clear_window_render_options(window_id);
    let text = text_run_for(&output, "Body");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("label text should shape");
    let line = layout
        .lines()
        .first()
        .expect("label text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + visual_center(layout.measurement(), false);
    let allocation_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - allocation_center).abs() < 0.75);
}

#[test]
fn button_activates_on_primary_pointer_click() -> Result<()> {
    let activations = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&activations);
    let (mut runtime, window_id) = build_runtime(Button::new("Save").on_press(move || {
        *on_press.borrow_mut() += 1;
    }));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    assert_eq!(*activations.borrow(), 1);

    let output = runtime.render(window_id)?;
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .unwrap();
    assert_eq!(button.name.as_deref(), Some("Save"));
    Ok(())
}

#[test]
fn button_releases_primary_press_on_unlabelled_pointer_up() -> Result<()> {
    let activations = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&activations);
    let (mut runtime, window_id) = build_runtime(Button::new("Save").on_press(move || {
        *on_press.borrow_mut() += 1;
    }));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    let mut up = primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false);
    if let Event::Pointer(pointer) = &mut up {
        pointer.button = None;
    }
    runtime.handle_event(window_id, up)?;

    assert_eq!(*activations.borrow(), 1);
    Ok(())
}

/// A text field above a button, with the ids and centers of both.
fn editor_and_button(
    button: Button,
) -> Result<(
    Runtime,
    sui_core::WindowId,
    (WidgetId, Point),
    (WidgetId, Point),
)> {
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .gap(8.0)
            .with_child(TextInput::new("Notes").value("draft"))
            .with_child(button),
    );
    let output = runtime.render(window_id)?;
    let node = |name: &str| {
        let node = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name} has semantics"));
        (node.id, super::rect_center(node.bounds))
    };
    Ok((runtime, window_id, node("Notes"), node("Bold")))
}

fn click(runtime: &mut Runtime, window_id: sui_core::WindowId, at: Point) -> Result<()> {
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, at, false))
}

#[test]
fn a_button_that_does_not_focus_on_press_leaves_the_editor_focused() -> Result<()> {
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id, (_, editor_at), (_, button_at)) = editor_and_button(
        Button::new("Bold")
            .focus_on_press(false)
            .on_press(move || on_press.set(on_press.get() + 1)),
    )?;
    click(&mut runtime, window_id, editor_at)?;
    let editor = runtime
        .focused_widget(window_id)?
        .expect("the editor focuses");

    click(&mut runtime, window_id, button_at)?;

    assert_eq!(presses.get(), 1);
    assert_eq!(runtime.focused_widget(window_id)?, Some(editor));
    Ok(())
}

#[test]
fn a_button_that_focuses_on_press_takes_focus_from_the_editor() -> Result<()> {
    let (mut runtime, window_id, (_, editor_at), (_, button_at)) =
        editor_and_button(Button::new("Bold"))?;
    click(&mut runtime, window_id, editor_at)?;
    let editor = runtime.focused_widget(window_id)?;

    click(&mut runtime, window_id, button_at)?;

    assert_ne!(runtime.focused_widget(window_id)?, editor);
    Ok(())
}

fn touch(kind: PointerEventKind, at: Point) -> Event {
    let mut event = primary_pointer(kind, at, kind == PointerEventKind::Down);
    if let Event::Pointer(pointer) = &mut event {
        pointer.pointer_kind = PointerKind::Touch;
    }
    event
}

#[test]
fn tapping_a_button_under_an_editor_keeps_the_keyboard_up_until_the_finger_lifts() -> Result<()> {
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id, (editor, editor_at), (button, button_at)) =
        editor_and_button(Button::new("Bold").on_press(move || on_press.set(on_press.get() + 1)))?;
    runtime.handle_event(window_id, touch(PointerEventKind::Down, editor_at))?;
    runtime.handle_event(window_id, touch(PointerEventKind::Up, editor_at))?;
    let keyboard = runtime.render(window_id)?.ime_composition_rect;
    assert!(keyboard.is_some(), "the focused editor shows the keyboard");

    runtime.handle_event(window_id, touch(PointerEventKind::Down, button_at))?;
    let pressed = runtime.render(window_id)?;
    let focused = |id| {
        pressed
            .semantics
            .iter()
            .any(|node| node.id == id && node.state.focused)
    };
    assert!(
        focused(button) && !focused(editor),
        "the press focuses the button"
    );
    assert_eq!(
        pressed.ime_composition_rect, keyboard,
        "the keyboard stays up, so nothing moves under the finger"
    );

    runtime.handle_event(window_id, touch(PointerEventKind::Up, button_at))?;
    assert_eq!(presses.get(), 1);
    assert_eq!(runtime.render(window_id)?.ime_composition_rect, None);
    Ok(())
}

/// Presses a centered button, grows the window as a closing soft keyboard
/// would, which moves the button down, and releases where it was pressed.
/// Returns how many times the button activated.
fn press_across_a_relayout(pointer_kind: PointerKind) -> Result<usize> {
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let mut runtime = Application::new()
        .window(
            WindowBuilder::new()
                .title("Controls")
                .initial_size(Size::new(320.0, 240.0))
                .root(Align::center(
                    Button::new("Create").on_press(move || on_press.set(on_press.get() + 1)),
                )),
        )
        .build()?;
    let window_id = runtime.window_ids()[0];
    let button_bounds = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Create"))
            .expect("the button has semantics")
            .bounds
    };
    let before = button_bounds(&runtime.render(window_id)?);
    let at = super::rect_center(before);
    let pointer = |kind| {
        let mut event = primary_pointer(kind, at, kind == PointerEventKind::Down);
        if let Event::Pointer(pointer) = &mut event {
            pointer.pointer_kind = pointer_kind;
        }
        event
    };

    runtime.handle_event(window_id, pointer(PointerEventKind::Down))?;
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 480.0))),
    )?;
    let after = button_bounds(&runtime.render(window_id)?);
    assert!(
        !after.contains(at),
        "the relayout moves the button from under the pointer"
    );
    runtime.handle_event(window_id, pointer(PointerEventKind::Up))?;
    Ok(presses.get())
}

#[test]
fn a_tap_activates_a_button_that_moved_from_under_the_finger() -> Result<()> {
    assert_eq!(press_across_a_relayout(PointerKind::Touch)?, 1);
    Ok(())
}

#[test]
fn a_click_does_not_activate_a_button_that_moved_from_under_the_pointer() -> Result<()> {
    assert_eq!(press_across_a_relayout(PointerKind::Mouse)?, 0);
    Ok(())
}

#[test]
fn a_button_that_does_not_focus_on_press_is_still_reached_and_pressed_by_keyboard() -> Result<()> {
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id, (_, editor_at), (button, _)) = editor_and_button(
        Button::new("Bold")
            .focus_on_press(false)
            .on_press(move || on_press.set(on_press.get() + 1)),
    )?;
    click(&mut runtime, window_id, editor_at)?;

    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Tab", KeyState::Pressed)),
    )?;
    let output = runtime.render(window_id)?;
    let node = output
        .semantics
        .iter()
        .find(|node| node.id == button)
        .expect("the button has semantics");
    assert!(node.state.focused, "Tab reaches the button");

    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    assert_eq!(presses.get(), 1, "Enter presses it");
    Ok(())
}

#[test]
fn assistive_technology_can_focus_and_activate_a_button_that_does_not_focus_on_press() -> Result<()>
{
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id, (_, editor_at), (button, _)) = editor_and_button(
        Button::new("Bold")
            .focus_on_press(false)
            .on_press(move || on_press.set(on_press.get() + 1)),
    )?;
    let output = runtime.render(window_id)?;
    let node = output
        .semantics
        .iter()
        .find(|node| node.id == button)
        .expect("the button has semantics");
    assert!(node.actions.contains(&SemanticsAction::Focus));
    assert!(node.actions.contains(&SemanticsAction::Activate));

    click(&mut runtime, window_id, editor_at)?;
    let editor = runtime.focused_widget(window_id)?;
    assert!(runtime.handle_semantics_action(
        window_id,
        button,
        SemanticsActionRequest::Activate
    )?);
    assert_eq!(presses.get(), 1);
    assert_eq!(
        runtime.focused_widget(window_id)?,
        editor,
        "activating leaves focus in the editor"
    );

    assert!(runtime.handle_semantics_action(window_id, button, SemanticsActionRequest::Focus)?);
    assert_ne!(
        runtime.focused_widget(window_id)?,
        editor,
        "focusing moves focus"
    );
    Ok(())
}

#[test]
fn an_icon_button_that_does_not_focus_on_press_leaves_the_editor_focused() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .gap(8.0)
            .with_child(TextInput::new("Notes"))
            .with_child(IconButton::new(IconGlyph::Undo, "Undo").focus_on_press(false)),
    );
    let output = runtime.render(window_id)?;
    let center = |name: &str| {
        super::rect_center(
            output
                .semantics
                .iter()
                .find(|node| node.name.as_deref() == Some(name))
                .expect("semantics")
                .bounds,
        )
    };
    let (editor_at, button_at) = (center("Notes"), center("Undo"));
    click(&mut runtime, window_id, editor_at)?;
    let editor = runtime.focused_widget(window_id)?;
    assert!(editor.is_some());

    click(&mut runtime, window_id, button_at)?;

    assert_eq!(runtime.focused_widget(window_id)?, editor);
    Ok(())
}

#[test]
fn a_button_follows_an_observed_enabled_state_on_its_own() -> Result<()> {
    let enabled = Signal::new(false);
    let presses = Rc::new(Cell::new(0));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id) = build_runtime(
        Button::new("Undo")
            .enabled_from(enabled.clone())
            .on_press(move || on_press.set(on_press.get() + 1)),
    );
    let disabled = |runtime: &mut Runtime| -> Result<bool> {
        Ok(runtime
            .render(window_id)?
            .semantics
            .into_iter()
            .find(|node| node.role == SemanticsRole::Button)
            .expect("the button has semantics")
            .state
            .disabled)
    };
    assert!(disabled(&mut runtime)?);

    enabled.set(true);
    runtime.process_reactive_updates();
    assert!(
        !disabled(&mut runtime)?,
        "it repaints when the state changes"
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;
    assert_eq!(presses.get(), 1);
    Ok(())
}

#[test]
fn disabled_button_exposes_semantics_and_ignores_activation() -> Result<()> {
    let activations = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&activations);
    let (mut runtime, window_id) = build_runtime(
        Button::new("Save")
            .enabled(false)
            .on_press(move || *on_press.borrow_mut() += 1),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    assert_eq!(*activations.borrow(), 0);
    let output = runtime.render(window_id)?;
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics should be present");
    assert!(button.state.disabled);
    assert!(button.actions.is_empty());
    Ok(())
}

#[test]
fn button_semantic_name_and_description_override_visible_label() {
    let output = render(
        Button::new("Cancel")
            .semantic_name("Cancel report export")
            .description("Stop the active report export task"),
    );
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics should be present");
    assert_eq!(button.name.as_deref(), Some("Cancel report export"));
    assert_eq!(
        button.description.as_deref(),
        Some("Stop the active report export task")
    );
    let text = text_run_for(&output, "Cancel");
    assert_eq!(text.text, "Cancel");
}

#[test]
fn icon_button_description_is_exposed_to_semantics() {
    let output = render(
        IconButton::new(IconGlyph::Close, "Close activity")
            .description("Hide the runtime activity panel"),
    );
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("icon button semantics should be present");
    assert_eq!(button.name.as_deref(), Some("Close activity"));
    assert_eq!(
        button.description.as_deref(),
        Some("Hide the runtime activity panel")
    );
}

#[test]
fn button_appearance_and_tone_resolve_without_theme_remapping() {
    let theme = DefaultTheme::default();
    let danger = theme.semantic_tone_color(SemanticTone::Danger);
    let outline = Button::new("Delete")
        .theme(theme)
        .appearance(ButtonAppearance::Outline)
        .tone(SemanticTone::Danger)
        .resolved_visuals(false);

    assert_eq!(outline.background, Color::TRANSPARENT);
    assert_eq!(outline.border, theme.palette.danger_border);
    assert_eq!(outline.label_color, theme.palette.danger_soft_text);
    assert_ne!(
        outline.label_color, danger,
        "outline ink stays legible on the panel"
    );

    let tonal = Button::new("Retry")
        .theme(theme)
        .appearance(ButtonAppearance::Tonal)
        .tone(SemanticTone::Warning)
        .resolved_visuals(false);
    let (soft_fill, soft_text) = theme.semantic_tone_soft_colors(SemanticTone::Warning);
    assert_eq!(tonal.background, soft_fill);
    assert_eq!(tonal.label_color, soft_text);
}

#[test]
fn button_defaults_are_quiet_and_explicit_action_helpers_are_filled() {
    let theme = DefaultTheme::default();
    assert_eq!(ButtonAppearance::default(), ButtonAppearance::Tonal);

    let ordinary = Button::new("More options").theme(theme);
    assert_eq!(ordinary.appearance, ButtonAppearance::Tonal);
    assert_eq!(ordinary.tone, SemanticTone::Neutral);
    let ordinary_visuals = ordinary.resolved_visuals(false);
    assert_eq!(ordinary_visuals.background, theme.palette.button);
    assert_eq!(ordinary_visuals.border, theme.palette.button_border);
    assert_eq!(
        ordinary_visuals.label_color, theme.palette.text,
        "ordinary buttons use full-strength ink so they never read as disabled"
    );

    let primary = Button::primary("Save").theme(theme);
    assert_eq!(primary.appearance, ButtonAppearance::Filled);
    assert_eq!(primary.tone, SemanticTone::Accent);
    assert_eq!(
        primary.resolved_visuals(false).background,
        theme.palette.accent
    );

    let danger = Button::danger("Delete").theme(theme);
    assert_eq!(danger.appearance, ButtonAppearance::Filled);
    assert_eq!(danger.tone, SemanticTone::Danger);
    assert_eq!(
        danger.resolved_visuals(false).background,
        theme.semantic_tone_color(SemanticTone::Danger)
    );

    let overridden = Button::new("Retry")
        .primary_action()
        .appearance(ButtonAppearance::Ghost)
        .tone(SemanticTone::Warning);
    assert_eq!(overridden.appearance, ButtonAppearance::Ghost);
    assert_eq!(overridden.tone, SemanticTone::Warning);
}

#[test]
fn choice_controls_are_plain_by_default_and_framed_on_request() {
    let theme = DefaultTheme::default();
    let checkbox = Checkbox::new("Visible");
    let switch = Switch::new("Wifi");
    let radio = RadioButton::new("Automatic");
    assert_eq!(checkbox.appearance, ChoiceAppearance::Plain);
    assert_eq!(switch.appearance, ChoiceAppearance::Plain);
    assert_eq!(radio.appearance, ChoiceAppearance::Plain);

    for output in [render(checkbox), render(switch), render(radio)] {
        assert!(
            !solid_fill_colors(&output).contains(&theme.palette.control),
            "plain choice rows should not paint the permanent control fill"
        );
    }

    for output in [
        render(Checkbox::new("Visible").framed()),
        render(Switch::new("Wifi").appearance(ChoiceAppearance::Framed)),
        render(RadioButton::new("Automatic").framed()),
    ] {
        assert!(
            solid_fill_colors(&output).contains(&theme.palette.button),
            "framed choice rows use the neutral button face"
        );
        assert!(
            solid_stroke_colors(&output).contains(&theme.palette.button_border),
            "framed choice rows use the neutral button outline"
        );
    }
}

#[test]
fn plain_choice_row_reveals_soft_hover_wash() -> Result<()> {
    let theme = DefaultTheme::default();
    let expected_wash = super::choice_frame_visuals(
        &theme,
        ChoiceAppearance::Plain,
        theme.palette.control,
        theme.palette.border,
        theme.interaction.hover_blend,
        0.0,
        0.0,
    )
    .background;
    let (mut runtime, window_id) = build_runtime(Checkbox::new("Visible"));

    let rest = runtime.render(window_id)?;
    assert!(!solid_fill_colors(&rest).contains(&expected_wash));
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(10.0, 10.0), false),
    )?;
    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);

    let hovered = runtime.render(window_id)?;
    assert!(solid_fill_colors(&hovered).contains(&expected_wash));
    Ok(())
}

#[test]
fn plain_choice_row_focus_wash_fades_without_black_rgb_flash() {
    let theme = DefaultTheme::default();
    let mid = super::choice_frame_visuals(
        &theme,
        ChoiceAppearance::Plain,
        theme.palette.control,
        theme.palette.border,
        0.0,
        0.0,
        0.5,
    )
    .background;
    let settled = super::choice_frame_visuals(
        &theme,
        ChoiceAppearance::Plain,
        theme.palette.control,
        theme.palette.border,
        0.0,
        0.0,
        1.0,
    )
    .background;

    assert!(mid.alpha > 0.0 && mid.alpha < settled.alpha);
    assert_color_approx_eq(mid.with_alpha(settled.alpha), settled);
    assert!(
        mid.red + mid.green + mid.blue > 0.3,
        "the wash keeps its hue while fading instead of interpolating through black"
    );
}

#[test]
fn icon_button_appearance_and_tone_use_semantic_tokens() {
    let theme = DefaultTheme::default();
    let output = render(IconButtonPaintFixture {
        theme,
        style: IconButtonPaint::new()
            .appearance(ButtonAppearance::Ghost)
            .tone(SemanticTone::Danger)
            .hovered(true),
    });
    let (soft_fill, _) = theme.semantic_tone_soft_colors(SemanticTone::Danger);
    let expected = super::mix_color(Color::TRANSPARENT, soft_fill, theme.interaction.hover_blend);
    assert_color_approx_eq(solid_fill_colors(&output)[0], expected);
    assert!(
        non_tabler_stroke_colors(&output)
            .iter()
            .all(|color| color.alpha <= f32::EPSILON)
    );
}

#[test]
fn bare_text_editors_leave_chrome_to_their_container() {
    let framed = render(TextArea::new("Notes").value("Body"));
    let bare = render(
        TextArea::new("Notes")
            .appearance(FieldAppearance::Bare)
            .value("Body"),
    );
    assert!(!solid_fill_colors(&framed).is_empty());
    assert!(!solid_stroke_colors(&framed).is_empty());
    assert!(solid_fill_colors(&bare).is_empty());
    assert!(solid_stroke_colors(&bare).is_empty());

    let bare_input = render(TextInput::new("Search").bare().value("query"));
    assert!(solid_fill_colors(&bare_input).is_empty());
    assert!(solid_stroke_colors(&bare_input).is_empty());
}

#[test]
fn disabled_button_label_uses_disabled_text() {
    let theme = DefaultTheme::default();
    let output = render(Button::new("Save").enabled(false).theme(theme));
    let text = text_run_for(&output, "Save");

    assert_eq!(text.style.color, theme.palette.text_disabled);
}

#[test]
fn button_cached_label_uses_visual_color_without_changing_layout_metrics() {
    let text_color = Color::rgba(0.18, 0.42, 0.91, 1.0);
    let output = render(Button::new("Apply").text_style(TextStyle {
        font_size: 17.0,
        line_height: 29.0,
        color: text_color,
        ..TextStyle::default()
    }));

    let shaped = first_shaped_text(&output);
    let layout = shaped
        .resolve(output.frame.text_layout_registry.as_ref())
        .expect("button label layout should resolve");

    assert_eq!(layout.style().font_size, 17.0);
    assert_eq!(layout.style().line_height, 29.0);
    assert_eq!(layout.style().color, text_color);
    assert_eq!(shaped.color_override, Some(text_color));
}

#[test]
fn button_reads_fresh_theme_metrics_once_per_measure() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let mut button = Button::new("OK").theme_when(move || {
        count.set(count.get() + 1);
        let mut theme = DefaultTheme::default();
        theme.metrics.button_min_width = 200.0 + count.get() as f32;
        theme
    });
    let mut ctx = MeasureCtx::with_layout(
        sui_core::WindowId::new(1),
        WidgetId::new(1),
        Rect::ZERO,
        sui_layout::LayoutContext::new(
            sui_core::DpiInfo::default(),
            std::sync::Arc::new(TextSystem::new()),
            std::sync::Arc::new(FontRegistry::new()),
            std::sync::Arc::new(sui_scene::ImageRegistry::new()),
        ),
    );
    assert_eq!(
        button.measure_size(&mut ctx, Constraints::UNBOUNDED).width,
        201.0
    );
    assert_eq!(
        button.measure(&mut ctx, Constraints::UNBOUNDED).width,
        202.0
    );
    assert_eq!(calls.get(), 2);
}

#[test]
fn button_size_probes_match_commit_without_pinning_or_replacing_a_layout() {
    use std::sync::Arc;
    let system = Arc::new(TextSystem::new());
    let mut ctx = MeasureCtx::with_layout(
        sui_core::WindowId::new(1),
        WidgetId::new(1),
        Rect::ZERO,
        sui_layout::LayoutContext::new(
            sui_core::DpiInfo::default(),
            Arc::clone(&system),
            Arc::new(FontRegistry::new()),
            Arc::new(sui_scene::ImageRegistry::new()),
        ),
    );
    for label in ["", "Save", "Two\nlines", "文件 e\u{301}"] {
        let mut button = Button::new(label).icon(IconGlyph::Download).min_width(12.0);
        let before = system.text_layout_registry().len();
        let probe = button.measure_size(&mut ctx, Constraints::UNBOUNDED);
        assert_eq!(system.text_layout_registry().len(), before);
        assert!(button.label_layout.is_none());
        assert_eq!(button.measure(&mut ctx, Constraints::UNBOUNDED), probe);
        let saved = button.label_layout.clone().unwrap();
        button.set_label("Longer replacement");
        let narrow = Constraints::new(Size::ZERO, Size::new(42.0, 32.0));
        let probe = button.measure_size(&mut ctx, narrow);
        assert_eq!(button.label_layout.as_ref(), Some(&saved));
        assert_eq!(
            system.text_layout_registry().get(saved.handle()),
            Some(saved.layout())
        );
        assert_eq!(button.measure(&mut ctx, narrow), probe);
    }
}

#[test]
fn button_measurement_and_paint_share_one_layout_across_resize() {
    let (mut runtime, window_id) = build_runtime(Button::new("Apply office e\u{301}"));
    sui_runtime::set_window_scene_statistics_detail_mode(
        window_id,
        sui_runtime::SceneStatisticsDetailMode::Detailed,
    );
    let first = runtime.render(window_id).unwrap();
    let first_text = first_shaped_text(&first);
    let first_layout = first_text
        .resolve(first.frame.text_layout_registry.as_ref())
        .unwrap();
    assert_eq!(first.diagnostics.text_caches.runtime_layout.misses, 1);
    let before = (first_text.layout_handle, first_text.layout_version);
    runtime
        .handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(500.0, 120.0))),
        )
        .unwrap();
    let resized = runtime.render(window_id).unwrap();
    let resized_text = first_shaped_text(&resized);
    let resized_layout = resized_text
        .resolve(resized.frame.text_layout_registry.as_ref())
        .unwrap();
    assert_eq!(
        (resized_text.layout_handle, resized_text.layout_version),
        before
    );
    assert_eq!(first_layout.measurement(), resized_layout.measurement());
    assert_eq!(resized.diagnostics.text_caches.runtime_layout.misses, 1);
}

#[test]
fn button_with_icon_keeps_label_semantics_and_paints_icon() {
    let plain = render(Button::new("Export").min_width(96.0));
    let with_icon = render_isolated(
        Button::new("Export")
            .icon(IconGlyph::Download)
            .min_width(96.0),
    );

    let button = with_icon
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics should exist");
    assert_eq!(button.name.as_deref(), Some("Export"));
    assert!(
        with_icon.frame.scene.commands().len() > plain.frame.scene.commands().len(),
        "icon button should add visible icon ink"
    );
    let icon_rect = first_icon_rect(&with_icon, IconGlyph::Download);
    let text = text_run_for(&with_icon, "Export");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("button label should shape");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let label_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let icon_center = icon_rect.y() + (icon_rect.height() * 0.5);

    assert!((label_visual_center - icon_center).abs() < 0.75);
}

#[test]
fn button_with_icon_preserves_tall_label_measurement_and_icon_centering() {
    let text_style = TextStyle {
        font_size: 28.0,
        line_height: 12.0,
        color: Color::rgba(0.95, 0.98, 1.0, 1.0),
        ..TextStyle::default()
    };
    let output = render_isolated(
        Button::new("Export")
            .icon(IconGlyph::Download)
            .text_style(text_style.clone())
            .min_width(220.0)
            .min_height(64.0),
    );
    let icon_rect = first_icon_rect(&output, IconGlyph::Download);
    let text = text_run_for(&output, "Export");
    let layout = shaped_text_layout_for(&output, "Export");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let label_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let icon_center = icon_rect.y() + (icon_rect.height() * 0.5);
    let control_center = output.frame.viewport.height * 0.5;

    assert_eq!(text.style.font_size, text_style.font_size);
    assert_eq!(text.style.line_height, text_style.line_height);
    assert!(text.rect.height() >= layout.measurement().height - 0.01);
    assert!(text.rect.height() > text.style.line_height);
    assert!((label_visual_center - icon_center).abs() < 0.75);
    assert!((label_visual_center - control_center).abs() < 0.75);
}

#[test]
fn disabled_icon_button_exposes_semantics_and_ignores_activation() -> Result<()> {
    let activations = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&activations);
    let (mut runtime, window_id) = build_runtime(
        IconButton::new(IconGlyph::Add, "Add")
            .enabled(false)
            .on_press(move || *on_press.borrow_mut() += 1),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    assert_eq!(*activations.borrow(), 0);
    let output = runtime.render(window_id)?;
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("icon button semantics should be present");
    assert!(button.state.disabled);
    assert!(button.actions.is_empty());
    Ok(())
}

#[test]
fn icon_button_size_made_from_the_theme_follows_the_theme() {
    use crate::theme_scope_testing::{assert_paints_like, assert_paints_like_after};

    fn search() -> IconButton {
        IconButton::new(IconGlyph::Search, "Search")
    }
    let compact = DefaultTheme::compact();
    let touch = DefaultTheme::touch();
    assert!(
        touch.metrics.touch_target_size > touch.metrics.icon_button_size,
        "the touch target is larger than the button, so its size shows"
    );

    assert_paints_like(
        "a button sized from the theme set on it",
        search()
            .theme(touch)
            .size_with_theme(|theme| theme.metrics.touch_target_size),
        search().theme(touch).size(touch.metrics.touch_target_size),
    );

    let theme = Signal::new(compact);
    let change = theme.clone();
    assert_paints_like_after(
        "a button sized from the theme it inherits, after that theme changed",
        crate::ThemeScope::new(
            theme,
            search().size_with_theme(|theme| theme.metrics.touch_target_size),
        ),
        move || {
            change.set(touch);
        },
        crate::ThemeScope::fixed(touch, search().size(touch.metrics.touch_target_size)),
    );
}

#[test]
fn density_modes_resize_core_controls() {
    let compact = DefaultTheme::compact();
    let touch = DefaultTheme::touch();

    assert!(
        render(Button::new("Density").theme(compact))
            .frame
            .viewport
            .height
            < render(Button::new("Density").theme(touch))
                .frame
                .viewport
                .height
    );
    assert!(
        render(IconButton::new(IconGlyph::Search, "Search").theme(compact))
            .frame
            .viewport
            .width
            < render(IconButton::new(IconGlyph::Search, "Search").theme(touch))
                .frame
                .viewport
                .width
    );
    assert!(
        render(TextInput::new("Name").theme(compact))
            .frame
            .viewport
            .height
            < render(TextInput::new("Name").theme(touch))
                .frame
                .viewport
                .height
    );
    assert!(
        render(TextArea::new("Notes").theme(compact))
            .frame
            .viewport
            .height
            < render(TextArea::new("Notes").theme(touch))
                .frame
                .viewport
                .height
    );
    assert!(
        render(Checkbox::new("Visible").theme(compact))
            .frame
            .viewport
            .height
            < render(Checkbox::new("Visible").theme(touch))
                .frame
                .viewport
                .height
    );
    assert!(
        render(Switch::new("Enabled").theme(compact))
            .frame
            .viewport
            .height
            < render(Switch::new("Enabled").theme(touch))
                .frame
                .viewport
                .height
    );
    assert!(
        render(Slider::new("Opacity").theme(compact))
            .frame
            .viewport
            .height
            < render(Slider::new("Opacity").theme(touch))
                .frame
                .viewport
                .height
    );
}

#[test]
fn button_hover_animation_advances_over_multiple_frames() -> Result<()> {
    let theme = DefaultTheme::default();
    let rest_background = super::semantic_button_visuals(
        &theme,
        ButtonAppearance::Tonal,
        SemanticTone::Neutral,
        true,
        0.0,
        0.0,
    )
    .background;
    let settled_background = super::semantic_button_visuals(
        &theme,
        ButtonAppearance::Tonal,
        SemanticTone::Neutral,
        true,
        1.0,
        0.0,
    )
    .background;
    let (mut runtime, window_id) = build_runtime(Button::new("Hover"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    let mid_background = solid_fill_colors(&mid)[0];
    assert_ne!(mid_background, rest_background);
    assert_ne!(mid_background, settled_background);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    let end_background = solid_fill_colors(&end)[0];
    assert_eq!(end_background, settled_background);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn button_press_changes_color_without_moving_content() -> Result<()> {
    let mut theme = DefaultTheme::default();
    theme.interaction.pressed_offset = 7.0;
    let (mut runtime, window_id) =
        build_runtime(Button::new("Press").icon(IconGlyph::Brush).theme(theme));
    let rest = runtime.render(window_id)?;
    let rest_background = solid_fill_colors(&rest)[0];
    let rest_label = text_run_for(&rest, "Press").rect;
    let rest_icon = first_icon_rect(&rest, IconGlyph::Brush);
    let point = Point::new(12.0, 12.0);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;
    runtime.tick(press_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);

    let pressed = runtime.render(window_id)?;
    assert_ne!(solid_fill_colors(&pressed)[0], rest_background);
    assert_eq!(text_run_for(&pressed, "Press").rect, rest_label);
    assert_eq!(first_icon_rect(&pressed, IconGlyph::Brush), rest_icon);
    Ok(())
}

#[test]
fn a_disabled_input_ignores_input_until_an_observable_enables_it() -> Result<()> {
    let changes = Rc::new(Cell::new(0));
    let on_change = Rc::clone(&changes);
    let enabled = Signal::named("checkbox enabled", false);
    let (mut runtime, window_id) = build_runtime(
        Checkbox::new("Visible")
            .enabled_from(enabled.clone())
            .on_change(move |_| on_change.set(on_change.get() + 1)),
    );
    let checkbox = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::CheckBox)
            .cloned()
            .expect("checkbox semantics present")
    };

    let disabled = checkbox(&runtime.render(window_id)?);
    assert!(disabled.state.disabled);
    assert!(disabled.actions.is_empty());
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    assert_eq!(changes.get(), 0, "a disabled checkbox ignores clicks");

    enabled.set(true);
    let enabled_node = checkbox(&runtime.render(window_id)?);
    assert!(!enabled_node.state.disabled);
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    assert_eq!(changes.get(), 1);
    Ok(())
}

#[test]
fn disabled_inputs_draw_their_text_in_the_disabled_ink() {
    let theme = DefaultTheme::default();
    for output in [
        render(Checkbox::new("Visible").enabled(false)),
        render(Switch::new("Wifi").enabled(false)),
        render(RadioButton::new("Automatic").enabled(false)),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            first_text_run(&output.1).style.color,
            theme.palette.text_disabled,
            "control {}",
            output.0
        );
    }
    let field = render(TextInput::new("Name").value("Ada").enabled(false));
    assert!(
        text_run_for(&field, "Ada").style.color == theme.palette.text_disabled
            || draws_text_in(&field, theme.palette.text_disabled),
        "a disabled field draws its text in the disabled ink"
    );
}

/// Whether `output` draws any text in `color`, including retained layouts
/// drawn with a color override.
fn draws_text_in(output: &RenderOutput, color: Color) -> bool {
    let mut found = false;
    output.frame.scene.visit_commands(&mut |command| {
        if format!("{command:?}").contains(&format!("{color:?}")) {
            found = true;
        }
    });
    found
}

#[test]
fn a_disabled_button_draws_its_label_as_an_enabled_one_does() {
    // A button is as wide as its label and its padding. A disabled one lays
    // the label out again in what is left when the padding comes off, where
    // a rounding step must not wrap it.
    const LABEL: &str = "Export all selected layers";
    for icon in [false, true] {
        // Sizes off the eighths of a pixel, where label widths use every bit.
        for step in 0..120 {
            let mut theme = DefaultTheme::default();
            let size = 9.0 + step as f32 * 0.13;
            theme.typography.body_font_size = size;
            let drawn = |enabled: bool| {
                let mut button = Button::new(LABEL).theme(theme).enabled(enabled);
                if icon {
                    button = button.icon(IconGlyph::Search);
                }
                let output = render(button);
                (
                    shaped_text_origin_for(&output, LABEL),
                    shaped_text_layout_for(&output, LABEL).lines().len(),
                    text_run_for(&output, LABEL).style.color,
                )
            };
            let (origin, lines, color) = drawn(true);
            let (disabled_origin, disabled_lines, disabled_color) = drawn(false);
            let case = format!("at {size} px, icon: {icon}");
            assert_eq!(lines, 1, "{case}");
            assert_eq!(disabled_lines, 1, "{case}");
            assert_eq!(disabled_origin, origin, "{case}");
            assert_ne!(disabled_color, color, "{case}");
        }
    }
}

#[test]
fn a_button_label_with_a_line_break_shows_all_its_lines() {
    const LABEL: &str = "Export\nall selected layers";
    for icon in [false, true] {
        // Where the label is drawn, the slot it is clipped to, the top and
        // bottom of each of its lines, and the middle of each from left to
        // right.
        let drawn = |enabled: bool| {
            let mut button = Button::new(LABEL).enabled(enabled);
            if icon {
                button = button.icon(IconGlyph::Search);
            }
            let output = render(button);
            let origin = shaped_text_origin_for(&output, LABEL);
            let layout = shaped_text_layout_for(&output, LABEL);
            let lines = layout
                .lines()
                .iter()
                .map(|line| (origin.y + line.rect.y(), origin.y + line.rect.max_y()))
                .collect::<Vec<_>>();
            let middles = layout
                .lines()
                .iter()
                .map(|line| {
                    let clusters = &layout.clusters()[line.cluster_range.clone()];
                    let left = clusters.iter().map(|cluster| cluster.rect.x());
                    let right = clusters.iter().map(|cluster| cluster.rect.max_x());
                    origin.x
                        + (left.fold(f32::INFINITY, f32::min)
                            + right.fold(f32::NEG_INFINITY, f32::max))
                            * 0.5
                })
                .collect::<Vec<_>>();
            (origin, draw_clip_rect_for(&output, LABEL), lines, middles)
        };
        let (origin, slot, lines, middles) = drawn(true);
        let case = format!("icon: {icon}");
        assert_eq!(lines.len(), 2, "{case}");
        // The button is as tall as its two lines, and both are inside it.
        for (top, bottom) in &lines {
            assert!(
                *top >= slot.y() - 0.01 && *bottom <= slot.max_y() + 0.01,
                "{case}: a line from {top} to {bottom} in {slot:?}"
            );
        }
        // The lines are centered as a block.
        assert_close(
            (lines[0].0 + lines[1].1) * 0.5,
            super::rect_center(slot).y,
            "the middle of the two lines",
        );
        // Beside an icon the lines start at the same place. Without one,
        // each line is centered in the button.
        if !icon {
            for middle in &middles {
                assert_close(*middle, super::rect_center(slot).x, "the middle of a line");
            }
        }
        // A disabled button draws them where an enabled one does.
        let (disabled_origin, disabled_slot, disabled_lines, disabled_middles) = drawn(false);
        assert_eq!(disabled_origin, origin, "{case}");
        assert_eq!(disabled_slot, slot, "{case}");
        assert_eq!(disabled_lines, lines, "{case}");
        assert_eq!(disabled_middles, middles, "{case}");
    }
}

#[test]
fn a_button_label_with_a_line_break_shows_all_its_lines_at_every_line_height() {
    // The slot is the button less its padding, which can come out a few
    // millionths lower than the two lines the button was measured for. That
    // must not put the second line below the bottom edge.
    const LABEL: &str = "Export\nall layers";
    let theme = DefaultTheme::comfortable();
    // Line heights that are no whole numbers: 15.6 for 12 px text is one
    // that came out too low.
    for size in 9..=24 {
        let size = size as f32;
        for factor in [1.2, 1.3, 1.45] {
            let style = TextStyle {
                font_size: size,
                line_height: size * factor,
                ..theme.button_text_style()
            };
            for enabled in [true, false] {
                let output = render(
                    Button::new(LABEL)
                        .theme(theme)
                        .text_style(style.clone())
                        .min_height(0.0)
                        .enabled(enabled),
                );
                let case = format!(
                    "{size} px with lines {} high, enabled: {enabled}",
                    style.line_height
                );
                let origin = shaped_text_origin_for(&output, LABEL);
                let slot = draw_clip_rect_for(&output, LABEL);
                let layout = shaped_text_layout_for(&output, LABEL);
                assert_eq!(layout.lines().len(), 2, "{case}");
                for line in layout.lines() {
                    let (top, bottom) = (origin.y + line.rect.y(), origin.y + line.rect.max_y());
                    assert!(
                        top >= slot.y() - 0.01 && bottom <= slot.max_y() + 0.01,
                        "{case}: a line from {top} to {bottom} in {slot:?}"
                    );
                }
            }
        }
    }
}

/// A root that gives a button a size of its choice and notes the first
/// baseline the button reports for it.
struct BaselineOfButton {
    button: Button,
    width: Option<f32>,
    height: Option<f32>,
    reported: Rc<Cell<Option<f32>>>,
}

impl Widget for BaselineOfButton {
    fn measure(&mut self, ctx: &mut MeasureCtx, _constraints: Constraints) -> Size {
        let size = self.button.measure(
            ctx,
            Constraints::new(
                Size::new(self.width.unwrap_or(0.0), self.height.unwrap_or(0.0)),
                Size::new(
                    self.width.unwrap_or(f32::INFINITY),
                    self.height.unwrap_or(f32::INFINITY),
                ),
            ),
        );
        self.reported.set(self.button.first_baseline(ctx, size));
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.button.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.button.paint(ctx);
    }
}

#[test]
fn a_button_reports_the_baseline_of_the_first_line_it_draws() {
    const ONE: &str = "Export";
    const TWO: &str = "Export\nall selected layers";
    // A line break at the end adds a line with no text on it.
    const ENDS_IN_BREAK: &str = "Save\n";
    // The label, the width and height the button is given where they are not
    // its own, and whether a disabled button is in the table as well.
    let cases = [
        (ONE, None, None, true),
        (ONE, None, Some(96.0), true),
        (TWO, None, None, true),
        (TWO, None, Some(140.0), true),
        // Narrower than its label, which wraps it to three lines.
        (TWO, Some(110.0), None, true),
        (TWO, Some(110.0), Some(140.0), true),
        // An enabled button draws this label by its one line of text. A
        // disabled one draws both lines as a block and reports the baseline
        // of one centered line, as it did in 0.9.0.
        (ENDS_IN_BREAK, None, None, false),
        (ENDS_IN_BREAK, None, Some(96.0), false),
    ];
    for (label, width, height, disabled_too) in cases {
        for icon in [false, true] {
            for enabled in [true, false] {
                if !enabled && !disabled_too {
                    continue;
                }
                let mut button = Button::new(label).enabled(enabled);
                if icon {
                    button = button.icon(IconGlyph::Search);
                }
                let reported = Rc::new(Cell::new(None));
                let output = render(BaselineOfButton {
                    button,
                    width,
                    height,
                    reported: Rc::clone(&reported),
                });
                let case = format!(
                    "{label:?} in {width:?} by {height:?}, enabled: {enabled}, icon: {icon}"
                );
                let reported = reported
                    .get()
                    .unwrap_or_else(|| panic!("{case}: a baseline"));
                let drawn = drawn_baseline(&output, label);
                assert!(
                    (reported - drawn).abs() < 0.01,
                    "{case}: reports {reported} and draws its first line at {drawn}"
                );
            }
        }
    }
}

#[test]
fn a_disabled_text_field_cannot_take_focus() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").enabled(false));
    let _ = runtime.render(window_id)?;
    click(&mut runtime, window_id, Point::new(20.0, 16.0))?;
    let output = runtime.render(window_id)?;
    let field = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics present");
    assert!(field.state.disabled);
    assert!(!field.state.focused);
    assert!(field.actions.is_empty());
    Ok(())
}

#[test]
fn checked_from_follows_its_observable() -> Result<()> {
    let checked = Signal::named("switch checked", false);
    let (mut runtime, window_id) = build_runtime(Switch::new("Wifi").checked_from(checked.clone()));
    let state = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Switch)
            .and_then(|node| node.state.checked)
    };
    assert_eq!(
        state(&runtime.render(window_id)?),
        Some(sui_core::ToggleState::Unchecked)
    );
    checked.set(true);
    assert_eq!(
        state(&runtime.render(window_id)?),
        Some(sui_core::ToggleState::Checked)
    );
    Ok(())
}

#[test]
fn flags_take_a_bool() {
    assert!(TextInput::new("Name").read_only(true).is_read_only());
    assert!(
        !TextInput::new("Name")
            .read_only(true)
            .read_only(false)
            .is_read_only()
    );
    assert!(!PasswordInput::new("Secret").enabled(false).is_enabled());
}

#[test]
fn two_state_inputs_report_changes_through_on_change_and_its_ctx_twin() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let with_ctx = Rc::new(RefCell::new(Vec::new()));
    let (on_change, on_change_ctx) = (Rc::clone(&changes), Rc::clone(&with_ctx));
    let (mut runtime, window_id) = build_runtime(
        Switch::new("Wifi")
            .checked(true)
            .on_change(move |checked| on_change.borrow_mut().push(checked))
            .on_change_with_ctx(move |ctx, checked| {
                ctx.request_paint();
                on_change_ctx.borrow_mut().push(checked);
            }),
    );
    let _ = runtime.render(window_id)?;
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    assert_eq!(*changes.borrow(), [false, true]);
    assert_eq!(*with_ctx.borrow(), [false, true]);
    Ok(())
}

#[test]
fn a_radio_button_reports_a_change_only_when_it_becomes_checked() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        RadioButton::new("Automatic")
            .on_change(move |checked| on_change.borrow_mut().push(checked)),
    );
    let _ = runtime.render(window_id)?;
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    click(&mut runtime, window_id, Point::new(12.0, 12.0))?;
    // Clicking a checked radio button again is not a change.
    assert_eq!(*changes.borrow(), [true]);
    Ok(())
}

#[test]
fn switch_thumb_animation_tracks_progress_and_completion() -> Result<()> {
    let theme = slow_toggle_theme();
    let toggle_time = theme.motion.toggle_duration();
    let (mut runtime, window_id) = build_runtime(Switch::new("Wifi").theme(theme));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(toggle_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(toggle_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);

    let output = runtime.render(window_id)?;
    let switch = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Switch)
        .unwrap();
    assert_eq!(switch.state.checked, Some(sui_core::ToggleState::Checked));
    Ok(())
}

#[test]
fn switch_track_hover_and_press_use_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let hover_time = hover_duration();
    let press_time = press_duration();
    let (mut runtime, window_id) = build_runtime(Switch::new("Wifi").checked(true));

    let _ = runtime.render(window_id)?;
    let point = Point::new(12.0, 12.0);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, point, false),
    )?;

    runtime.tick(hover_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_hover = runtime.render(window_id)?;
    let mid_hover_track = solid_fill_colors(&mid_hover)[1];
    let settled_hover_track = super::mix_color(
        theme.palette.accent,
        theme.palette.accent_hover,
        theme.interaction.hover_blend,
    );
    assert_ne!(mid_hover_track, theme.palette.accent);
    assert_ne!(mid_hover_track, settled_hover_track);

    runtime.tick(hover_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let hover = runtime.render(window_id)?;
    assert_eq!(solid_fill_colors(&hover)[1], settled_hover_track);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;

    runtime.tick(hover_time + (press_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_press = runtime.render(window_id)?;
    let mid_press_track = solid_fill_colors(&mid_press)[1];
    let settled_press_track = super::mix_color(
        settled_hover_track,
        theme.palette.accent_pressed,
        theme.interaction.pressed_blend,
    );
    assert_ne!(mid_press_track, settled_hover_track);
    assert_ne!(mid_press_track, settled_press_track);

    runtime.tick(hover_time + press_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let press = runtime.render(window_id)?;
    assert_eq!(solid_fill_colors(&press)[1], settled_press_track);
    Ok(())
}

#[test]
fn slider_thumb_hover_animation_requests_followup_frames_until_complete() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(Slider::new("Gain"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(32.0, 16.0), false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn select_header_hover_animation_uses_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) =
        build_runtime(Select::new("Mode").placeholder("Choose mode").options([
            "Automatic",
            "Linear",
            "Gamma",
        ]));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    // Mesh selects are dressed fields: the well stays on the field token
    // while hover animates the border toward border_hover.
    assert!(solid_fill_colors(&mid).contains(&theme.palette.field));
    let mid_strokes = solid_stroke_colors(&mid);
    assert!(!mid_strokes.contains(&theme.palette.border));
    assert!(!mid_strokes.contains(&theme.palette.border_hover));
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    assert!(solid_fill_colors(&end).contains(&theme.palette.field));
    assert!(solid_stroke_colors(&end).contains(&theme.palette.border_hover));
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn expanded_select_option_hover_animation_uses_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Automatic", "Linear", "Gamma"])
            .selected(2),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let entrance_time = entrance_duration();
    let hover_time = hover_duration();
    runtime.tick(entrance_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let expanded = runtime.render(window_id)?;
    let select = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after expand");
    let menu = overlay_layer_descriptor(&expanded).expect("select menu overlay present");
    let menu_owner = overlay_layer_owner(&expanded).expect("select menu overlay owner");
    let option_point = Point::new(
        menu.bounds.x() + 20.0,
        menu.bounds.y() + (select.bounds.height() * 0.5),
    );
    let menu_node = runtime
        .widget_graph(window_id)?
        .nodes
        .into_iter()
        .find(|node| node.id == menu_owner)
        .expect("menu surface in widget graph");
    assert!(
        menu_node.geometry.input_bounds.contains(option_point),
        "option point {option_point:?} should hit menu input bounds {:?}",
        menu_node.geometry.input_bounds
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, option_point, false),
    )?;

    runtime.tick(entrance_time + (hover_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    let mid_fills = solid_fill_colors(&mid);
    assert!(
        !mid_fills.contains(&theme.palette.control_hover),
        "expanded select option hover should not snap directly to the settled hover token"
    );
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    // Allow a tiny margin because opening the managed overlay can schedule
    // an independent focus-frame at the same timestamp as the menu reveal.
    runtime.tick(entrance_time + hover_time + 0.001);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let settled = runtime.render(window_id)?;
    let settled_fills = solid_fill_colors(&settled);
    assert!(
        settled_fills.contains(&theme.palette.control_hover),
        "expanded select option hover should settle to the theme hover token; fills={settled_fills:?}, expected={:?}",
        theme.palette.control_hover
    );
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn number_input_stepper_press_animation_uses_theme_motion() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new()
            .width(180.0)
            .child(NumberInput::new("Gamma").value(1.0)),
    );

    let initial = runtime.render(window_id)?;
    let spin = initial
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("number input semantics present")
        .bounds;
    let stepper_point = Point::new(spin.max_x() - 8.0, spin.y() + (spin.height() * 0.25));
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, stepper_point, false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, stepper_point, true),
    )?;
    let press_mid_time = (hover_duration() * 0.5) + (press_duration() * 0.5);
    runtime.tick(press_mid_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, stepper_point, false),
    )?;
    runtime.tick(press_mid_time + focus_duration() + press_duration() + 0.01);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);

    let output = runtime.render(window_id)?;
    let spin = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("number input semantics present after stepper press");
    assert_eq!(
        spin.value,
        Some(SemanticsValue::Range {
            value: 2.0,
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
        })
    );
    assert_eq!(spin.numeric_step, Some(1.0));
    Ok(())
}

#[test]
fn text_input_hover_animation_uses_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").placeholder("Type a name"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    // The field well stays put while the outline strengthens without
    // snapping.
    assert_eq!(solid_fill_colors(&mid)[0], theme.palette.field);
    let mid_strokes = solid_stroke_colors(&mid);
    assert!(!mid_strokes.contains(&theme.palette.button_border));
    assert!(!mid_strokes.contains(&theme.palette.border_hover));
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    assert_eq!(solid_fill_colors(&end)[0], theme.palette.field);
    assert!(solid_stroke_colors(&end).contains(&theme.palette.border_hover));
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn text_area_hover_animation_uses_theme_motion() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").placeholder("Write notes"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(hover_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

struct IconButtonPaintFixture {
    theme: DefaultTheme,
    style: IconButtonPaint,
}

impl Widget for IconButtonPaintFixture {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(28.0, 28.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        paint_icon_button(ctx, &self.theme, ctx.bounds(), IconGlyph::Close, self.style);
    }
}

#[test]
fn icon_button_paint_matches_widget_visual_states() {
    let theme = DefaultTheme::default();
    let output = render(IconButtonPaintFixture {
        theme,
        style: IconButtonPaint::new()
            .hovered(true)
            .selected(true)
            .icon_size(16.0),
    });

    let selected_base = theme.palette.selection;
    let selected_hover = super::mix_color(selected_base, theme.palette.control_hover, 0.35);
    assert_color_approx_eq(
        solid_fill_colors(&output)[0],
        super::mix_color(selected_base, selected_hover, theme.interaction.hover_blend),
    );
    assert!(
        solid_stroke_colors(&output).contains(&theme.palette.selection_border),
        "selected icon button should retain the accent selection border"
    );
    assert!(!icon_strokes(&output).is_empty());
}

#[test]
fn icon_button_press_changes_color_without_moving_icon() {
    let mut theme = DefaultTheme::default();
    theme.interaction.pressed_offset = 7.0;
    let rest = render(IconButtonPaintFixture {
        theme,
        style: IconButtonPaint::new().icon_size(16.0),
    });
    let pressed = render(IconButtonPaintFixture {
        theme,
        style: IconButtonPaint::new().pressed(true).icon_size(16.0),
    });

    assert_ne!(solid_fill_colors(&pressed)[0], solid_fill_colors(&rest)[0]);
    assert_eq!(
        first_icon_rect(&pressed, IconGlyph::Close),
        first_icon_rect(&rest, IconGlyph::Close)
    );
}

#[test]
fn icon_button_hover_and_press_use_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let hover_time = hover_duration();
    let press_time = press_duration();
    let (mut runtime, window_id) = build_runtime(IconButton::new(IconGlyph::Brush, "Brush"));

    let _ = runtime.render(window_id)?;
    let point = Point::new(12.0, 12.0);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, point, false),
    )?;

    runtime.tick(hover_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_hover = runtime.render(window_id)?;
    let mid_hover_background = solid_fill_colors(&mid_hover)[0];
    let settled_hover_background = super::mix_color(
        theme.palette.button,
        theme.palette.button_hover,
        theme.interaction.hover_blend,
    );
    assert_ne!(mid_hover_background, theme.palette.button);
    assert_ne!(mid_hover_background, settled_hover_background);

    runtime.tick(hover_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let hover = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&hover)[0], settled_hover_background);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;

    runtime.tick(hover_time + (press_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_press = runtime.render(window_id)?;
    let mid_press_background = solid_fill_colors(&mid_press)[0];
    let settled_press_background = super::mix_color(
        settled_hover_background,
        theme.palette.button_pressed,
        theme.interaction.pressed_blend,
    );
    assert_ne!(mid_press_background, settled_hover_background);
    assert_ne!(mid_press_background, settled_press_background);

    runtime.tick(hover_time + press_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let press = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&press)[0], settled_press_background);
    Ok(())
}

#[test]
fn icon_button_pressed_animation_decays_after_release() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) =
        build_runtime(super::IconButton::new(super::IconGlyph::Add, "Add"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    runtime.tick(press_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    let mid_background = solid_fill_colors(&mid)[0];
    assert_ne!(mid_background, theme.palette.control_active);
    assert_ne!(mid_background, theme.palette.control_hover);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(hover_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    let end_fills = solid_fill_colors(&end);
    assert_ne!(end_fills, solid_fill_colors(&mid));
    assert!(!end_fills.contains(&theme.palette.control_active));
    if runtime.next_wakeup_time(window_id)?.is_some() {
        runtime.tick(focus_duration());
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
    }
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn icon_button_selected_state_is_exposed_to_semantics() {
    let output =
        render(super::IconButton::new(super::IconGlyph::Check, "Brush tool").selected(true));
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("icon button semantics should exist");

    assert_eq!(button.name.as_deref(), Some("Brush tool"));
    assert!(button.state.selected);
}

#[test]
fn editor_icon_glyphs_paint_visible_ink() {
    for glyph in [
        IconGlyph::Undo,
        IconGlyph::Redo,
        IconGlyph::Brush,
        IconGlyph::Eraser,
        IconGlyph::PaintBucket,
        IconGlyph::Hand,
        IconGlyph::Lock,
        IconGlyph::Unlock,
        IconGlyph::Trash,
        IconGlyph::Download,
        IconGlyph::FitView,
        IconGlyph::ActualSize,
        IconGlyph::AudioLines,
        IconGlyph::Mic,
        IconGlyph::MicOff,
        IconGlyph::Camera,
        IconGlyph::CameraOff,
        IconGlyph::Video,
        IconGlyph::VideoOff,
        IconGlyph::Phone,
        IconGlyph::PhoneOff,
        IconGlyph::Monitor,
        IconGlyph::ScreenShare,
        IconGlyph::Blocks,
        IconGlyph::Palette,
        IconGlyph::Type,
        IconGlyph::Languages,
        IconGlyph::FileCode,
        IconGlyph::Newspaper,
        IconGlyph::Sun,
        IconGlyph::LayoutDashboard,
        IconGlyph::Move,
        IconGlyph::PenTool,
        IconGlyph::Workflow,
    ] {
        let output = render(IconButton::new(glyph, "Editor command"));
        assert!(
            output.frame.scene.commands().len() > 2,
            "{glyph:?} should paint more than the button frame"
        );
    }
}

#[test]
fn icons_are_drawn_by_the_installed_icon_set() {
    for glyph in BUILTIN_ICON_GLYPHS
        .iter()
        .copied()
        .chain([IconGlyph::Named("keyboard")])
    {
        let output = render(IconButton::new(glyph, "Icon action"));
        assert!(
            !icon_strokes(&output).is_empty(),
            "{glyph:?} should be drawn by the installed set"
        );
    }
}

#[test]
fn without_an_icon_set_only_chrome_icons_draw_a_shape() {
    let draws = |glyph: IconGlyph| {
        let (mut runtime, window_id) = build_runtime(Icon::new(glyph).size(24.0));
        sui_runtime::clear_icon_set();
        let output = runtime.render(window_id).unwrap();
        output.frame.scene.commands().iter().any(|command| {
            matches!(
                command,
                SceneCommand::StrokePath { .. } | SceneCommand::FillPath { .. }
            )
        })
    };

    for glyph in [
        IconGlyph::Add,
        IconGlyph::Remove,
        IconGlyph::Check,
        IconGlyph::ChevronDown,
        IconGlyph::ChevronUp,
        IconGlyph::ChevronLeft,
        IconGlyph::ChevronRight,
        IconGlyph::Close,
        IconGlyph::Search,
        IconGlyph::MoreHorizontal,
        IconGlyph::MoreVertical,
    ] {
        assert!(draws(glyph), "{glyph:?} should fall back to a shape");
    }
    for glyph in [IconGlyph::Download, IconGlyph::Named("keyboard")] {
        assert!(!draws(glyph), "{glyph:?} has no shape to fall back to");
    }
}

#[test]
fn icon_names_are_unique() {
    let mut names: Vec<&str> = BUILTIN_ICON_GLYPHS
        .iter()
        .map(|glyph| glyph.name())
        .collect();
    names.sort_unstable();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count);
}

#[test]
fn checkbox_check_indicator_animation_progresses_deterministically() -> Result<()> {
    let theme = slow_toggle_theme();
    let toggle_time = theme.motion.toggle_duration();
    let (mut runtime, window_id) = build_runtime(Checkbox::new("Subscribe").theme(theme));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(10.0, 10.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(10.0, 10.0), false),
    )?;

    runtime.tick(toggle_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    let fills = solid_fill_colors(&mid);
    assert!(!fills.is_empty());
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(toggle_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    let checkbox = end
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::CheckBox)
        .unwrap();
    assert_eq!(checkbox.state.checked, Some(sui_core::ToggleState::Checked));
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn checkbox_focus_border_uses_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(Checkbox::new("Subscribe"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(10.0, 10.0), true),
    )?;

    runtime.tick(focus_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_focus = runtime.render(window_id)?;
    assert!(
        !solid_stroke_colors(&mid_focus).contains(&theme.palette.focus_ring),
        "checkbox focus ring should not snap to the settled focus ring color"
    );

    runtime.tick(focus_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let settled_focus = runtime.render(window_id)?;
    assert!(
        solid_stroke_colors(&settled_focus).contains(&theme.palette.focus_ring),
        "checkbox focus ring should settle to the theme focus ring color"
    );
    Ok(())
}

#[test]
fn focused_control_ring_path_sits_outside_control_bounds() -> Result<()> {
    let theme = DefaultTheme::default();
    assert_eq!(theme.metrics.focus_ring_outset, 2.0);
    let (mut runtime, window_id) = build_runtime(Button::new("Save").theme(theme));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(16.0, 16.0), true),
    )?;
    runtime.tick(focus_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);

    let output = runtime.render(window_id)?;
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button && node.name.as_deref() == Some("Save"))
        .expect("focused button semantics present");
    let focus_bounds = solid_stroke_path_bounds(&output, theme.palette.focus_ring);

    assert!(
        focus_bounds.len() == 1,
        "expected one focused control ring, got {focus_bounds:?}"
    );
    assert_rect_approx_eq(
        focus_bounds[0],
        button.bounds.inflate(
            theme.metrics.focus_ring_outset,
            theme.metrics.focus_ring_outset,
        ),
    );
    Ok(())
}

#[test]
fn checkbox_hover_and_press_use_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let hover_time = hover_duration();
    let press_time = press_duration();
    let (mut runtime, window_id) = build_runtime(Checkbox::new("Subscribe").framed());

    let _ = runtime.render(window_id)?;
    let point = Point::new(10.0, 10.0);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, point, false),
    )?;

    runtime.tick(hover_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_hover = runtime.render(window_id)?;
    let mid_hover_background = solid_fill_colors(&mid_hover)[0];
    let settled_hover_background = super::mix_color(
        theme.palette.button,
        theme.palette.button_hover,
        theme.interaction.hover_blend,
    );
    assert_ne!(mid_hover_background, theme.palette.button);
    assert_ne!(mid_hover_background, settled_hover_background);

    runtime.tick(hover_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let hover = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&hover)[0], settled_hover_background);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;

    runtime.tick(hover_time + (press_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_press = runtime.render(window_id)?;
    let mid_press_background = solid_fill_colors(&mid_press)[0];
    let settled_press_background = super::mix_color(
        settled_hover_background,
        theme.palette.button_pressed,
        theme.interaction.pressed_blend,
    );
    assert_ne!(mid_press_background, settled_hover_background);
    assert_ne!(mid_press_background, settled_press_background);

    runtime.tick(hover_time + press_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let press = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&press)[0], settled_press_background);
    Ok(())
}

#[test]
fn radio_button_selection_animation_uses_theme_motion() -> Result<()> {
    let theme = slow_toggle_theme();
    let toggle_time = theme.motion.toggle_duration();
    let (mut runtime, window_id) = build_runtime(RadioButton::new("Manual").theme(theme));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(10.0, 10.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(10.0, 10.0), false),
    )?;

    runtime.tick(toggle_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(toggle_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let end = runtime.render(window_id)?;
    let radio = end
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioButton)
        .unwrap();
    assert!(radio.state.selected);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn radio_button_hover_and_press_use_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let hover_time = hover_duration();
    let press_time = press_duration();
    let (mut runtime, window_id) = build_runtime(RadioButton::new("Manual").checked(true));

    let _ = runtime.render(window_id)?;
    let point = Point::new(10.0, 10.0);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, point, false),
    )?;

    runtime.tick(hover_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_hover = runtime.render(window_id)?;
    let mid_hover_indicator = solid_fill_colors(&mid_hover)[1];
    let settled_hover_indicator = super::mix_color(
        theme.palette.accent,
        theme.palette.accent_hover,
        theme.interaction.hover_blend,
    );
    assert_ne!(mid_hover_indicator, theme.palette.accent);
    assert_ne!(mid_hover_indicator, settled_hover_indicator);

    runtime.tick(hover_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let hover = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&hover)[1], settled_hover_indicator);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;

    runtime.tick(hover_time + (press_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_press = runtime.render(window_id)?;
    let mid_press_indicator = solid_fill_colors(&mid_press)[1];
    let settled_press_indicator = super::mix_color(
        settled_hover_indicator,
        theme.palette.accent_pressed,
        theme.interaction.pressed_blend,
    );
    assert_ne!(mid_press_indicator, settled_hover_indicator);
    assert_ne!(mid_press_indicator, settled_press_indicator);

    runtime.tick(hover_time + press_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let press = runtime.render(window_id)?;
    assert_color_approx_eq(solid_fill_colors(&press)[1], settled_press_indicator);
    Ok(())
}

#[test]
fn radio_group_hover_press_and_selection_use_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let hover_time = hover_duration();
    let press_time = press_duration();
    let toggle_time = toggle_duration();
    let (mut runtime, window_id) =
        build_runtime(RadioGroup::new("Mode").options(["Manual", "Automatic"]));

    let _ = runtime.render(window_id)?;
    let row_point = Point::new(10.0, 10.0);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, row_point, false),
    )?;

    runtime.tick(hover_time * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_hover = runtime.render(window_id)?;
    let mid_hover_background = solid_fill_colors(&mid_hover)[0];
    let settled_hover_background = super::mix_color(
        theme.palette.button,
        theme.palette.button_hover,
        theme.interaction.hover_blend,
    );
    assert_ne!(mid_hover_background, theme.palette.button);
    assert_ne!(mid_hover_background, settled_hover_background);

    runtime.tick(hover_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let hover = runtime.render(window_id)?;
    assert_eq!(solid_fill_colors(&hover)[0], settled_hover_background);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, row_point, true),
    )?;
    runtime.tick(hover_time + (press_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_press = runtime.render(window_id)?;
    let mid_press_background = solid_fill_colors(&mid_press)[0];
    let settled_press_background = super::mix_color(
        settled_hover_background,
        theme.palette.button_pressed,
        theme.interaction.pressed_blend,
    );
    assert_ne!(mid_press_background, settled_hover_background);
    assert_ne!(mid_press_background, settled_press_background);

    runtime.tick(hover_time + press_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let press = runtime.render(window_id)?;
    assert_eq!(solid_fill_colors(&press)[0], settled_press_background);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, row_point, false),
    )?;
    let selection_start = hover_time + press_time;
    runtime.tick(selection_start + (toggle_time * 0.5));
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_selection = runtime.render(window_id)?;
    // The dot shares the white of the row face, so track it by its fading
    // alpha rather than by color alone.
    let dot_ink = theme.palette.accent_text;
    let fading_dot = |fills: &[Color]| {
        fills
            .iter()
            .any(|color| color.with_alpha(1.0) == dot_ink && color.alpha > 0.0 && color.alpha < 1.0)
    };
    let opaque_dots = |fills: &[Color]| fills.iter().filter(|color| **color == dot_ink).count();
    let mid_fills = solid_fill_colors(&mid_selection);
    assert!(
        fading_dot(&mid_fills),
        "radio group selection dot should fade in rather than snap to the settled color"
    );

    runtime.tick(selection_start + toggle_time);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let selected = runtime.render(window_id)?;
    let selected_fills = solid_fill_colors(&selected);
    assert!(!fading_dot(&selected_fills));
    assert!(
        opaque_dots(&selected_fills) > opaque_dots(&mid_fills),
        "radio group selection dot should settle to the theme selected text color"
    );
    Ok(())
}

#[test]
fn radio_group_focus_ring_uses_theme_motion() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) =
        build_runtime(RadioGroup::new("Mode").options(["Manual", "Automatic"]));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(10.0, 10.0), true),
    )?;

    runtime.tick(focus_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid_focus = runtime.render(window_id)?;
    assert!(
        !solid_stroke_colors(&mid_focus).contains(&theme.palette.focus_ring),
        "radio group focus ring should not snap to the settled focus color"
    );

    runtime.tick(focus_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let settled_focus = runtime.render(window_id)?;
    assert!(
        solid_stroke_colors(&settled_focus).contains(&theme.palette.focus_ring),
        "radio group focus ring should settle to the theme focus color"
    );
    Ok(())
}

#[test]
fn checkbox_toggles_and_updates_semantics() -> Result<()> {
    let states = Rc::new(RefCell::new(Vec::new()));
    let on_toggle = Rc::clone(&states);
    let (mut runtime, window_id) =
        build_runtime(Checkbox::new("Subscribe").on_change(move |checked| {
            on_toggle.borrow_mut().push(checked);
        }));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(10.0, 10.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(10.0, 10.0), false),
    )?;

    assert_eq!(states.borrow().as_slice(), &[true]);

    let output = runtime.render(window_id)?;
    let checkbox = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::CheckBox)
        .unwrap();
    assert_eq!(checkbox.state.checked, Some(sui_core::ToggleState::Checked));
    Ok(())
}

#[test]
fn checkbox_indicator_and_label_respect_asymmetric_padding() {
    let theme = DefaultTheme::default();
    let padding = TestPadding {
        left: 8.0,
        top: 4.0,
        right: 8.0,
        bottom: 22.0,
    };
    let output = render(Checkbox::new("Visible").padding(padding));
    let checkbox = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::CheckBox)
        .expect("checkbox semantics should exist");
    let content_center = checkbox.bounds.y()
        + padding.top
        + ((checkbox.bounds.height() - padding.top - padding.bottom) * 0.5);
    let text = text_run_for(&output, "Visible");
    let mut indicator_bounds = None;
    output.frame.scene.visit_commands(&mut |command| {
        if indicator_bounds.is_some() {
            return;
        }
        if let SceneCommand::FillPath { path, .. } = command {
            let bounds = path.bounds();
            if (bounds.width() - theme.metrics.checkbox_indicator_size).abs() < 0.75
                && (bounds.height() - theme.metrics.checkbox_indicator_size).abs() < 0.75
            {
                indicator_bounds = Some(bounds);
            }
        }
    });
    let indicator = indicator_bounds.expect("checkbox indicator should paint");

    assert!((text_run_visual_center(&text) - content_center).abs() < 0.75);
    assert!((super::rect_center(indicator).y - content_center).abs() < 0.75);
}

#[test]
fn text_input_caret_blink_toggles_visibility_as_time_advances() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").placeholder("Type a name"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    let focused = runtime.render(window_id)?;
    let caret_color = theme.palette.caret;
    let focused_caret_count = solid_fill_colors(&focused)
        .into_iter()
        .filter(|color| *color == caret_color)
        .count();
    assert!(focused.ime_composition_rect.is_some());
    assert!(focused_caret_count > 0);

    runtime.tick(CARET_BLINK_PERIOD_SECONDS * 0.75);
    assert!(handle_ready_events(&mut runtime)? >= 1);
    let blinked = runtime.render(window_id)?;
    let blinked_caret_count = solid_fill_colors(&blinked)
        .into_iter()
        .filter(|color| *color == caret_color)
        .count();
    assert!(blinked.ime_composition_rect.is_some());
    assert_eq!(blinked_caret_count, 0);
    Ok(())
}

#[test]
fn text_input_browser_back_clears_focus_and_disables_ime() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextInput::new("API key").value("secret"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    assert!(runtime.render(window_id)?.ime_composition_rect.is_some());

    assert!(runtime.dispatch_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("BrowserBack", KeyState::Pressed)),
    )?);
    assert_eq!(runtime.focused_widget(window_id)?, None);
    assert!(runtime.render(window_id)?.ime_composition_rect.is_none());
    Ok(())
}

#[test]
fn text_input_selection_scope_tracks_keyboard_selection() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada Lovelace")
            .selectable(selection.clone()),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;

    assert_eq!(selection.selected_text().as_deref(), Some("Ada Lovelace"));
    Ok(())
}

#[test]
fn selectable_text_input_copy_shortcut_is_app_managed_by_default() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada Lovelace")
            .selectable(selection.clone()),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.clipboard().set_text("app-owned");
    runtime.handle_event(window_id, command_key("c"))?;

    assert_eq!(selection.selected_text().as_deref(), Some("Ada Lovelace"));
    assert_eq!(runtime.clipboard().text().as_deref(), Some("app-owned"));
    Ok(())
}

#[test]
fn text_input_paints_keyboard_selection_and_copies_it() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").value("Ada Lovelace"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    let selected = runtime.render(window_id)?;

    assert!(
        solid_fill_colors(&selected).contains(&theme.palette.selection),
        "TextInput should paint its active selection before the text"
    );

    runtime.handle_event(window_id, command_key("c"))?;
    assert_eq!(runtime.clipboard().text().as_deref(), Some("Ada Lovelace"));
    Ok(())
}

#[test]
fn password_input_masks_display_but_edits_and_copies_actual_value() -> Result<()> {
    let value = Rc::new(RefCell::new(String::new()));
    let captured = Rc::clone(&value);
    let (mut runtime, window_id) = build_runtime(
        PasswordInput::new("Password")
            .value("sëcret")
            .on_change(move |text| *captured.borrow_mut() = text),
    );

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("password input semantics present");
    let editable = input
        .editable_text
        .as_ref()
        .expect("password input should expose editable semantics");

    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("sëcret".to_string()))
    );
    assert!(editable.password);
    assert_eq!(text_run_for(&output, "••••••").text, "••••••");

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("c"))?;
    assert_eq!(runtime.clipboard().text().as_deref(), Some("sëcret"));

    runtime.clipboard().set_text("new secret");
    runtime.handle_event(window_id, command_key("v"))?;
    assert_eq!(value.borrow().as_str(), "new secret");
    Ok(())
}

#[test]
fn datetime_input_edits_and_pastes_a_single_line_value() -> Result<()> {
    let value = Rc::new(RefCell::new(String::new()));
    let captured = Rc::clone(&value);
    let (mut runtime, window_id) = build_runtime(
        DateTimeInput::new("Scheduled for")
            .value("2026-07-15 09:30")
            .on_change(move |text| *captured.borrow_mut() = text),
    );

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("date/time input semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("2026-07-15 09:30".to_string()))
    );
    assert!(!input.editable_text.as_ref().unwrap().password);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.clipboard().set_text("2026-08-01\n14:45");
    runtime.handle_event(window_id, command_key("v"))?;

    assert_eq!(value.borrow().as_str(), "2026-08-0114:45");
    Ok(())
}

#[test]
fn text_area_selection_scope_tracks_keyboard_selection() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes")
            .value("first line\nsecond line")
            .selectable(selection.clone()),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;

    assert_eq!(
        selection.selected_text().as_deref(),
        Some("first line\nsecond line")
    );
    Ok(())
}

#[test]
fn read_only_text_area_paints_selection_and_copies_it() -> Result<()> {
    let theme = DefaultTheme::default();
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Connection details")
            .value("node = local\naddress = 127.0.0.1:21353")
            .read_only(true)
            .selectable(selection.clone())
            .copy_to_clipboard(true),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    let selected = runtime.render(window_id)?;

    assert_eq!(
        selection.selected_text().as_deref(),
        Some("node = local\naddress = 127.0.0.1:21353")
    );
    assert!(
        solid_fill_colors(&selected).contains(&theme.palette.selection),
        "read-only TextArea should paint the active selection before its text"
    );

    runtime.handle_event(window_id, command_key("c"))?;
    assert_eq!(
        runtime.clipboard().text().as_deref(),
        Some("node = local\naddress = 127.0.0.1:21353")
    );
    Ok(())
}

#[test]
fn text_input_copy_and_paste_use_runtime_clipboard() -> Result<()> {
    let value = Rc::new(RefCell::new(String::new()));
    let captured = Rc::clone(&value);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada Lovelace")
            .on_change(move |text| *captured.borrow_mut() = text),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("c"))?;

    assert_eq!(runtime.clipboard().text().as_deref(), Some("Ada Lovelace"));

    runtime.clipboard().set_text("Grace\nHopper");
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("v"))?;

    // Pasted text is coerced to a single line.
    assert_eq!(value.borrow().as_str(), "GraceHopper");
    Ok(())
}

#[test]
fn text_input_can_opt_out_of_widget_managed_copy_shortcut() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada Lovelace")
            .copy_to_clipboard(false),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.clipboard().set_text("app-owned");
    runtime.handle_event(window_id, command_key("c"))?;
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics present");

    assert_eq!(runtime.clipboard().text().as_deref(), Some("app-owned"));
    assert!(!input.actions.contains(&SemanticsAction::Copy));
    Ok(())
}

#[test]
fn text_area_paste_with_empty_clipboard_preserves_selection() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").value("alpha"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("v"))?;
    runtime.handle_event(window_id, command_key("c"))?;

    // An empty clipboard paste must not delete the selection, so the
    // follow-up copy still captures the full document.
    assert_eq!(runtime.clipboard().text().as_deref(), Some("alpha"));
    Ok(())
}

#[test]
fn text_area_mouse_drag_selects_text() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes")
            .value("alpha beta gamma")
            .selectable(selection.clone()),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(360.0, 8.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(360.0, 8.0), false),
    )?;

    let selected = selection.selected_text().unwrap_or_default();
    assert!(
        selected.starts_with("alpha"),
        "drag from the line start should select leading text, got {selected:?}"
    );
    Ok(())
}

#[test]
fn text_input_mouse_drag_selects_text() -> Result<()> {
    let selection = SelectionScope::new();
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("hello world")
            .selectable(selection.clone()),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 8.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(360.0, 8.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(360.0, 8.0), false),
    )?;

    let selected = selection.selected_text().unwrap_or_default();
    assert!(
        selected.starts_with("hello"),
        "drag from the field start should select leading text, got {selected:?}"
    );
    Ok(())
}

#[test]
fn typed_text_commands_drive_clipboard_actions() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").value("alpha"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Tab", KeyState::Pressed)),
    )?;
    runtime.handle_command(
        CommandTarget::FocusedWidget(window_id),
        CommandDelivery::Directed,
        TEXT_COMMAND,
        TextCommand::SelectAll,
    );
    runtime.handle_command(
        CommandTarget::FocusedWidget(window_id),
        CommandDelivery::Directed,
        TEXT_COMMAND,
        TextCommand::Copy,
    );
    assert_eq!(runtime.clipboard().text().as_deref(), Some("alpha"));

    runtime.clipboard().set_text("beta");
    for command in [
        TextCommand::SelectAll,
        TextCommand::Paste,
        TextCommand::SelectAll,
        TextCommand::Copy,
    ] {
        runtime.handle_command(
            CommandTarget::FocusedWidget(window_id),
            CommandDelivery::Directed,
            TEXT_COMMAND,
            command,
        );
    }
    assert_eq!(runtime.clipboard().text().as_deref(), Some("beta"));
    Ok(())
}

#[test]
fn text_input_caret_uses_theme_palette_color() -> Result<()> {
    let mut theme = DefaultTheme::default();
    theme.palette.caret = Color::rgba(0.02, 0.18, 0.72, 1.0);
    // A sentinel accent_text distinct from the (white) field well, so the
    // background fill cannot mask an accent_text-colored caret.
    theme.palette.accent_text = Color::rgba(0.9, 0.05, 0.85, 1.0);
    let caret_color = theme.palette.caret;
    let accent_text = theme.palette.accent_text;
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .theme(theme)
            .value("Visible caret on white"),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(80.0, 16.0), true),
    )?;
    let output = runtime.render(window_id)?;
    let fill_colors = solid_fill_colors(&output);

    assert!(fill_colors.contains(&caret_color));
    assert!(!fill_colors.contains(&accent_text));
    Ok(())
}

#[test]
fn text_input_text_visual_center_matches_tall_control_center() {
    let output = render(
        TextInput::new("Name")
            .value("Ada")
            .min_width(180.0)
            .min_height(52.0),
    );
    let text = text_run_for(&output, "Ada");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("text input value should shape");
    let line = layout
        .lines()
        .first()
        .expect("text input value should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn text_input_value_preserves_tall_measurement_and_centering() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 30.0;
    theme.typography.body_line_height = 10.0;
    let output = render(
        TextInput::new("Name")
            .theme(theme)
            .value("Ada")
            .min_width(180.0)
            .min_height(56.0),
    );

    assert_tall_body_text_centered(&output, "Ada", theme, output.frame.viewport.height * 0.5);
}

#[test]
fn text_input_placeholder_visual_center_matches_tall_control_center() {
    let theme = DefaultTheme::default();
    let output = render(
        TextInput::new("Name")
            .placeholder("Type a name")
            .min_width(180.0)
            .min_height(52.0),
    );
    let text = text_run_for(&output, "Type a name");
    let control_center = output.frame.viewport.height * 0.5;

    assert_eq!(text.style.color, theme.placeholder_text_style().color);
    assert!((text_run_visual_center(&text) - control_center).abs() < 0.75);
}

#[test]
fn text_input_leading_icon_offsets_placeholder_and_keeps_editing() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Search")
            .placeholder("Search conversations")
            .leading_icon(IconGlyph::Search)
            .min_width(220.0)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let output = runtime.render(window_id)?;
    let icon_rect = first_icon_rect(&output, IconGlyph::Search);
    let placeholder = text_run_for(&output, "Search conversations");
    assert!(
        placeholder.rect.x() >= icon_rect.max_x() + 4.0,
        "placeholder should start after the leading icon"
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(8.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "repo".to_string(),
        }),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["repo".to_string()]);
    Ok(())
}

#[test]
fn text_input_placeholder_preserves_tall_measurement_and_centering() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 30.0;
    theme.typography.body_line_height = 10.0;
    let output = render(
        TextInput::new("Name")
            .theme(theme)
            .placeholder("Type a name")
            .min_width(180.0)
            .min_height(56.0),
    );
    let text = text_run_for(&output, "Type a name");

    assert_eq!(text.style.color, theme.placeholder_text_style().color);
    assert_tall_body_text_centered(
        &output,
        "Type a name",
        theme,
        output.frame.viewport.height * 0.5,
    );
}

#[test]
fn text_input_accepts_printable_key_without_text_payload() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name").on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(window_id, key_without_text("h"))?;

    assert_eq!(changes.borrow().last().map(String::as_str), Some("h"));
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics present");
    assert_eq!(input.value, Some(SemanticsValue::Text("h".to_string())));
    Ok(())
}

#[test]
fn text_input_on_change_with_ctx_receives_text() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .on_change_with_ctx(move |_, value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(window_id, key_without_text("h"))?;

    assert_eq!(changes.borrow().as_slice(), &["h".to_string()]);
    Ok(())
}

#[test]
fn text_input_read_only_uses_muted_text_and_blocks_mutation() -> Result<()> {
    let theme = DefaultTheme::default();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Locked")
            .min_height(52.0)
            .read_only(true)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(40.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "!".to_string(),
        }),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Backspace", KeyState::Pressed)),
    )?;
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics present");
    let editable = input
        .editable_text
        .as_ref()
        .expect("text input should expose editable semantics");

    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("Locked".to_string()))
    );
    assert!(editable.readonly);
    assert!(input.actions.contains(&SemanticsAction::Copy));
    assert!(!input.actions.contains(&SemanticsAction::InsertText));
    assert!(!input.actions.contains(&SemanticsAction::SetValue));
    assert!(changes.borrow().is_empty());
    let text = text_run_for(&output, "Locked");
    assert_eq!(text.style.color, theme.palette.text_muted);
    assert!(
        (text_run_visual_center(&text) - (input.bounds.y() + input.bounds.height() * 0.5)).abs()
            < 0.75
    );
    assert!(!solid_fill_colors(&output).contains(&theme.palette.caret));
    assert!(output.ime_composition_rect.is_none());
    Ok(())
}

#[test]
fn text_input_focus_animation_settles_into_blink_timer_without_frame_spin() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").placeholder("Type a name"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(100.0, 16.0), true),
    )?;
    let _ = runtime.render(window_id)?;

    let settled_at = focus_duration() + 0.01;
    runtime.tick(settled_at);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let next = runtime
        .next_wakeup_time(window_id)?
        .expect("caret blink timer should remain armed after focus settles");
    assert!(next >= (CARET_BLINK_PERIOD_SECONDS * 0.5) - 1e-6);
    assert!(next - settled_at > 0.25);

    Ok(())
}

#[test]
fn text_input_click_while_focused_restores_hidden_caret() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").placeholder("Type a name"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    let _ = runtime.render(window_id)?;

    runtime.tick(CARET_BLINK_PERIOD_SECONDS * 0.75);
    assert!(handle_ready_events(&mut runtime)? >= 1);
    let hidden = runtime.render(window_id)?;
    let caret_color = theme.palette.caret;
    assert_eq!(
        solid_fill_colors(&hidden)
            .into_iter()
            .filter(|color| *color == caret_color)
            .count(),
        0
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    let restored = runtime.render(window_id)?;
    assert!(
        solid_fill_colors(&restored)
            .into_iter()
            .filter(|color| *color == caret_color)
            .count()
            > 0
    );

    Ok(())
}

#[test]
fn text_area_click_while_focused_restores_hidden_caret() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").placeholder("Type notes"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    let _ = runtime.render(window_id)?;

    runtime.tick(CARET_BLINK_PERIOD_SECONDS * 0.75);
    assert!(handle_ready_events(&mut runtime)? >= 1);
    let hidden = runtime.render(window_id)?;
    let caret_color = theme.palette.caret;
    assert_eq!(
        solid_fill_colors(&hidden)
            .into_iter()
            .filter(|color| *color == caret_color)
            .count(),
        0
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    let restored = runtime.render(window_id)?;
    assert!(
        solid_fill_colors(&restored)
            .into_iter()
            .filter(|color| *color == caret_color)
            .count()
            > 0
    );

    Ok(())
}

#[test]
fn text_area_read_only_exposes_readonly_semantics_and_blocks_mutation() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes")
            .value("Pinned\nNotes")
            .read_only(true),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Backspace", KeyState::Pressed)),
    )?;
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    let editable = input
        .editable_text
        .as_ref()
        .expect("text area should expose editable semantics");

    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("Pinned\nNotes".to_string()))
    );
    assert!(editable.readonly);
    assert!(editable.multiline);
    assert!(input.actions.contains(&SemanticsAction::Copy));
    assert!(!input.actions.contains(&SemanticsAction::InsertText));
    assert!(!input.actions.contains(&SemanticsAction::DeleteBackward));
    assert_eq!(
        text_run_for(&output, "Pinned\nNotes").style.color,
        theme.palette.text_muted
    );
    assert!(!solid_fill_colors(&output).contains(&theme.palette.caret));
    assert!(output.ime_composition_rect.is_none());
    Ok(())
}

#[test]
fn text_area_placeholder_uses_placeholder_style_and_top_line_slot() {
    let theme = DefaultTheme::default();
    let output = render(
        TextArea::new("Notes")
            .placeholder("Write notes")
            .min_width(260.0)
            .min_height(96.0),
    );
    let text = text_run_for(&output, "Write notes");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("text area placeholder should shape");

    assert_eq!(text.style.color, theme.placeholder_text_style().color);
    assert!((text.rect.y() - theme.metrics.text_input_padding.top).abs() < 0.75);
    assert!(
        (layout.box_size().height - text.style.line_height).abs() < 0.75,
        "placeholder line box should use the placeholder line height"
    );
}

#[test]
fn text_area_placeholder_preserves_tall_measurement_in_top_line_slot() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 30.0;
    theme.typography.body_line_height = 10.0;
    let output = render(
        TextArea::new("Notes")
            .theme(theme)
            .placeholder("Write notes")
            .min_width(260.0)
            .min_height(96.0),
    );
    let text = text_run_for(&output, "Write notes");
    let layout = shaped_text_layout_for(&output, "Write notes");

    assert_eq!(text.style.color, theme.placeholder_text_style().color);
    assert_eq!(text.style.font_size, theme.typography.body_font_size);
    assert_eq!(text.style.line_height, theme.typography.body_line_height);
    assert!((text.rect.y() - theme.metrics.text_input_padding.top).abs() < 0.75);
    assert!(text.rect.height() >= layout.measurement().height - 0.01);
    assert!(text.rect.height() > text.style.line_height);
}

#[test]
fn text_area_read_only_value_preserves_tall_measurement_and_muted_text() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 30.0;
    theme.typography.body_line_height = 10.0;
    let output = render(
        TextArea::new("Notes")
            .theme(theme)
            .value("Pinned notes")
            .read_only(true)
            .min_width(260.0)
            .min_height(96.0),
    );
    let text = text_run_for(&output, "Pinned notes");
    let layout = shaped_text_layout_for(&output, "Pinned notes");

    assert_eq!(text.style.color, theme.palette.text_muted);
    assert_eq!(text.style.font_size, theme.typography.body_font_size);
    assert_eq!(text.style.line_height, theme.typography.body_line_height);
    assert!((text.rect.y() - theme.metrics.text_input_padding.top).abs() < 0.75);
    assert!(text.rect.height() >= layout.measurement().height - 0.01);
    assert!(text.rect.height() > text.style.line_height);
}

#[test]
fn text_area_shapes_multiline_value_with_finite_positions() {
    let notes = "Pinned notes for inspector workflows.\nSupports multiline editing.";
    let output = render(
        SizedBox::new().width(420.0).child(
            TextArea::new("Notes")
                .min_height(150.0)
                .value(notes)
                .placeholder("Write notes"),
        ),
    );
    let layout = shaped_text_layout_for(&output, notes);

    assert!(layout.box_size().height.is_finite());
    assert!(layout.lines().iter().all(|line| rect_is_finite(line.rect)));
    assert!(
        layout
            .glyphs()
            .iter()
            .all(|glyph| glyph.origin_x.is_finite() && glyph.origin_y.is_finite())
    );
}

#[test]
fn text_area_focus_ring_animation_progresses_without_losing_ime_rect() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").placeholder("Type notes"));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    let initial = runtime.render(window_id)?;
    assert!(initial.ime_composition_rect.is_some());

    runtime.tick(focus_duration() * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    assert!(mid.ime_composition_rect.is_some());
    assert_ne!(solid_stroke_colors(&initial), solid_stroke_colors(&mid));

    Ok(())
}

#[test]
fn text_input_commits_ime_text_and_supports_backspace() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .placeholder("Type a name")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "Ada".to_string(),
        }),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent {
            key: "Backspace".to_string(),
            code: "Backspace".to_string(),
            text: None,
            state: KeyState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
            is_composing: false,
        }),
    )?;

    assert_eq!(
        changes.borrow().as_slice(),
        &["Ada".to_string(), "Ad".to_string()]
    );

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .unwrap();
    assert_eq!(input.name.as_deref(), Some("Name"));
    assert_eq!(
        input.value,
        Some(sui_core::SemanticsValue::Text("Ad".to_string()))
    );
    assert!(output.ime_composition_rect.is_some());
    Ok(())
}

#[test]
fn text_input_edits_at_caret_with_keyboard_navigation() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(100.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("ArrowLeft", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "m".to_string(),
        }),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Backspace", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("ArrowLeft", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Delete", KeyState::Pressed)),
    )?;

    assert_eq!(
        changes.borrow().as_slice(),
        &["Adma".to_string(), "Ada".to_string(), "Aa".to_string()]
    );

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .unwrap();
    assert_eq!(
        input.value,
        Some(sui_core::SemanticsValue::Text("Aa".to_string()))
    );
    Ok(())
}

#[test]
fn text_input_uses_shared_editor_commands_and_editable_semantics() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("hello world")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(100.0, 16.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(window_id, command_key("x"))?;
    runtime.handle_event(window_id, command_key("v"))?;
    runtime.handle_event(window_id, command_key("z"))?;
    runtime.handle_event(window_id, command_key("y"))?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "\n!".to_string(),
        }),
    )?;

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .unwrap();
    assert_eq!(
        input.value,
        Some(sui_core::SemanticsValue::Text("hello world!".to_string()))
    );
    let editable = input
        .editable_text
        .as_ref()
        .expect("text input should expose editable semantics");
    assert!(!editable.multiline);
    assert_eq!(editable.caret_offset, "hello world!".len());
    assert_eq!(
        editable.selection,
        SemanticsTextRange::new("hello world!".len(), "hello world!".len())
    );
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("hello world!")
    );
    Ok(())
}

#[test]
fn text_input_click_positions_caret_for_insertion() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .value("Ada")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(1.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "Lady ".to_string(),
        }),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["Lady Ada".to_string()]);

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .unwrap();
    assert_eq!(
        input.value,
        Some(sui_core::SemanticsValue::Text("Lady Ada".to_string()))
    );
    Ok(())
}

const LONG_TEXT: &str = "The quick brown fox jumps over the lazy dog";

/// A text input far narrower than [`LONG_TEXT`].
fn narrow_text_input(field: impl Widget + 'static) -> (Runtime, sui_core::WindowId) {
    build_runtime(Stack::vertical().with_child(SizedBox::new().width(160.0).child(field)))
}

fn text_input_semantics(output: &RenderOutput) -> &sui_core::SemanticsNode {
    output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics")
}

fn text_input_scroll_x(output: &RenderOutput) -> f32 {
    text_input_semantics(output)
        .editable_text
        .as_ref()
        .expect("text input should expose editable semantics")
        .scroll_x
}

/// The part of a default-themed text input that shows its text.
fn text_input_content(output: &RenderOutput) -> Rect {
    let bounds = text_input_semantics(output).bounds;
    let padding = DefaultTheme::default().metrics.text_input_padding;
    Rect::new(
        bounds.x() + padding.left,
        bounds.y() + padding.top,
        bounds.width() - padding.left - padding.right,
        bounds.height() - padding.top - padding.bottom,
    )
}

fn shaped_text_origin_for(output: &RenderOutput, text: &str) -> Point {
    let mut found = None;
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::DrawShapedText(run) = command
            && found.is_none()
            && run
                .resolve(output.frame.text_layout_registry.as_ref())
                .is_some_and(|layout| layout.text() == text)
        {
            found = Some(run.origin);
        }
    });
    found.expect("shaped text draw command present")
}

fn solid_fill_rects(output: &RenderOutput, color: Color) -> Vec<Rect> {
    let mut rects = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::FillRect {
            rect,
            brush: Brush::Solid(fill),
        } = command
            && *fill == color
        {
            rects.push(*rect);
        }
    });
    rects
}

/// Clicks the start of the only text input, focusing it.
fn focus_text_input(runtime: &mut Runtime, window_id: sui_core::WindowId) -> Result<()> {
    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let start = Point::new(content.x() + 1.0, super::rect_center(content).y);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, start, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, start, false),
    )?;
    Ok(())
}

/// Types `text` a key at a time, showing a frame after each key.
fn type_text(runtime: &mut Runtime, window_id: sui_core::WindowId, text: &str) -> Result<()> {
    for character in text.chars() {
        runtime.handle_event(
            window_id,
            Event::Keyboard(KeyboardEvent::new(character.to_string(), KeyState::Pressed)),
        )?;
        let _ = runtime.render(window_id)?;
    }
    Ok(())
}

fn shift_key(key: &str) -> Event {
    let mut event = KeyboardEvent::new(key, KeyState::Pressed);
    event.modifiers.shift = true;
    Event::Keyboard(event)
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 0.01,
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn text_input_scrolls_typed_text_to_keep_the_caret_in_view() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name"));
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_TEXT)?;

    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let layout = shaped_text_layout_for(&output, LONG_TEXT);
    let origin = shaped_text_origin_for(&output, LONG_TEXT);
    let caret = output
        .ime_composition_rect
        .expect("focused text input caret");
    let scroll_x = text_input_scroll_x(&output);

    assert!(layout.measurement().width > content.width() * 2.0);
    assert_rect_approx_eq(draw_clip_rect_for(&output, LONG_TEXT), content);
    assert!(scroll_x > 0.0, "the text should scroll");
    assert_close(origin.x, content.x() - scroll_x, "text origin");
    // The caret ends the field, right after the last character typed.
    assert_close(caret.max_x(), content.max_x(), "caret right edge");
    assert_close(
        caret.x(),
        origin.x + layout.measurement().width,
        "caret after the text",
    );
    Ok(())
}

#[test]
fn text_input_scrolls_to_the_caret_wherever_it_moves() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name"));
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_TEXT)?;

    runtime.handle_event(window_id, key_without_text("Home"))?;
    let home = runtime.render(window_id)?;
    let content = text_input_content(&home);
    assert_eq!(text_input_scroll_x(&home), 0.0);
    assert_close(
        shaped_text_origin_for(&home, LONG_TEXT).x,
        content.x(),
        "text origin at the start",
    );
    assert_close(
        home.ime_composition_rect.expect("caret").x(),
        content.x(),
        "caret at the start",
    );

    // A step right of the field's end scrolls just far enough.
    for _ in 0..LONG_TEXT.len() / 2 {
        runtime.handle_event(window_id, key_without_text("ArrowRight"))?;
    }
    let middle = runtime.render(window_id)?;
    let layout = shaped_text_layout_for(&middle, LONG_TEXT);
    let caret = middle.ime_composition_rect.expect("caret");
    assert_close(caret.max_x(), content.max_x(), "caret right edge");
    assert_close(
        caret.x(),
        shaped_text_origin_for(&middle, LONG_TEXT).x + layout.caret_rect(LONG_TEXT.len() / 2).x(),
        "caret on its character boundary",
    );

    runtime.handle_event(window_id, key_without_text("End"))?;
    let end = runtime.render(window_id)?;
    assert_close(
        end.ime_composition_rect.expect("caret").max_x(),
        content.max_x(),
        "caret at the end",
    );
    Ok(())
}

#[test]
fn scrolled_text_input_hit_tests_and_selects_the_text_shown() -> Result<()> {
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name"));
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_TEXT)?;
    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let layout = shaped_text_layout_for(&output, LONG_TEXT);
    let origin = shaped_text_origin_for(&output, LONG_TEXT);

    let point = super::rect_center(content);
    let shown = layout
        .hit_test_point(Point::new(point.x - origin.x, 0.0))
        .utf8_offset;
    assert_ne!(
        shown,
        layout
            .hit_test_point(Point::new(point.x - content.x(), 0.0))
            .utf8_offset,
        "the click should land on different text once scrolled"
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, point, false),
    )?;
    let clicked = runtime.render(window_id)?;
    let editable = text_input_semantics(&clicked)
        .editable_text
        .clone()
        .expect("editable semantics");
    assert_eq!(editable.caret_offset, shown);
    // Clicking text in view leaves it where it is.
    assert_eq!(editable.scroll_x, text_input_scroll_x(&output));

    for _ in 0..3 {
        runtime.handle_event(window_id, shift_key("ArrowLeft"))?;
    }
    let selected = runtime.render(window_id)?;
    let selection = solid_fill_rects(&selected, theme.palette.selection);
    assert_eq!(selection.len(), 1);
    assert_close(
        selection[0].x(),
        origin.x + layout.caret_rect(shown - 3).x(),
        "selection start",
    );
    assert_close(
        selection[0].max_x(),
        origin.x + layout.caret_rect(shown).x(),
        "selection end",
    );
    Ok(())
}

#[test]
fn text_input_scrolls_back_when_its_text_gets_shorter() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name"));
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_TEXT)?;

    runtime.handle_event(window_id, command_key("a"))?;
    type_text(&mut runtime, window_id, "Ada")?;
    let output = runtime.render(window_id)?;

    assert_eq!(text_input_scroll_x(&output), 0.0);
    assert_close(
        shaped_text_origin_for(&output, "Ada").x,
        text_input_content(&output).x(),
        "text origin",
    );
    Ok(())
}

#[test]
fn text_input_keeps_a_long_composition_and_its_caret_in_view() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name"));
    focus_text_input(&mut runtime, window_id)?;

    let preedit = "にほんごをにゅうりょくしています";
    runtime.handle_event(window_id, Event::Ime(ImeEvent::CompositionStart))?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionUpdate {
            text: preedit.to_string(),
            cursor_range: Some(preedit.len()..preedit.len()),
        }),
    )?;
    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let layout = shaped_text_layout_for(&output, preedit);
    let caret = output.ime_composition_rect.expect("caret");

    assert!(layout.measurement().width > content.width());
    assert_close(caret.max_x(), content.max_x(), "caret right edge");
    assert_close(
        caret.x(),
        shaped_text_origin_for(&output, preedit).x + layout.measurement().width,
        "caret after the composition",
    );
    Ok(())
}

#[test]
fn password_input_scrolls_its_masked_text_like_a_text_input() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(PasswordInput::new("Password"));
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_TEXT)?;

    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let masked = super::PASSWORD_MASK.repeat(LONG_TEXT.len());
    let layout = shaped_text_layout_for(&output, &masked);
    let caret = output.ime_composition_rect.expect("caret");

    assert!(text_input_scroll_x(&output) > 0.0, "the text should scroll");
    assert_close(caret.max_x(), content.max_x(), "caret right edge");
    assert_close(
        caret.x(),
        shaped_text_origin_for(&output, &masked).x + layout.measurement().width,
        "caret after the text",
    );
    Ok(())
}

#[test]
fn unfocused_text_input_shows_the_start_of_a_long_value() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(TextInput::new("Name").value(LONG_TEXT));
    let output = runtime.render(window_id)?;

    assert_eq!(text_input_scroll_x(&output), 0.0);
    assert_close(
        shaped_text_origin_for(&output, LONG_TEXT).x,
        text_input_content(&output).x(),
        "text origin",
    );
    Ok(())
}

const LONG_PATH: &str = "/services/website/assets/images";
const ELLIPSIS: &str = "\u{2026}";

/// The width `text` takes in the default theme's body style.
fn body_text_width(text: &str) -> f32 {
    let style = DefaultTheme::default().body_text_style();
    TextSystem::new()
        .shape_text(
            text.to_string(),
            Size::new(f32::INFINITY, style.line_height),
            style,
            &FontRegistry::new(),
        )
        .expect("text should shape")
        .measurement()
        .width
}

/// The text a frame with one text input and nothing else that draws text
/// shows in it.
fn shown_text(output: &RenderOutput) -> String {
    let mut texts = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::DrawShapedText(run) = command
            && let Some(layout) = run.resolve(output.frame.text_layout_registry.as_ref())
        {
            texts.push(layout.text().to_string());
        }
    });
    let [text] = &texts[..] else {
        panic!("one text is drawn: {texts:?}");
    };
    text.clone()
}

/// Where the baseline of the drawn `text` is.
fn drawn_baseline(output: &RenderOutput, text: &str) -> f32 {
    shaped_text_origin_for(output, text).y
        + shaped_text_layout_for(output, text).lines()[0].baseline
}

/// Check that `shown` is `path` with its start left out to fit `room`: "…"
/// and the longest end of the path that starts at a separator and fits.
fn assert_end_of_path(shown: &str, path: &str, room: f32) {
    let end = shown
        .strip_prefix(ELLIPSIS)
        .unwrap_or_else(|| panic!("{shown:?} starts with an ellipsis"));
    assert!(
        path.ends_with(end) && end.starts_with('/') && end.len() < path.len(),
        "{shown:?} shows an end of {path:?}"
    );
    assert!(
        body_text_width(shown) <= room + 0.01,
        "{shown:?} fits {room}"
    );
    let longer = path[..path.len() - end.len()]
        .rfind('/')
        .filter(|&start| start > 0)
        .map(|start| format!("{ELLIPSIS}{}", &path[start..]));
    if let Some(longer) = longer {
        assert!(
            body_text_width(&longer) > room,
            "{longer:?} does not fit {room}, or {shown:?} would not be shown"
        );
    }
}

/// A field for [`LONG_PATH`] that shows the end of a path too wide for it.
fn path_input() -> TextInput {
    TextInput::new("Folder")
        .value(LONG_PATH)
        .elision(Elision::PATH)
}

/// A column with `field` in a box `width` wide over a button that takes the
/// focus from it.
fn field_and_button(width: f32, field: TextInput) -> (Runtime, sui_core::WindowId) {
    build_runtime(
        Stack::vertical()
            .with_child(SizedBox::new().width(width).child(field))
            .with_child(Button::new("Elsewhere")),
    )
}

/// Presses the button under the field, which takes the focus.
fn press_button(runtime: &mut Runtime, window_id: sui_core::WindowId) -> Result<()> {
    let output = runtime.render(window_id)?;
    let button = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics")
        .bounds;
    click(runtime, window_id, super::rect_center(button))
}

fn editable(output: &RenderOutput) -> sui_core::EditableTextSemantics {
    text_input_semantics(output)
        .editable_text
        .clone()
        .expect("text input should expose editable semantics")
}

fn select_range(
    runtime: &mut Runtime,
    window_id: sui_core::WindowId,
    start: usize,
    end: usize,
) -> Result<()> {
    let field = text_input_semantics(&runtime.render(window_id)?).id;
    runtime.handle_semantics_action(
        window_id,
        field,
        SemanticsActionRequest::SetSelection(SemanticsTextRange::new(start, end)),
    )?;
    Ok(())
}

/// The x of the place before the byte `offset` of the drawn `text`.
fn drawn_x(output: &RenderOutput, text: &str, offset: usize) -> f32 {
    shaped_text_origin_for(output, text).x
        + shaped_text_layout_for(output, text).caret_rect(offset).x()
}

#[test]
fn an_unfocused_text_input_shortens_a_long_value() -> Result<()> {
    let theme = DefaultTheme::default();

    // Cut at its end, with an ellipsis and nothing else said.
    let (mut runtime, window_id) = narrow_text_input(
        TextInput::new("Name")
            .value(LONG_TEXT)
            .text_overflow(TextOverflow::Ellipsis),
    );
    let output = runtime.render(window_id)?;
    let content = text_input_content(&output);
    let shown = shown_text(&output);
    let start = shown
        .strip_suffix(ELLIPSIS)
        .unwrap_or_else(|| panic!("{shown:?} ends in an ellipsis"));
    assert!(
        !start.is_empty() && LONG_TEXT.starts_with(start),
        "{shown:?}"
    );
    assert!(
        body_text_width(&shown) <= content.width() + 0.01,
        "{shown:?}"
    );
    // One more letter would not have fitted.
    let rest = &LONG_TEXT[start.len()..];
    let next = rest.len() - rest.trim_start().len() + 1;
    let more = format!("{}{ELLIPSIS}", &LONG_TEXT[..start.len() + next]);
    assert!(body_text_width(&more) > content.width(), "{more:?}");
    assert_close(
        shaped_text_origin_for(&output, &shown).x,
        content.x(),
        "a shortened value starts at the content edge",
    );
    assert_rect_approx_eq(draw_clip_rect_for(&output, &shown), content);
    assert_eq!(
        text_input_semantics(&output).value,
        Some(SemanticsValue::Text(LONG_TEXT.to_string()))
    );

    // From its start, in every look a field has. Each with what it keeps
    // free on the left and on the right of its text, and its text color.
    let padding = theme.metrics.text_input_padding;
    let own = TestPadding {
        left: 4.0,
        top: 4.0,
        right: 30.0,
        bottom: 4.0,
    };
    let disabled = theme.for_disabled_control().palette.text_disabled;
    for (case, field, left, right, color) in [
        (
            "plain",
            path_input(),
            padding.left,
            padding.right,
            theme.palette.text,
        ),
        (
            "with an icon",
            path_input().leading_icon(IconGlyph::Search),
            padding.left + 24.0,
            padding.right,
            theme.palette.text,
        ),
        (
            "with its own padding",
            path_input().padding(own),
            own.left,
            own.right,
            theme.palette.text,
        ),
        (
            "read only",
            path_input().read_only(true),
            padding.left,
            padding.right,
            theme.palette.text_muted,
        ),
        (
            "disabled",
            path_input().enabled(false),
            padding.left,
            padding.right,
            disabled,
        ),
    ] {
        let (mut runtime, window_id) = narrow_text_input(field);
        let output = runtime.render(window_id)?;
        let bounds = text_input_semantics(&output).bounds;
        let shown = shown_text(&output);
        assert_end_of_path(&shown, LONG_PATH, bounds.width() - left - right);
        assert_close(
            shaped_text_origin_for(&output, &shown).x,
            bounds.x() + left,
            case,
        );
        assert_color_approx_eq(text_run_for(&output, &shown).style.color, color);
        assert_eq!(
            text_input_semantics(&output).value,
            Some(SemanticsValue::Text(LONG_PATH.to_string())),
            "{case}"
        );
    }
    Ok(())
}

#[test]
fn elision_alone_shortens_and_an_explicit_clip_wins() {
    let shown = |field: TextInput| {
        let (mut runtime, window_id) = narrow_text_input(field);
        shown_text(&runtime.render(window_id).unwrap())
    };
    let field = || TextInput::new("Folder").value(LONG_PATH);

    // A field cuts its value at the edge unless told otherwise.
    assert_eq!(shown(field()), LONG_PATH);
    assert_eq!(shown(field().text_overflow(TextOverflow::Clip)), LONG_PATH);

    // What to leave out is enough to have it left out.
    let end = shown(field().elision(Elision::PATH));
    assert!(end.starts_with(&format!("{ELLIPSIS}/")), "{end:?}");
    assert_eq!(
        shown(
            field()
                .elision(Elision::PATH)
                .text_overflow(TextOverflow::Ellipsis)
        ),
        end
    );
    assert_eq!(
        shown(
            field()
                .text_overflow(TextOverflow::Ellipsis)
                .elision(Elision::PATH)
        ),
        end
    );

    // An ellipsis alone leaves out the end, as an elision that says so does.
    let start = shown(field().text_overflow(TextOverflow::Ellipsis));
    assert!(
        start.starts_with("/services") && start.ends_with(ELLIPSIS),
        "{start:?}"
    );
    assert_eq!(shown(field().elision(Elision::END)), start);

    // A field that previews the focus shows what a focused one does, and
    // one that previews a pointer what a field at rest does.
    assert_eq!(
        shown(
            field()
                .elision(Elision::PATH)
                .interaction_preview(InteractionPreview::Focused)
        ),
        LONG_PATH
    );
    assert_eq!(
        shown(
            field()
                .elision(Elision::PATH)
                .interaction_preview(InteractionPreview::Hovered)
        ),
        end
    );

    // A field told to cut at the edge does, whichever was said first.
    assert_eq!(
        shown(
            field()
                .elision(Elision::PATH)
                .text_overflow(TextOverflow::Clip)
        ),
        LONG_PATH
    );
    assert_eq!(
        shown(
            field()
                .text_overflow(TextOverflow::Clip)
                .elision(Elision::PATH)
        ),
        LONG_PATH
    );
}

#[test]
fn a_focused_text_input_shows_its_whole_value() -> Result<()> {
    let (mut runtime, window_id) =
        field_and_button(160.0, TextInput::new("Folder").elision(Elision::PATH));
    let shown = |runtime: &mut Runtime| -> Result<String> {
        let output = runtime.render(window_id)?;
        let mut texts = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(run) = command
                && let Some(layout) = run.resolve(output.frame.text_layout_registry.as_ref())
                && layout.text() != "Elsewhere"
            {
                texts.push(layout.text().to_string());
            }
        });
        Ok(texts.concat())
    };

    // Typed, the value scrolls with its caret, whole.
    focus_text_input(&mut runtime, window_id)?;
    type_text(&mut runtime, window_id, LONG_PATH)?;
    assert_eq!(shown(&mut runtime)?, LONG_PATH);
    assert!(text_input_scroll_x(&runtime.render(window_id)?) > 0.0);

    // So does a composition, which only a focused field has.
    let preedit = "\u{306b}\u{307b}\u{3093}\u{3054}";
    runtime.handle_event(window_id, Event::Ime(ImeEvent::CompositionStart))?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionUpdate {
            text: preedit.to_string(),
            cursor_range: Some(preedit.len()..preedit.len()),
        }),
    )?;
    assert_eq!(shown(&mut runtime)?, format!("{LONG_PATH}{preedit}"));

    // Without the focus the field shows the end of the path it holds.
    press_button(&mut runtime, window_id)?;
    let output = runtime.render(window_id)?;
    assert!(!text_input_semantics(&output).state.focused);
    assert_eq!(
        text_input_semantics(&output).value,
        Some(SemanticsValue::Text(LONG_PATH.to_string()))
    );
    let end = shown(&mut runtime)?;
    assert_end_of_path(&end, LONG_PATH, text_input_content(&output).width());

    // And with it again, all of it.
    runtime.handle_event(window_id, shift_key("Tab"))?;
    let output = runtime.render(window_id)?;
    assert!(text_input_semantics(&output).state.focused);
    assert_eq!(shown(&mut runtime)?, LONG_PATH);

    // A window that loses the focus takes it from its widgets.
    runtime.handle_event(window_id, Event::Window(WindowEvent::Focused(false)))?;
    let output = runtime.render(window_id)?;
    assert!(!text_input_semantics(&output).state.focused);
    assert_eq!(shown(&mut runtime)?, end);
    Ok(())
}

#[test]
fn a_value_at_its_natural_width_is_not_shortened() -> Result<()> {
    // A field is as wide as its value, its icon and its padding, and its
    // text area is what is left when icon and padding come off again. A
    // rounding step can leave that narrower than the value, which fits all
    // the same.
    const PATH: &str = "/services/website/assets/images/2026/originals";
    // Sizes off the eighths of a pixel, where text widths use every bit.
    for step in 0..120 {
        let mut theme = DefaultTheme::default();
        let size = 9.0 + step as f32 * 0.13;
        theme.typography.body_font_size = size;
        let (mut runtime, window_id) = build_runtime(
            Stack::vertical()
                .with_child(
                    TextInput::new("Folder")
                        .theme(theme)
                        .value(PATH)
                        .leading_icon(IconGlyph::Search)
                        .elision(Elision::PATH),
                )
                .with_child(Button::new("Elsewhere")),
        );
        let output = runtime.render(window_id)?;
        assert_eq!(
            shaped_text_layout_for(&output, PATH).text(),
            PATH,
            "at {size} px"
        );

        // It is the whole value that is shown, not a line fitted to the
        // field that happens to keep all of it: without the focus its
        // selection is painted, and it is where the field was scrolled to,
        // not at the edge.
        focus_text_input(&mut runtime, window_id)?;
        runtime.handle_event(window_id, key_without_text("End"))?;
        let scrolled = text_input_scroll_x(&runtime.render(window_id)?);
        assert!(scrolled > 0.0, "the caret behind the value needs room");
        press_button(&mut runtime, window_id)?;
        select_range(&mut runtime, window_id, 1, 9)?;
        let output = runtime.render(window_id)?;
        assert!(!text_input_semantics(&output).state.focused);
        assert_eq!(text_input_scroll_x(&output), scrolled, "at {size} px");
        assert_eq!(
            solid_fill_rects(&output, theme.palette.selection).len(),
            1,
            "at {size} px"
        );
    }
    Ok(())
}

#[test]
fn focusing_a_text_input_keeps_its_first_letter_in_place() -> Result<()> {
    let (mut runtime, window_id) = narrow_text_input(
        TextInput::new("Name")
            .value(LONG_TEXT)
            .text_overflow(TextOverflow::Ellipsis),
    );
    // With the caret at the start, the focus has nothing to scroll to.
    select_range(&mut runtime, window_id, 0, 0)?;
    let output = runtime.render(window_id)?;
    let shown = shown_text(&output);
    assert!(shown.ends_with(ELLIPSIS), "{shown:?}");
    let x = shaped_text_origin_for(&output, &shown).x;
    let baseline = drawn_baseline(&output, &shown);

    runtime.handle_event(window_id, key_without_text("Tab"))?;
    let output = runtime.render(window_id)?;
    assert!(text_input_semantics(&output).state.focused);
    assert_eq!(shown_text(&output), LONG_TEXT);
    assert_close(
        shaped_text_origin_for(&output, LONG_TEXT).x,
        x,
        "the first letter stays where it was",
    );
    assert_close(
        drawn_baseline(&output, LONG_TEXT),
        baseline,
        "the line stays where it was",
    );
    Ok(())
}

/// A field for [`LONG_PATH`] whose text area is as wide as `shown` and half
/// a pixel more, so it shows that.
fn field_that_shows(shown: &str) -> Result<(Runtime, sui_core::WindowId, RenderOutput)> {
    let padding = DefaultTheme::default().metrics.text_input_padding;
    let width = padding.left + padding.right + body_text_width(shown) + 0.5;
    let (mut runtime, window_id) = field_and_button(width, path_input());
    let output = runtime.render(window_id)?;
    Ok((runtime, window_id, output))
}

/// The texts a frame draws, without the label of the button.
fn field_text(output: &RenderOutput) -> String {
    let mut texts = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::DrawShapedText(run) = command
            && let Some(layout) = run.resolve(output.frame.text_layout_registry.as_ref())
            && layout.text() != "Elsewhere"
        {
            texts.push(layout.text().to_string());
        }
    });
    let [text] = &texts[..] else {
        panic!("the field draws one text: {texts:?}");
    };
    text.clone()
}

fn pointer_with_shift(kind: PointerEventKind, position: Point) -> Event {
    let Event::Pointer(mut pointer) = primary_pointer(kind, position, true) else {
        unreachable!("a pointer event");
    };
    pointer.modifiers.shift = true;
    Event::Pointer(pointer)
}

#[test]
fn a_press_on_a_shortened_value_puts_the_caret_where_it_was_pressed() -> Result<()> {
    let shown = format!("{ELLIPSIS}/assets/images");
    let assets = LONG_PATH.find("/assets").unwrap();
    // The place in the whole path of the byte `offset` of what is shown.
    let in_path = |offset: usize| LONG_PATH.len() - (shown.len() - offset);

    // Between two letters of "images".
    let pressed = shown.find("ages").unwrap();
    let (mut runtime, window_id, output) = field_that_shows(&shown)?;
    assert_eq!(field_text(&output), shown);
    let y = super::rect_center(text_input_content(&output)).y;
    let at = Point::new(drawn_x(&output, &shown, pressed), y);
    click(&mut runtime, window_id, at)?;
    let output = runtime.render(window_id)?;
    let caret = editable(&output);
    assert_eq!(caret.caret_offset, in_path(pressed));
    assert_eq!(
        caret.selection,
        SemanticsTextRange::new(in_path(pressed), in_path(pressed))
    );
    // The whole value shows now, with that place still under the pointer:
    // this field has no room to move it away.
    assert_eq!(field_text(&output), LONG_PATH);
    assert_close(
        drawn_x(&output, LONG_PATH, in_path(pressed)),
        at.x,
        "the pressed place stays under the pointer",
    );
    assert_close(
        output.ime_composition_rect.expect("caret").x(),
        at.x,
        "the caret is where the press was",
    );

    // On the "…": the nearest end of what is shown.
    let (mut runtime, window_id, output) = field_that_shows(&shown)?;
    let on_ellipsis = Point::new(drawn_x(&output, &shown, ELLIPSIS.len()) * 0.5 + 2.0, y);
    click(&mut runtime, window_id, on_ellipsis)?;
    assert_eq!(editable(&runtime.render(window_id)?).caret_offset, assets);

    // With Shift, the selection reaches from where the caret was to the
    // pressed place.
    let (mut runtime, window_id, output) = field_that_shows(&shown)?;
    select_range(&mut runtime, window_id, 3, 3)?;
    let output_with_caret = runtime.render(window_id)?;
    assert_eq!(field_text(&output_with_caret), shown);
    let at = Point::new(drawn_x(&output, &shown, pressed), y);
    runtime.handle_event(window_id, pointer_with_shift(PointerEventKind::Down, at))?;
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, at, false))?;
    let selected = editable(&runtime.render(window_id)?);
    assert_eq!(selected.caret_offset, in_path(pressed));
    assert_eq!(
        selected.selection,
        SemanticsTextRange::new(3, in_path(pressed))
    );

    // Where only "…" has room, it stands at the start of the last part.
    let padding = DefaultTheme::default().metrics.text_input_padding;
    let width = padding.left + padding.right + body_text_width(ELLIPSIS) + 1.0;
    let (mut runtime, window_id) = field_and_button(width, path_input().min_width(0.0));
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), ELLIPSIS);
    click(
        &mut runtime,
        window_id,
        super::rect_center(text_input_content(&output)),
    )?;
    assert_eq!(
        editable(&runtime.render(window_id)?).caret_offset,
        LONG_PATH.find("/images").unwrap()
    );
    Ok(())
}

#[test]
fn a_press_inside_a_letter_of_a_shortened_value_keeps_the_text_still() -> Result<()> {
    // A press chooses the nearer edge of the letter it is on. The whole value
    // that then shows has to stand where the shortened one stood, not with
    // that edge under the pointer.

    // Cut at its end, the value starts where the whole one does: it must not
    // scroll at all, wherever the press is.
    let field = || {
        TextInput::new("Name")
            .value(LONG_TEXT)
            .text_overflow(TextOverflow::Ellipsis)
    };
    let (mut runtime, window_id) = narrow_text_input(field());
    let output = runtime.render(window_id)?;
    let shown = shown_text(&output);
    let kept = shown.strip_suffix(ELLIPSIS).expect("cut at its end").len();
    assert!(kept > 8, "{shown:?}");
    let y = super::rect_center(text_input_content(&output)).y;
    let edge = |offset: usize| drawn_x(&output, &shown, offset);
    // The right half of a letter, the left half of the next one, and the "…".
    for (at, chosen) in [
        (edge(6) - (edge(6) - edge(5)) * 0.25, 6),
        (edge(6) + (edge(7) - edge(6)) * 0.25, 6),
        (edge(kept) + (edge(shown.len()) - edge(kept)) * 0.75, kept),
    ] {
        let (mut runtime, window_id) = narrow_text_input(field());
        let before = runtime.render(window_id)?;
        let origin = shaped_text_origin_for(&before, &shown);
        click(&mut runtime, window_id, Point::new(at, y))?;
        let after = runtime.render(window_id)?;
        assert_eq!(shown_text(&after), LONG_TEXT);
        assert_eq!(editable(&after).caret_offset, chosen, "a press at {at}");
        assert_eq!(text_input_scroll_x(&after), 0.0, "a press at {at}");
        assert_close(
            shaped_text_origin_for(&after, LONG_TEXT).x,
            origin.x,
            "the first letter stays where it was",
        );
    }

    // With its start left out, every letter that was shown stays where it
    // was.
    let shown = format!("{ELLIPSIS}/assets/images");
    let in_path = |offset: usize| LONG_PATH.len() - (shown.len() - offset);
    let pressed = shown.find("ages").unwrap();
    let letters =
        ["/assets", "ssets", "/images", "ages", "s"].map(|text| shown.rfind(text).unwrap());
    for quarter in [-0.25, 0.25] {
        let (mut runtime, window_id, before) = field_that_shows(&shown)?;
        assert_eq!(field_text(&before), shown);
        let y = super::rect_center(text_input_content(&before)).y;
        let edge = |offset: usize| drawn_x(&before, &shown, offset);
        // A quarter of a letter to one side of the edge between two letters.
        let letter = if quarter < 0.0 {
            edge(pressed) - edge(pressed - 1)
        } else {
            edge(pressed + 1) - edge(pressed)
        };
        let at = Point::new(edge(pressed) + letter * quarter, y);
        click(&mut runtime, window_id, at)?;
        let after = runtime.render(window_id)?;
        assert_eq!(field_text(&after), LONG_PATH);
        assert_eq!(editable(&after).caret_offset, in_path(pressed));
        for offset in letters {
            assert_close(
                drawn_x(&after, LONG_PATH, in_path(offset)),
                edge(offset),
                "a letter of the shortened value stays where it was",
            );
        }
    }
    Ok(())
}

/// Where a frame draws the character at the byte `offset` of `text`.
fn drawn_character(output: &RenderOutput, text: &str, offset: usize) -> Rect {
    let origin = shaped_text_origin_for(output, text);
    let layout = shaped_text_layout_for(output, text);
    let cluster = layout
        .clusters()
        .iter()
        .find(|cluster| cluster.byte_range.contains(&offset))
        .unwrap_or_else(|| panic!("{text:?} has a character at {offset}"));
    cluster.rect.translate(Vector::new(origin.x, origin.y))
}

#[test]
fn a_press_on_a_shortened_value_of_mixed_direction_keeps_the_text_still() -> Result<()> {
    // Where the direction changes, the caret before a character stands at
    // the end of the character before it, which can lie on the far side of
    // the next name. The shortened and the whole value are lined up by where
    // a character itself stands.
    const HEBREW_FOLDER: &str = "\u{5ea}\u{5de}\u{5d5}\u{5e0}\u{5d5}\u{5ea} \u{5de}\u{5d4}\u{5d7}\u{5d5}\u{5e4}\u{5e9}\u{5d4} \u{5d1}\u{5d0}\u{5d9}\u{5dc}\u{5ea}";
    const HEBREW_NAME: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    // The value, what the field shows of it, the character that is pressed
    // and the side of it, from 0 at its left edge to 1 at its right one,
    // the character the caret then stands before, and the room the field
    // has beside what it shows: enough for a caret at the right end of the
    // name, or so little that the end of the whole value can stand where
    // the end of the shortened one stood.
    let cases = [
        // A Hebrew name in a Hebrew folder, pressed on the right half of its
        // first letter, which is its rightmost one. In the whole value the
        // "/" before it reads right to left and stands right of the name.
        (
            format!("/home/{HEBREW_FOLDER}/{HEBREW_NAME}"),
            format!("{ELLIPSIS}/{HEBREW_NAME}"),
            HEBREW_NAME,
            0.75,
            HEBREW_NAME,
            4.0,
        ),
        // This suffix still fits with space left at its right edge.
        (
            format!("/home/{HEBREW_FOLDER}/{HEBREW_NAME}"),
            format!("{ELLIPSIS}/{HEBREW_NAME}"),
            HEBREW_NAME,
            0.75,
            HEBREW_NAME,
            54.0,
        ),
        // The same field, pressed on the "…": the "/" the caret goes before
        // cannot stay where it was, and the name still does.
        (
            format!("/home/{HEBREW_FOLDER}/{HEBREW_NAME}"),
            format!("{ELLIPSIS}/{HEBREW_NAME}"),
            ELLIPSIS,
            0.5,
            "/",
            // The "/" goes to the right of the name, and the caret with it.
            12.0,
        ),
        // A value that reads right to left, with Latin names at its end,
        // pressed on the left half of the first letter of the last name.
        (
            format!("{HEBREW_FOLDER}/docs/readme"),
            format!("{ELLIPSIS}/readme"),
            "readme",
            0.25,
            "readme",
            4.0,
        ),
    ];
    for (value, shown, pressed, side, chosen, spare) in cases {
        let padding = DefaultTheme::default().metrics.text_input_padding;
        let width = padding.left + padding.right + body_text_width(&shown) + spare;
        let (mut runtime, window_id) = field_and_button(
            width,
            TextInput::new("Folder")
                .value(value.clone())
                .elision(Elision::PATH),
        );
        let before = runtime.render(window_id)?;
        assert_eq!(field_text(&before), shown);
        let in_value = |offset: usize| value.len() - (shown.len() - offset);
        // The name: what the field shows behind the separator.
        let name = ELLIPSIS.len() + 1;
        let letters = shown[name..]
            .char_indices()
            .map(|(start, _)| name + start)
            .collect::<Vec<_>>();
        let places = letters
            .iter()
            .map(|offset| drawn_character(&before, &shown, *offset))
            .collect::<Vec<_>>();

        let on = drawn_character(&before, &shown, shown.rfind(pressed).unwrap());
        let at = Point::new(on.x() + on.width() * side, super::rect_center(on).y);
        click(&mut runtime, window_id, at)?;
        let after = runtime.render(window_id)?;
        let case = format!("{shown:?} pressed on {pressed:?}");
        assert_eq!(field_text(&after), value, "{case}");
        assert_eq!(
            editable(&after).caret_offset,
            in_value(shown.rfind(chosen).unwrap()),
            "{case}"
        );
        for (offset, place) in letters.iter().zip(places) {
            let now = drawn_character(&after, &value, in_value(*offset));
            assert!(
                (now.x() - place.x()).abs() < 0.01 && (now.max_x() - place.max_x()).abs() < 0.01,
                "{case}: the character at {offset} went from {place:?} to {now:?}"
            );
        }
    }
    Ok(())
}

/// A field 160 wide for a path whose last part alone fits it, with room to
/// spare, and the frame that shows "…/images" in it.
fn field_with_room_to_spare() -> Result<(Runtime, sui_core::WindowId, RenderOutput)> {
    const PATH: &str = "/services/a-website-with-quite-a-long-name/images";
    let (mut runtime, window_id) = field_and_button(
        160.0,
        TextInput::new("Folder").value(PATH).elision(Elision::PATH),
    );
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), format!("{ELLIPSIS}/images"));
    Ok((runtime, window_id, output))
}

const SPARE_PATH: &str = "/services/a-website-with-quite-a-long-name/images";

#[test]
fn a_second_press_reads_the_whole_value() -> Result<()> {
    let (mut runtime, window_id, output) = field_with_room_to_spare()?;
    let shown = format!("{ELLIPSIS}/images");
    let content = text_input_content(&output);
    let y = super::rect_center(content).y;
    click(
        &mut runtime,
        window_id,
        Point::new(drawn_x(&output, &shown, shown.len() - 2), y),
    )?;
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), SPARE_PATH);

    // The prefix now shows whole text in the place of the ellipsis.
    let at = Point::new(content.x() + 6.0, y);
    let origin = shaped_text_origin_for(&output, SPARE_PATH);
    let under_pointer = shaped_text_layout_for(&output, SPARE_PATH)
        .hit_test_point(Point::new(at.x - origin.x, 0.0))
        .utf8_offset;
    assert_ne!(
        under_pointer,
        SPARE_PATH.find("/images").unwrap(),
        "what the shortened value had there"
    );
    click(&mut runtime, window_id, at)?;
    assert_eq!(
        editable(&runtime.render(window_id)?).caret_offset,
        under_pointer
    );
    Ok(())
}

#[test]
fn a_small_movement_after_that_press_selects_nothing() -> Result<()> {
    let (mut runtime, window_id, output) = field_with_room_to_spare()?;
    let shown = format!("{ELLIPSIS}/images");
    let pressed = SPARE_PATH.len() - 2;
    let y = super::rect_center(text_input_content(&output)).y;
    let at = Point::new(drawn_x(&output, &shown, shown.len() - 2), y);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), SPARE_PATH);
    assert_close(
        drawn_x(&output, SPARE_PATH, pressed),
        at.x,
        "room after the suffix does not move the pressed text",
    );

    for moved in [1.0, 3.0, -3.0] {
        let to = Point::new(at.x + moved, y + 1.0);
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Move, to, true))?;
        let caret = editable(&runtime.render(window_id)?);
        assert_eq!(
            caret.selection,
            SemanticsTextRange::new(pressed, pressed),
            "moved by {moved}"
        );
        assert_eq!(caret.caret_offset, pressed, "moved by {moved}");
    }
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, at, false))?;
    let caret = editable(&runtime.render(window_id)?);
    assert_eq!(caret.selection, SemanticsTextRange::new(pressed, pressed));
    Ok(())
}

#[test]
fn a_press_on_a_short_suffix_keeps_the_drag_and_second_click_on_the_text() -> Result<()> {
    let shown = format!("{ELLIPSIS}/images");
    let pressed = SPARE_PATH.len() - 2;
    for draw_between in [false, true] {
        let (mut runtime, id, before) = field_with_room_to_spare()?;
        let content = text_input_content(&before);
        let at = Point::new(
            drawn_x(&before, &shown, shown.len() - 2),
            super::rect_center(content).y,
        );
        runtime.handle_event(id, primary_pointer(PointerEventKind::Down, at, true))?;
        if draw_between {
            let down = runtime.render(id)?;
            assert_close(drawn_x(&down, SPARE_PATH, pressed), at.x, "press");
            assert_eq!(editable(&down).caret_offset, pressed);
        }
        let to = Point::new(at.x + 4.0, at.y);
        runtime.handle_event(id, primary_pointer(PointerEventKind::Move, to, true))?;
        let dragging = runtime.render(id)?;
        let origin = shaped_text_origin_for(&dragging, SPARE_PATH);
        let layout = shaped_text_layout_for(&dragging, SPARE_PATH);
        let under_pointer = layout
            .hit_test_point(Point::new(to.x - origin.x, to.y - origin.y))
            .utf8_offset;
        assert!((pressed..=pressed + 1).contains(&under_pointer));
        assert_close(drawn_x(&dragging, SPARE_PATH, pressed), at.x, "drag");
        assert_close(
            editable(&dragging).scroll_x,
            content.x() - origin.x,
            "scroll",
        );
        assert_eq!(editable(&dragging).caret_offset, under_pointer);
        assert_eq!(
            editable(&dragging).selection,
            SemanticsTextRange::new(pressed, under_pointer)
        );
        // Cross the midpoint of the letter even on fonts with a wide "e".
        let end = Point::new(drawn_x(&dragging, SPARE_PATH, pressed + 1), at.y);
        runtime.handle_event(id, primary_pointer(PointerEventKind::Move, end, true))?;
        runtime.handle_event(id, primary_pointer(PointerEventKind::Up, end, false))?;
        let released = runtime.render(id)?;
        assert_eq!(
            editable(&released).selection,
            SemanticsTextRange::new(pressed, pressed + 1)
        );
        assert_close(released.ime_composition_rect.unwrap().x(), end.x, "release");
        let selection = solid_fill_rects(&released, DefaultTheme::default().palette.selection);
        assert_eq!(selection.len(), 1);
        assert_close(selection[0].x(), at.x, "selection start");
        assert_close(selection[0].max_x(), end.x, "selection end");

        let (mut runtime, id, _) = field_with_room_to_spare()?;
        click(&mut runtime, id, at)?;
        if draw_between {
            let first = runtime.render(id)?;
            assert_close(drawn_x(&first, SPARE_PATH, pressed), at.x, "first click");
        }
        click(&mut runtime, id, at)?;
        let second = runtime.render(id)?;
        assert_eq!(
            editable(&second).selection,
            SemanticsTextRange::new(pressed, pressed)
        );
        assert_close(
            second.ime_composition_rect.unwrap().x(),
            at.x,
            "second click",
        );
        assert_close(drawn_x(&second, SPARE_PATH, pressed), at.x, "second click");
    }
    Ok(())
}

#[test]
fn a_short_suffix_releases_its_extra_space_on_cancel_blur_edit_or_resize() -> Result<()> {
    let press = |output: &RenderOutput| {
        let shown = format!("{ELLIPSIS}/images");
        Point::new(
            drawn_x(output, &shown, shown.len() - 2),
            super::rect_center(text_input_content(output)).y,
        )
    };
    let (mut runtime, id, before) = field_with_room_to_spare()?;
    let at = press(&before);
    runtime.handle_event(id, primary_pointer(PointerEventKind::Down, at, true))?;
    let shifted = runtime.render(id)?;
    runtime.handle_event(id, primary_pointer(PointerEventKind::Cancel, at, false))?;
    let cancelled = runtime.render(id)?;
    assert!(editable(&cancelled).scroll_x < editable(&shifted).scroll_x);
    assert_eq!(editable(&cancelled).caret_offset, SPARE_PATH.len() - 2);
    press_button(&mut runtime, id)?;
    let blurred = runtime.render(id)?;
    assert_eq!(field_text(&blurred), format!("{ELLIPSIS}/images"));
    assert_eq!(editable(&blurred).scroll_x, 0.0);
    click(&mut runtime, id, at)?;
    let clicked = runtime.render(id)?;
    press_button(&mut runtime, id)?;
    runtime.handle_event(id, shift_key("Tab"))?;
    assert!(editable(&runtime.render(id)?).scroll_x < editable(&clicked).scroll_x);

    let field = TextInput::new("Folder")
        .value(SPARE_PATH)
        .elision(Elision::PATH);
    let (mut runtime, id) = build_runtime(field);
    let resize = |width| Event::Window(WindowEvent::Resized(Size::new(width, 44.0)));
    runtime.handle_event(id, resize(160.0))?;
    let at = press(&runtime.render(id)?);
    runtime.handle_event(id, primary_pointer(PointerEventKind::Down, at, true))?;
    runtime.handle_event(id, resize(640.0))?;
    let resized = runtime.render(id)?;
    assert_eq!(editable(&resized).scroll_x, 0.0);
    assert_eq!(editable(&resized).caret_offset, SPARE_PATH.len() - 2);
    runtime.handle_event(id, primary_pointer(PointerEventKind::Up, at, false))?;

    let (mut runtime, id, before) = field_with_room_to_spare()?;
    click(&mut runtime, id, press(&before))?;
    let clicked = runtime.render(id)?;
    runtime.handle_event(id, key_without_text("Backspace"))?;
    let edited = runtime.render(id)?;
    assert!(editable(&edited).scroll_x < editable(&clicked).scroll_x);
    assert_eq!(editable(&edited).caret_offset, SPARE_PATH.len() - 3);
    Ok(())
}

#[test]
fn a_drag_from_a_shortened_value_ends_under_the_pointer() -> Result<()> {
    let (mut runtime, window_id, output) = field_with_room_to_spare()?;
    let shown = format!("{ELLIPSIS}/images");
    let pressed = SPARE_PATH.len() - 2;
    let content = text_input_content(&output);
    let y = super::rect_center(content).y;
    let at = Point::new(drawn_x(&output, &shown, shown.len() - 2), y);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), SPARE_PATH);

    // To a letter of the whole value that is on screen, left of the press.
    let to = Point::new(content.x() + 10.0, y);
    assert!(at.x - to.x > 3.0);
    let origin = shaped_text_origin_for(&output, SPARE_PATH);
    let under_pointer = shaped_text_layout_for(&output, SPARE_PATH)
        .hit_test_point(Point::new(to.x - origin.x, 0.0))
        .utf8_offset;
    assert!(under_pointer < pressed);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Move, to, true))?;
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, to, false))?;
    let selected = editable(&runtime.render(window_id)?);
    assert_eq!(selected.caret_offset, under_pointer);
    assert_eq!(
        selected.selection,
        SemanticsTextRange::new(under_pointer, pressed)
    );
    Ok(())
}

#[test]
fn a_drag_that_is_cancelled_or_ends_in_a_disabled_field_ends() -> Result<()> {
    // A field shows its whole value while a selection is dragged in it. A
    // drag that never gets its release must not leave the field that way.
    let shown = format!("{ELLIPSIS}/assets/images");
    let press_at = |output: &RenderOutput| {
        Point::new(
            drawn_x(output, &shown, shown.len() - 3),
            super::rect_center(text_input_content(output)).y,
        )
    };

    // The pointer is taken away from the field, as it is when the window
    // loses the focus.
    let (mut runtime, window_id) = field_and_button(160.0, path_input());
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), shown);
    let at = press_at(&output);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    assert_eq!(field_text(&runtime.render(window_id)?), LONG_PATH);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Cancel, at, false),
    )?;
    press_button(&mut runtime, window_id)?;
    let output = runtime.render(window_id)?;
    assert!(!text_input_semantics(&output).state.focused);
    assert_eq!(field_text(&output), shown, "after a cancelled drag");

    // A host may report the released button only through the empty mask.
    let (mut runtime, window_id) = field_and_button(160.0, path_input());
    let at = press_at(&runtime.render(window_id)?);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    let mut up = primary_pointer(PointerEventKind::Up, at, false);
    if let Event::Pointer(pointer) = &mut up {
        pointer.button = None;
    }
    runtime.handle_event(window_id, up)?;
    runtime.handle_event(window_id, Event::Window(WindowEvent::Focused(false)))?;
    assert_eq!(field_text(&runtime.render(window_id)?), shown);

    // The field is disabled while the button is down.
    let enabled = Signal::new(true);
    let (mut runtime, window_id) =
        field_and_button(160.0, path_input().enabled_from(enabled.clone()));
    let output = runtime.render(window_id)?;
    assert_eq!(field_text(&output), shown);
    let at = press_at(&output);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
    assert_eq!(field_text(&runtime.render(window_id)?), LONG_PATH);
    enabled.set(false);
    runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, at, false))?;
    press_button(&mut runtime, window_id)?;
    let output = runtime.render(window_id)?;
    let field = text_input_semantics(&output);
    assert!(field.state.disabled && !field.state.focused);
    assert_eq!(
        field_text(&output),
        shown,
        "after a drag in a disabled field"
    );
    Ok(())
}

#[test]
fn a_shortened_text_input_reports_its_whole_value() -> Result<()> {
    let (mut runtime, window_id) = field_and_button(160.0, path_input());
    // Scroll the whole value to its end, then leave the field.
    focus_text_input(&mut runtime, window_id)?;
    runtime.handle_event(window_id, key_without_text("End"))?;
    let scrolled = text_input_scroll_x(&runtime.render(window_id)?);
    assert!(scrolled > 0.0);
    press_button(&mut runtime, window_id)?;
    select_range(&mut runtime, window_id, 2, 7)?;

    let output = runtime.render(window_id)?;
    assert!(field_text(&output).starts_with(ELLIPSIS));
    let node = text_input_semantics(&output);
    assert!(!node.state.focused);
    assert_eq!(
        node.value,
        Some(SemanticsValue::Text(LONG_PATH.to_string()))
    );
    let caret = editable(&output);
    assert_eq!(caret.selection, SemanticsTextRange::new(2, 7));
    assert_eq!(caret.caret_offset, 7);
    // What is on screen starts at the edge of the field.
    assert_eq!(caret.scroll_x, 0.0);

    // The whole value is still scrolled to where it was.
    runtime.handle_event(window_id, shift_key("Tab"))?;
    let output = runtime.render(window_id)?;
    assert!(text_input_semantics(&output).state.focused);
    assert!(text_input_scroll_x(&output) > 0.0);
    Ok(())
}

#[test]
fn a_shortened_value_hides_its_selection_until_focused() -> Result<()> {
    let theme = DefaultTheme::default();
    let selection = SelectionScope::new();
    let (mut runtime, window_id) =
        field_and_button(160.0, path_input().selectable(selection.clone()));
    select_range(&mut runtime, window_id, 1, 9)?;

    // The selection is kept and can be copied, but what is on screen is
    // not the text it is in.
    let output = runtime.render(window_id)?;
    assert!(field_text(&output).starts_with(ELLIPSIS));
    assert_eq!(editable(&output).selection, SemanticsTextRange::new(1, 9));
    assert_eq!(selection.selected_text().as_deref(), Some("services"));
    assert!(solid_fill_rects(&output, theme.palette.selection).is_empty());

    runtime.handle_event(window_id, key_without_text("Tab"))?;
    let output = runtime.render(window_id)?;
    assert!(text_input_semantics(&output).state.focused);
    assert_eq!(field_text(&output), LONG_PATH);
    assert_eq!(editable(&output).selection, SemanticsTextRange::new(1, 9));
    assert_eq!(solid_fill_rects(&output, theme.palette.selection).len(), 1);
    Ok(())
}

#[test]
fn a_shortened_value_keeps_its_baseline() -> Result<()> {
    // A path whose start is set in other fonts than its end, so what is left
    // of it is not laid out as tall as the whole path.
    const PATH: &str = "/\u{8cc7}\u{6599}/\u{5199}\u{771f}/\u{0e20}\u{0e32}\u{0e1e}/assets/images";
    let field = || TextInput::new("Folder").value(PATH);
    let frame = |field: TextInput| -> Result<RenderOutput> {
        let (mut runtime, window_id) = narrow_text_input(field);
        runtime.render(window_id)
    };

    let whole = frame(field())?;
    let shortened = frame(field().elision(Elision::PATH))?;
    let shown = shown_text(&shortened);
    assert_eq!(shown_text(&whole), PATH);
    assert!(
        shown.starts_with(ELLIPSIS) && shown.ends_with("/images"),
        "{shown:?}"
    );
    assert_close(
        drawn_baseline(&shortened, &shown),
        drawn_baseline(&whole, PATH),
        "the baseline of the shortened value",
    );
    // The field is the size it has without the option.
    assert_rect_approx_eq(
        text_input_semantics(&shortened).bounds,
        text_input_semantics(&whole).bounds,
    );

    let cut = frame(field().text_overflow(TextOverflow::Ellipsis))?;
    let shown = shown_text(&cut);
    assert!(shown.ends_with(ELLIPSIS), "{shown:?}");
    assert_close(
        drawn_baseline(&cut, &shown),
        drawn_baseline(&whole, PATH),
        "the baseline of the value cut at its end",
    );
    Ok(())
}

#[test]
fn a_shortened_value_follows_its_signal_width_and_theme() -> Result<()> {
    const OTHER_PATH: &str = "/services/website/reports/2026/quarterly";
    let field = |value: Signal<String>| {
        TextInput::new("Folder")
            .bind_value(value)
            .elision(Elision::PATH)
    };
    // What a field shows, and where.
    let drawn = |output: &RenderOutput| {
        let shown = shown_text(output);
        let origin = shaped_text_origin_for(output, &shown);
        (shown, origin)
    };
    // The first frame of a new field with this value, width and theme.
    let fresh = |value: &str, width: f32, theme: DefaultTheme| -> Result<_> {
        let (mut runtime, window_id) = build_runtime(crate::ThemeScope::fixed(
            theme,
            field(Signal::new(value.to_string())),
        ));
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(width, 60.0))),
        )?;
        Ok(drawn(&runtime.render(window_id)?))
    };

    let comfortable = DefaultTheme::default();
    let compact = DefaultTheme::compact();
    let value = Signal::new(LONG_PATH.to_string());
    let theme = Signal::new(comfortable);
    let (mut runtime, window_id) =
        build_runtime(crate::ThemeScope::new(theme.clone(), field(value.clone())));
    let resize = |runtime: &mut Runtime, width: f32| {
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(width, 60.0))),
        )
    };
    // Frames in which nothing changed, which keep what was painted.
    let settle = |runtime: &mut Runtime| -> Result<RenderOutput> {
        runtime.render(window_id)?;
        runtime.render(window_id)?;
        runtime.render(window_id)
    };

    resize(&mut runtime, 170.0)?;
    let first = drawn(&settle(&mut runtime)?);
    assert_eq!(first, fresh(LONG_PATH, 170.0, comfortable)?);
    assert!(first.0.starts_with(ELLIPSIS), "{first:?}");

    // Another value.
    value.set(OTHER_PATH.to_string());
    let other = drawn(&settle(&mut runtime)?);
    assert_eq!(other, fresh(OTHER_PATH, 170.0, comfortable)?);
    assert!(other.0.ends_with("/quarterly"), "{other:?}");
    assert_ne!(other.0, first.0);

    // Less room, then more.
    resize(&mut runtime, 120.0)?;
    let narrow = drawn(&settle(&mut runtime)?);
    assert_eq!(narrow, fresh(OTHER_PATH, 120.0, comfortable)?);
    assert!(narrow.0.len() < other.0.len(), "{narrow:?}");
    resize(&mut runtime, 240.0)?;
    let wide = drawn(&settle(&mut runtime)?);
    assert_eq!(wide, fresh(OTHER_PATH, 240.0, comfortable)?);
    assert!(wide.0.len() > other.0.len(), "{wide:?}");

    // Another text size.
    theme.set(compact);
    let small = drawn(&settle(&mut runtime)?);
    assert_eq!(small, fresh(OTHER_PATH, 240.0, compact)?);

    // Room for all of it.
    resize(&mut runtime, 600.0)?;
    let whole = drawn(&settle(&mut runtime)?);
    assert_eq!(whole.0, OTHER_PATH);
    assert_eq!(whole, fresh(OTHER_PATH, 600.0, compact)?);
    Ok(())
}

const FLOOD_TEXT_LAYOUT_CACHE_KIND: &str = "flood-text-layout-cache";

/// A root with a text input that, when told to, lays out more texts than
/// the text layout cache keeps, so that the cache drops what it held before.
/// It notes which layout the field has of its whole value after each
/// measure.
struct FieldInCacheFlood {
    field: TextInput,
    pending: bool,
    whole: Rc<RefCell<Vec<Option<sui_text::TextLayoutMetadata>>>>,
}

impl Widget for FieldInCacheFlood {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Custom(custom) = event
            && custom.kind == FLOOD_TEXT_LAYOUT_CACHE_KIND
        {
            self.pending = true;
            ctx.request_measure();
            ctx.set_handled();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if std::mem::take(&mut self.pending) {
            for index in 0..6_000 {
                let document = sui_text::TextDocument::from_plain_text(
                    index.to_string(),
                    TextStyle::default(),
                );
                let request = sui_text::TextLayoutRequest::new(document);
                ctx.layout().layout_document(request).unwrap();
            }
        }
        let width = constraints.max.width.min(160.0);
        let size = self.field.measure(
            ctx,
            Constraints::new(
                Size::new(width, constraints.min.height),
                Size::new(width, constraints.max.height),
            ),
        );
        self.whole.borrow_mut().push(
            self.field
                .display_layout
                .as_ref()
                .map(|layout| layout.metadata()),
        );
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.field.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.field.paint(ctx);
    }
}

/// A font whose family `name` is renamed to `family`, a name of the same
/// length that no machine has a font of. Text that asks for `family` is
/// shaped with this font once it is registered, and with no other font
/// before, wherever the test runs.
fn renamed_font(font: &[u8], name: &str, family: &str) -> Vec<u8> {
    assert_eq!(family.len(), name.len(), "a name of the same length");
    let mut font = font.to_vec();
    // The names of a font are text in two bytes a character, or in one.
    let wide = |name: &str| {
        name.encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>()
    };
    let mut renamed = 0;
    for (from, to) in [
        (wide(name), wide(family)),
        (name.as_bytes().to_vec(), family.as_bytes().to_vec()),
    ] {
        let mut at = 0;
        while let Some(found) = font[at..]
            .windows(from.len())
            .position(|bytes| bytes == from)
        {
            font[at + found..at + found + from.len()].copy_from_slice(&to);
            at += found + from.len();
            renamed += 1;
        }
    }
    assert!(renamed > 0, "the font names its family");
    font
}

#[test]
fn a_shortened_value_refits_when_a_font_supplies_only_the_ellipsis() -> Result<()> {
    const FAMILY: &str = "Sui Probe";
    let mut font = renamed_font(
        include_bytes!("../../../sui-text/assets/NotoSans-Regular.ttf"),
        "Noto Sans",
        FAMILY,
    );
    // Restrict the test face to a single mapping. Its ellipsis uses the
    // bundled A outline, deliberately different from a normal ellipsis.
    let cmap = font[12..]
        .chunks_exact(16)
        .find(|entry| &entry[..4] == b"cmap")
        .unwrap();
    let start = u32::from_be_bytes(cmap[8..12].try_into().unwrap()) as usize;
    let mapping = [
        0x0000_0001_u32, // One encoding record.
        0x0003_000a,     // Microsoft Unicode, full repertoire.
        12,              // Offset of the subtable.
        0x000c_0000,     // Format 12.
        28,
        0,
        1, // Length, language, group count.
        0x2026,
        0x2026,
        36, // First and last code point, first glyph.
    ];
    for (bytes, word) in font[start..].chunks_exact_mut(4).zip(mapping) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let field = |width| -> Result<_> {
        let field = TextInput::new("Name")
            .value("AAAAAAAgAgAgAgAgAgAgAgAgAgAgAgAgAgAgAgAgAg")
            .text_style(TextStyle {
                font_families: Some(sui_text::FontFamilyStack::new(FAMILY, &[])),
                font_size: 15.0,
                line_height: 22.0,
                ..TextStyle::default()
            })
            .text_overflow(TextOverflow::Ellipsis);
        let (mut runtime, id) = build_runtime(field);
        runtime.handle_event(
            id,
            Event::Window(WindowEvent::Resized(Size::new(width, 55.0))),
        )?;
        Ok((runtime, id))
    };
    let drawn = |output: &RenderOutput| {
        let text = shown_text(output);
        assert!(text.ends_with(ELLIPSIS));
        let layout = shaped_text_layout_for(output, &text);
        (text, layout.measurement().width, layout.glyphs().to_vec())
    };
    // A narrower ellipsis can also leave room for another character.
    for width in [154.0, 159.5] {
        let (mut runtime, id) = field(width)?;
        let before = drawn(&runtime.render(id)?);
        runtime.register_font_bytes(font.clone())?;
        let updated = drawn(&runtime.render(id)?);
        let (mut fresh, id) = field(width)?;
        fresh.register_font_bytes(font.clone())?;
        let expected = drawn(&fresh.render(id)?);
        assert_eq!(expected.2.last().unwrap().glyph_id, 36);
        assert_ne!(before, expected);
        assert_eq!(updated, expected, "at {width} px");
    }
    Ok(())
}

#[test]
fn a_shortened_value_is_fitted_again_after_a_font_arrives() -> Result<()> {
    // The field asks for a family that an application registers later. Until
    // then its text is shaped with the next family of its theme. Both are
    // bundled fonts under names that no machine has, so that no frame of
    // this test is drawn with a font of the machine.
    const FAMILY: &str = "Sui Probe";
    const STAND_IN: &str = "Sui Before";
    let font = renamed_font(
        include_bytes!("../../../sui-text/assets/NotoSans-Regular.ttf"),
        "Noto Sans",
        FAMILY,
    );
    let stand_in = renamed_font(
        include_bytes!("../../../sui-text/assets/NotoSerif-Variable.ttf"),
        "Noto Serif",
        STAND_IN,
    );
    let theme_with = |sans: crate::ThemeFontStack| {
        let mut theme = DefaultTheme::default();
        theme.fonts.sans = sans;
        theme
    };
    let theme = theme_with(crate::ThemeFontStack {
        primary: FAMILY,
        fallbacks: &[STAND_IN],
    });
    let field = |theme: DefaultTheme, value: Signal<String>| {
        let whole = Rc::new(RefCell::new(Vec::new()));
        let root = FieldInCacheFlood {
            field: TextInput::new("Folder")
                .theme(theme)
                .bind_value(value)
                .elision(Elision::PATH),
            pending: false,
            whole: Rc::clone(&whole),
        };
        (root, whole)
    };
    // What a frame shows of the value: the text, and the glyphs it is drawn
    // with.
    let drawn = |output: &RenderOutput| {
        let shown = shown_text(output);
        let layout = shaped_text_layout_for(output, &shown);
        (shown, layout.measurement(), layout.glyphs().to_vec())
    };

    let value = Signal::new(LONG_PATH.to_string());
    let (root, whole) = field(theme, value.clone());
    let (mut runtime, window_id) = build_runtime(root);
    runtime.register_font_bytes(stand_in.clone())?;
    let before = runtime.render(window_id)?;
    assert!(shown_text(&before).starts_with(ELLIPSIS));

    // The first frame after registration must use the new family even
    // while the previous frame is holding the old layout.
    runtime.register_font_bytes(font.clone())?;
    assert!(runtime.needs_render(window_id)?);
    let immediate = runtime.render(window_id)?;

    // Force eviction as well, then request the same value again.
    runtime.handle_event(
        window_id,
        Event::Custom(CustomEvent::new(FLOOD_TEXT_LAYOUT_CACHE_KIND)),
    )?;
    for _ in 0..4 {
        runtime.render(window_id)?;
    }
    // The value is laid out again, in the same width and with the same text.
    value.mark_changed();
    let after = runtime.render(window_id)?;

    // A field that had the font from its first frame on.
    let (fresh_root, _) = field(theme, Signal::new(LONG_PATH.to_string()));
    let (mut fresh_runtime, fresh_window) = build_runtime(fresh_root);
    fresh_runtime.register_font_bytes(stand_in.clone())?;
    fresh_runtime.register_font_bytes(font)?;
    let fresh = fresh_runtime.render(fresh_window)?;

    // A field that asks for the font that stands in, and has no other.
    let (stand_in_root, _) = field(
        theme_with(crate::ThemeFontStack {
            primary: STAND_IN,
            fallbacks: &[],
        }),
        Signal::new(LONG_PATH.to_string()),
    );
    let (mut stand_in_runtime, stand_in_window) = build_runtime(stand_in_root);
    stand_in_runtime.register_font_bytes(stand_in)?;
    let with_stand_in = stand_in_runtime.render(stand_in_window)?;

    // What this test stands on: the first frame was drawn with the font that
    // stands in, which is another than the one that arrives, and the whole
    // value was laid out again with that one.
    assert_eq!(
        drawn(&before),
        drawn(&with_stand_in),
        "the first frame was shaped with the font that stands in"
    );
    assert_ne!(
        drawn(&before),
        drawn(&fresh),
        "the first frame was shaped without the font"
    );
    let whole = whole.borrow();
    let (first, last) = (
        whole.first().copied().flatten(),
        whole.last().copied().flatten(),
    );
    assert!(first.is_some() && last.is_some(), "{whole:?}");
    assert_ne!(
        first, last,
        "the whole value was laid out again with the font"
    );

    assert_eq!(drawn(&immediate), drawn(&fresh));
    assert_eq!(drawn(&after), drawn(&fresh));
    Ok(())
}

const CUT_AT_START_KIND: &str = "cut-at-start";
const SHOW_WHOLE_KIND: &str = "show-whole";

/// A widget that owns a text input and, when told to, tells it to leave out
/// the start of its value, or to show the whole of it: what an application
/// does that keeps the field as a part of its own widget and builds it anew.
struct OwnsField {
    field: TextInput,
}

impl Widget for OwnsField {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let Event::Custom(custom) = event else {
            return;
        };
        let field = std::mem::replace(&mut self.field, TextInput::new(""));
        self.field = match custom.kind.as_str() {
            CUT_AT_START_KIND => field.elision(Elision::PATH),
            SHOW_WHOLE_KIND => field.text_overflow(TextOverflow::Clip),
            _ => field,
        };
        ctx.request_paint();
        ctx.set_handled();
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let width = constraints.max.width.min(160.0);
        self.field.measure(
            ctx,
            Constraints::new(
                Size::new(width, constraints.min.height),
                Size::new(width, constraints.max.height),
            ),
        )
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.field.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.field.paint(ctx);
    }
}

#[test]
fn a_shortened_value_follows_a_changed_elision() -> Result<()> {
    // The line a field keeps from one paint to the next was fitted with an
    // elision. Told another, the field has to fit its value again, though
    // the value, its layout and the width are what they were.
    let (mut runtime, window_id) = build_runtime(OwnsField {
        field: TextInput::new("Folder")
            .value(LONG_PATH)
            .text_overflow(TextOverflow::Ellipsis),
    });
    let before = shown_text(&runtime.render(window_id)?);
    let start = before.strip_suffix(ELLIPSIS).expect("cut at its end");
    assert!(
        !start.is_empty() && LONG_PATH.starts_with(start),
        "{before:?}"
    );

    runtime.handle_event(
        window_id,
        Event::Custom(CustomEvent::new(CUT_AT_START_KIND)),
    )?;
    let after = shown_text(&runtime.render(window_id)?);
    let end = after
        .strip_prefix(ELLIPSIS)
        .unwrap_or_else(|| panic!("{after:?} leaves out its start"));
    assert!(
        end.starts_with('/') && LONG_PATH.ends_with(end),
        "{after:?}"
    );

    // Built anew to cut its value at the edge, the field shows all of it,
    // which is what the guide tells a widget with a field of its own to do.
    runtime.handle_event(window_id, Event::Custom(CustomEvent::new(SHOW_WHOLE_KIND)))?;
    assert_eq!(shown_text(&runtime.render(window_id)?), LONG_PATH);
    Ok(())
}

#[test]
fn a_long_placeholder_ends_in_an_ellipsis() -> Result<()> {
    const HINT: &str = "Search every folder of the workspace by its name";
    const PATH_HINT: &str = "/a/folder/of/the/workspace/or/another";
    let field = |hint: &str| TextInput::new("Search").placeholder(hint);

    // Cut at the edge unless told otherwise.
    let (mut runtime, window_id) = narrow_text_input(field(HINT));
    let whole = runtime.render(window_id)?;
    assert_eq!(shown_text(&whole), HINT);

    for (hint, field) in [
        (HINT, field(HINT).text_overflow(TextOverflow::Ellipsis)),
        // A placeholder never loses its start, whatever a value would.
        (PATH_HINT, field(PATH_HINT).elision(Elision::PATH)),
    ] {
        let (mut runtime, window_id) = narrow_text_input(field);
        let output = runtime.render(window_id)?;
        let content = text_input_content(&output);
        let shown = shown_text(&output);
        let start = shown
            .strip_suffix(ELLIPSIS)
            .unwrap_or_else(|| panic!("{shown:?} ends in an ellipsis"));
        assert!(!start.is_empty() && hint.starts_with(start), "{shown:?}");
        assert!(
            body_text_width(&shown) <= content.width() + 0.01,
            "{shown:?}"
        );
        // Its ink starts at the content edge, on the baseline it has whole.
        assert_close(
            text_run_for(&output, &shown).rect.x(),
            content.x(),
            "the ink of the placeholder",
        );
        if hint == HINT {
            assert_close(
                drawn_baseline(&output, &shown),
                drawn_baseline(&whole, HINT),
                "the baseline of the placeholder",
            );
        }

        // With the focus it reads the same, and a press finds no text.
        click(
            &mut runtime,
            window_id,
            Point::new(content.max_x() - 4.0, super::rect_center(content).y),
        )?;
        let output = runtime.render(window_id)?;
        assert!(text_input_semantics(&output).state.focused);
        assert_eq!(shown_text(&output), shown);
        assert_eq!(editable(&output).caret_offset, 0);
        assert_eq!(
            text_input_semantics(&output).value,
            Some(SemanticsValue::Text(String::new()))
        );
    }
    Ok(())
}

#[test]
fn text_input_ignores_process_key_without_text() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextInput::new("Name")
            .placeholder("Type a name")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent {
            key: "Process".to_string(),
            code: "KeyA".to_string(),
            text: None,
            state: KeyState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
            is_composing: false,
        }),
    )?;

    assert!(changes.borrow().is_empty());

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .unwrap();
    assert_eq!(
        input.value,
        Some(sui_core::SemanticsValue::Text(String::new()))
    );
    Ok(())
}

#[test]
fn button_obeys_minimum_size() {
    let output = render(Button::new("Go").min_width(140.0).min_height(40.0));
    assert_eq!(output.frame.viewport, Size::new(140.0, 40.0));
}

#[test]
fn button_preserves_sdr_palette_when_hdr_mode_disabled() {
    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::Disabled;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_hdr(Color::linear_display_p3(1.35, 0.28, 0.22, 1.0));

    let visuals = Button::primary("Go").theme(theme).resolved_visuals(true);
    let fills = solid_fill_colors(&render(Button::primary("Go").theme(theme)));

    assert_eq!(visuals.background, theme.palette.accent);
    assert_eq!(visuals.border, theme.palette.accent_border_focus);
    assert_eq!(visuals.focus_ring, Some(theme.palette.focus_ring));
    assert_eq!(visuals.label_color, theme.palette.accent_text);
    assert_eq!(visuals.label_peak_lift, theme.hdr.luminance.reference_white);
    assert!(visuals.chrome_style.is_none());
    assert_eq!(fills.first().copied(), Some(theme.palette.accent));
    assert_ne!(
        fills.first().copied(),
        theme.hdr.color_roles.accent.hdr,
        "disabled mode should paint the SDR accent, not the HDR token"
    );
}

#[test]
fn tonal_button_observes_output_only_when_its_label_cap_depends_on_it() {
    use sui_runtime::{OutputColorRange, set_window_output_color_range};

    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::FullHdr;
    theme.hdr.luminance.reference_white = 1.0;
    for (cap, changes) in [(1.25, false), (0.5, true)] {
        theme.hdr.policy.max_large_area_lift = cap;
        let (mut runtime, window) = build_runtime(
            Button::new("Caption")
                .theme(theme)
                .text_style(TextStyle::new(Color::WHITE)),
        );
        set_window_output_color_range(window, OutputColorRange::Standard);
        let initial = runtime.render(window).unwrap();
        assert_eq!(
            first_shaped_text(&initial).color_override,
            Some(Color::WHITE)
        );
        assert!(!runtime.needs_render(window).unwrap());
        set_window_output_color_range(window, OutputColorRange::HighDynamicRange);
        assert_eq!(runtime.needs_render(window).unwrap(), changes);
        let updated = runtime.render(window).unwrap();
        assert_eq!(
            first_shaped_text(&updated).color_override.unwrap().red,
            cap.min(1.0)
        );
    }
}

#[test]
fn hdr_buttons_fall_back_to_what_the_output_can_show() {
    use sui_runtime::{OutputColorRange, set_window_output_color_range};

    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::FullHdr;
    theme.hdr.luminance.semantic_accent = 1.3;
    theme.hdr.policy.max_large_area_lift = 1.4;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_wide_gamut(Color::display_p3(0.1, 0.6, 1.0, 1.0))
        .with_hdr(Color::linear_display_p3(0.8, 2.4, 3.2, 1.0));
    let background = |output: &RenderOutput| {
        solid_fill_colors(output)
            .first()
            .copied()
            .expect("the button paints its background")
    };
    let lifted = |color: Color| {
        let linear = color.to_linear_srgb();
        linear.red.max(linear.green).max(linear.blue) > 1.0
    };

    let (mut runtime, window_id) = build_runtime(Button::primary("Go").theme(theme));
    // Without a platform to say what the output shows, the theme applies.
    assert!(lifted(background(&runtime.render(window_id).unwrap())));

    // An sRGB SDR output gets the SDR accent...
    set_window_output_color_range(window_id, OutputColorRange::Standard);
    assert!(
        runtime.needs_render(window_id).unwrap(),
        "a change of output repaints what depends on it"
    );
    assert_eq!(
        background(&runtime.render(window_id).unwrap()),
        theme.palette.accent
    );

    // ...a wide-gamut SDR output the wide-gamut accent, not lifted...
    set_window_output_color_range(window_id, OutputColorRange::WideGamut);
    assert_eq!(
        background(&runtime.render(window_id).unwrap()),
        Color::display_p3(0.1, 0.6, 1.0, 1.0)
    );

    // ...and an HDR output the lifted HDR accent.
    set_window_output_color_range(window_id, OutputColorRange::HighDynamicRange);
    assert!(lifted(background(&runtime.render(window_id).unwrap())));
}

#[test]
fn button_can_resolve_constrained_hdr_accent_style() {
    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::ConstrainedHdr;
    theme.hdr.luminance.semantic_accent = 1.18;
    theme.hdr.policy.max_large_area_lift = 1.22;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_hdr(Color::linear_display_p3(1.28, 0.42, 0.30, 1.0));

    let visuals = Button::primary("Go").theme(theme).resolved_visuals(true);
    let chrome_style = visuals.chrome_style.expect("hdr accent style present");

    assert_eq!(visuals.background, chrome_style.color);
    assert!(visuals.border.red <= theme.hdr.policy.max_large_area_lift);
    assert_ne!(visuals.background, theme.palette.accent);
    assert_eq!(chrome_style.peak_lift, 1.18);
    assert!((chrome_style.color.red - chrome_style.peak_lift).abs() < f32::EPSILON);
    assert!(visuals.focus_ring.is_some());
}

#[test]
fn button_hdr_style_keeps_label_at_reference_white() {
    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::ConstrainedHdr;
    theme.hdr.luminance.semantic_accent = 1.2;
    theme.hdr.policy.max_large_area_lift = 1.25;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_hdr(Color::linear_display_p3(1.20, 0.36, 0.30, 1.0));

    let visuals = Button::primary("Go").theme(theme).resolved_visuals(false);

    assert_eq!(visuals.label_color, theme.palette.accent_text);
    assert_eq!(visuals.label_peak_lift, theme.hdr.luminance.reference_white);
    assert!(visuals.label_peak_lift <= theme.hdr.policy.max_large_area_lift);
}

#[test]
fn button_centers_label_within_available_content_width() {
    let theme = DefaultTheme::default();
    let optical = render(Button::new("Go").min_width(140.0));
    let optical_label = first_text_run(&optical).rect;

    assert!(optical_label.x() > theme.metrics.button_padding.left);
    assert!(optical_label.max_y() <= optical.frame.viewport.height);
}

#[test]
fn button_optically_centers_label_ink_with_side_bearings() {
    let mut style = DefaultTheme::default().button_text_style();
    style.font_size = 48.0;
    style.line_height = 56.0;
    let candidates = ["j", "T.", "f)", "(f", "AV", "To", "WA", "1"];
    let (label, offset) = candidates
        .iter()
        .find_map(|candidate| {
            let measurement = TextSystem::new()
                .measure_text(candidate.to_string(), style.clone(), &FontRegistry::new())
                .ok()?;
            let offset = measurement.bounds.x() + (measurement.bounds.width() * 0.5)
                - (measurement.width * 0.5);
            (offset.abs() > 0.75).then_some((*candidate, offset))
        })
        .expect("test font should expose a label with asymmetric side bearings");
    let output = render(Button::new(label).text_style(style).min_width(220.0));
    let text = first_shaped_text(&output);
    let ink_bounds = text.translated_bounds();
    let ink_center = ink_bounds.x() + (ink_bounds.width() * 0.5);
    let control_center = output.frame.viewport.width * 0.5;

    assert!(offset.abs() > 0.75);
    assert!((ink_center - control_center).abs() < 0.75);
}

#[test]
fn button_window_option_keeps_button_label_centered() {
    let (mut runtime, window_id) = build_runtime(Button::new("Go").min_width(140.0));
    set_window_render_options(
        window_id,
        WindowRenderOptions::new(true, 1.0).with_optical_vertical_text_alignment_enabled(false),
    );
    let geometric = runtime.render(window_id).unwrap();
    clear_window_render_options(window_id);
    let text = first_shaped_text(&geometric);
    let layout = text
        .resolve(geometric.frame.text_layout_registry.as_ref())
        .expect("button label layout should resolve");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let actual_visual_center =
        text.origin.y + line.baseline + visual_center(layout.measurement(), false);
    let control_center = geometric.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn button_label_visual_center_matches_control_center() {
    let output = render(Button::new("Go").min_width(140.0));
    let text = first_shaped_text(&output);
    let layout = text
        .resolve(output.frame.text_layout_registry.as_ref())
        .expect("button label layout should resolve");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let actual_visual_center =
        text.origin.y + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn button_label_visual_center_respects_asymmetric_padding() {
    let padding = TestPadding {
        left: 12.0,
        top: 4.0,
        right: 12.0,
        bottom: 20.0,
    };
    let output = render(
        Button::new("Go")
            .padding(padding)
            .min_width(140.0)
            .min_height(64.0),
    );
    let text = first_shaped_text(&output);
    let layout = text
        .resolve(output.frame.text_layout_registry.as_ref())
        .expect("button label layout should resolve");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let actual_visual_center =
        text.origin.y + line.baseline + optical_visual_center(layout.measurement());
    let content_center =
        padding.top + ((output.frame.viewport.height - padding.top - padding.bottom) * 0.5);

    assert!((actual_visual_center - content_center).abs() < 0.75);
}

#[test]
fn button_persistent_label_visual_center_matches_control_center() {
    let output = render(Button::new("Apply").min_width(140.0));
    let text = first_shaped_text(&output);
    let layout = text
        .resolve(output.frame.text_layout_registry.as_ref())
        .expect("button label layout should resolve");
    let line = layout
        .lines()
        .first()
        .expect("button label should contain one line");
    let actual_visual_center =
        text.origin.y + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn button_constrained_label_clips_around_the_control_center() {
    const CONTROL_SIZE: Size = Size::new(160.0, 14.0);
    let theme = DefaultTheme::default();
    let style = TextStyle {
        font_size: 28.0,
        line_height: 34.0,
        ..theme.button_text_style()
    };
    let output = render(
        SizedBox::new()
            .size(CONTROL_SIZE)
            .child(Button::new("Centered").theme(theme).text_style(style)),
    );
    let text = first_shaped_text(&output);
    let layout = text
        .resolve(output.frame.text_layout_registry.as_ref())
        .expect("constrained button label layout should resolve");
    let line = layout
        .lines()
        .first()
        .expect("constrained button label should contain one line");
    let clip = draw_clip_rect_for(&output, "Centered");
    let control_center = CONTROL_SIZE.height * 0.5;
    let visual_center = text.origin.y + line.baseline + optical_visual_center(layout.measurement());

    assert!(
        clip.height() < layout.measurement().height,
        "fixture must actually constrain the label: clip={clip:?}, measurement={:?}",
        layout.measurement()
    );
    assert!(
        (clip.y() + (clip.height() * 0.5) - control_center).abs() < 0.01,
        "the visible label slice must remain centered in the control: {clip:?}"
    );
    assert!(
        (visual_center - control_center).abs() < 0.75,
        "the label itself must remain centered before clipping"
    );
}

#[test]
fn switch_label_visual_center_matches_control_center() {
    let output = render(Switch::new("Airplane mode"));
    let text = first_text_run(&output);
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("switch label should shape");
    let line = layout
        .lines()
        .first()
        .expect("switch label should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn switch_label_visual_center_ignores_asymmetric_padding() {
    let output = render(Switch::new("Wifi").padding(TestPadding {
        left: 8.0,
        top: 0.0,
        right: 8.0,
        bottom: 18.0,
    }));
    let text = first_text_run(&output);
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("switch label should shape");
    let line = layout
        .lines()
        .first()
        .expect("switch label should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let track_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - track_center).abs() < 0.75);
}

#[test]
fn switch_thumb_follows_the_toggle_state_in_every_scheme() {
    for theme in [
        DefaultTheme::light(),
        DefaultTheme::dark(),
        DefaultTheme::high_contrast(),
        DefaultTheme::neutral_dark(),
    ] {
        let on = Switch::new("Wifi")
            .checked(true)
            .theme(theme)
            .resolved_visuals(false);
        assert_eq!(on.thumb_color, theme.palette.accent_text);
        assert_eq!(on.track_color, theme.palette.accent);

        let off = Switch::new("Wifi").theme(theme).resolved_visuals(false);
        assert_eq!(off.thumb_color, theme.palette.border_control);
        assert_eq!(off.track_border, theme.palette.border_control);
        assert_eq!(off.track_color, theme.palette.field);

        let fills = solid_fill_colors(&render(Switch::new("Wifi").theme(theme)));
        assert!(fills.contains(&theme.palette.border_control));
    }
}

#[test]
fn switch_on_state_can_use_emissive_indicator_role() {
    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::ConstrainedHdr;
    theme.hdr.luminance.emissive_indicator = 1.3;
    theme.hdr.policy.max_constrained_lift = 1.35;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_hdr(Color::linear_display_p3(1.30, 0.48, 0.32, 1.0));

    let visuals = Switch::new("Wifi")
        .checked(true)
        .theme(theme)
        .resolved_visuals(false);
    let indicator_style = visuals
        .indicator_style
        .expect("emissive indicator style present");

    assert_eq!(visuals.track_color, indicator_style.color);
    assert_eq!(
        indicator_style.peak_lift,
        resolve_luminance_role(&theme.hdr, WidgetLuminanceRole::EmissiveIndicator)
    );
    assert_eq!(visuals.label_peak_lift, theme.hdr.luminance.reference_white);
}

#[test]
fn switch_label_readability_preserved_when_hdr_mode_disabled() {
    let mut theme = DefaultTheme::default();
    theme.hdr.mode = HdrThemeMode::Disabled;
    theme.hdr.color_roles.accent = SemanticColorToken::from_sdr(theme.palette.accent)
        .with_hdr(Color::linear_display_p3(1.34, 0.40, 0.30, 1.0));

    let visuals = Switch::new("Wifi")
        .checked(true)
        .theme(theme)
        .resolved_visuals(true);

    assert_eq!(visuals.label_color, theme.palette.text);
    assert_eq!(visuals.label_peak_lift, theme.hdr.luminance.reference_white);
    assert!(visuals.indicator_style.is_none());
}

#[test]
fn switch_constrained_hdr_does_not_overshoot_full_hdr_limits() {
    let mut constrained = DefaultTheme::default();
    constrained.hdr.mode = HdrThemeMode::ConstrainedHdr;
    constrained.hdr.luminance.emissive_indicator = 2.5;
    constrained.hdr.policy.max_constrained_lift = 1.3;
    constrained.hdr.policy.max_emissive_lift = 2.1;
    constrained.hdr.color_roles.accent = SemanticColorToken::from_sdr(constrained.palette.accent)
        .with_hdr(Color::linear_display_p3(2.5, 0.48, 0.32, 1.0));

    let mut full = constrained;
    full.hdr.mode = HdrThemeMode::FullHdr;

    let constrained_visuals = Switch::new("Wifi")
        .checked(true)
        .theme(constrained)
        .resolved_visuals(false);
    let full_visuals = Switch::new("Wifi")
        .checked(true)
        .theme(full)
        .resolved_visuals(false);
    let constrained_track = solid_fill_colors(&render(
        Switch::new("Wifi").checked(true).theme(constrained),
    ));
    let full_track = solid_fill_colors(&render(Switch::new("Wifi").checked(true).theme(full)));

    let constrained_peak = constrained_visuals
        .indicator_style
        .expect("constrained indicator style")
        .peak_lift;
    let full_peak = full_visuals
        .indicator_style
        .expect("full indicator style")
        .peak_lift;

    assert_eq!(constrained_peak, 1.3);
    assert_eq!(full_peak, 2.1);
    assert!(constrained_peak < full_peak);
    assert!(constrained_track.contains(&constrained_visuals.track_color));
    assert!(full_track.contains(&full_visuals.track_color));
    assert!((constrained_visuals.track_color.red - constrained_peak).abs() < f32::EPSILON);
    assert!((full_visuals.track_color.red - full_peak).abs() < f32::EPSILON);
}

#[test]
fn radio_button_label_visual_center_matches_control_center() {
    let output = render(RadioButton::new("Option A"));
    let text = first_text_run(&output);
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("radio button label should shape");
    let line = layout
        .lines()
        .first()
        .expect("radio button label should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn radio_group_first_label_visual_center_matches_row_center() {
    let output = render(RadioGroup::new("Choices").options(["Alpha", "Beta"]));
    let text = text_run_for(&output, "Alpha");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("radio group label should shape");
    let line = layout
        .lines()
        .first()
        .expect("radio group label should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let theme = DefaultTheme::default();
    let row_center = super::default_form_control_height(&theme) * 0.5;

    assert!((actual_visual_center - row_center).abs() < 0.75);
}

#[test]
fn toggle_and_radio_labels_preserve_tall_measurements_and_control_centering() {
    let mut theme = DefaultTheme::default();
    theme.text.sm.size = 28.0;
    theme.text.sm.line_height = 10.0;
    theme.sync_derived_fields();
    theme.metrics.min_height = 56.0;

    let checkbox = render(Checkbox::new("Accept").theme(theme));
    assert_tall_body_text_centered(
        &checkbox,
        "Accept",
        theme,
        checkbox.frame.viewport.height * 0.5,
    );

    let switch = render(Switch::new("Wifi").theme(theme));
    assert_tall_body_text_centered(&switch, "Wifi", theme, switch.frame.viewport.height * 0.5);

    let radio_button = render(RadioButton::new("Option A").theme(theme));
    assert_tall_body_text_centered(
        &radio_button,
        "Option A",
        theme,
        radio_button.frame.viewport.height * 0.5,
    );

    let radio_group = render(
        RadioGroup::new("Choices")
            .theme(theme)
            .options(["Alpha", "Beta"]),
    );
    assert_tall_body_text_centered(&radio_group, "Alpha", theme, theme.metrics.min_height * 0.5);
}

#[test]
fn controls_default_to_native_form_height() {
    let theme = DefaultTheme::default();
    let expected = super::default_form_control_height(&theme);

    macro_rules! assert_default_height {
        ($widget:expr, $name:literal) => {{
            let height = render($widget).frame.viewport.height;
            assert!(
                (height - expected).abs() < 0.01,
                "expected {} height to match native form height {}, got {}",
                $name,
                expected,
                height
            );
        }};
    }

    assert_default_height!(Button::new("Go"), "button");
    assert_default_height!(Checkbox::new("Subscribe"), "checkbox");
    assert_default_height!(Switch::new("Enabled"), "switch");
    assert_default_height!(RadioButton::new("Manual"), "radio button");
    assert_default_height!(
        RadioGroup::new("Choices").options(["Alpha"]),
        "single-row radio group"
    );
    assert_default_height!(Slider::new("Opacity"), "slider");
    assert_default_height!(NumberInput::new("Size"), "number input");
    assert_default_height!(Select::new("Blend mode").options(["Normal"]), "select");
    assert_default_height!(TextInput::new("Name"), "text input");
}

#[test]
fn button_theme_is_public_and_changes_metrics_and_typography() {
    let mut theme = DefaultTheme::default();
    theme.metrics.button_min_width = 156.0;
    theme.metrics.min_height = 52.0;
    theme.typography.body_font_size = 16.0;
    theme.typography.body_line_height = 24.0;
    theme.palette.accent_text = Color::rgba(0.10, 0.12, 0.15, 1.0);

    let output = render(Button::primary("Theme").theme(theme));

    assert_eq!(output.frame.viewport, Size::new(156.0, 52.0));
    let label = first_text_run(&output);
    assert_eq!(label.style.font_size, 16.0);
    assert_eq!(label.style.line_height, 24.0);
    assert_eq!(label.style.color, theme.palette.accent_text);
}

#[test]
fn separator_theme_when_reads_current_theme() {
    let mut theme = DefaultTheme::dark();
    theme.metrics.separator_thickness = 3.0;

    let separator = Separator::vertical().theme_when(move || theme);

    assert_eq!(
        separator.resolved_theme().colors.scheme,
        theme.colors.scheme
    );
    assert_eq!(separator.resolved_thickness(), 3.0);
}

#[test]
fn label_theme_uses_default_widget_typography() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 15.0;
    theme.typography.body_line_height = 22.0;
    theme.palette.text = Color::rgba(0.78, 0.82, 0.90, 1.0);

    let output = render(Label::new("Body").theme(theme));
    let label = first_text_run(&output);

    assert_eq!(label.style.font_size, 15.0);
    assert_eq!(label.style.line_height, 22.0);
    assert_eq!(label.style.color, theme.palette.text);
}

#[test]
fn button_scales_border_width_for_hidpi() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(Button::new("HiDPI"));

    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::ScaleFactorChanged {
            scale_factor: 2.0,
            raw_dpi: Some(192.0),
            suggested_size: None,
        }),
    )?;

    let output = runtime.render(window_id)?;
    let stroke = output
        .frame
        .scene
        .commands()
        .iter()
        .find_map(|command| match command {
            SceneCommand::StrokePath { stroke, .. } => Some(*stroke),
            _ => None,
        })
        .expect("button border stroke command present");

    assert_eq!(stroke.width, 0.5);
    Ok(())
}

#[test]
fn text_input_scales_caret_width_for_hidpi() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextInput::new("Name").value("Ada"));

    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::ScaleFactorChanged {
            scale_factor: 2.0,
            raw_dpi: Some(192.0),
            suggested_size: None,
        }),
    )?;
    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;

    let output = runtime.render(window_id)?;

    assert_eq!(
        output
            .ime_composition_rect
            .expect("focused text input caret")
            .width(),
        1.0
    );
    Ok(())
}

#[test]
fn switch_toggles_and_reports_switch_semantics() -> Result<()> {
    let states = Rc::new(RefCell::new(Vec::new()));
    let on_toggle = Rc::clone(&states);
    let (mut runtime, window_id) =
        build_runtime(Switch::new("Airplane mode").on_change(move |checked| {
            on_toggle.borrow_mut().push(checked);
        }));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(12.0, 12.0), false),
    )?;

    assert_eq!(states.borrow().as_slice(), &[true]);

    let output = runtime.render(window_id)?;
    let switch = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Switch)
        .expect("switch semantics present");
    assert_eq!(switch.state.checked, Some(sui_core::ToggleState::Checked));
    Ok(())
}

#[test]
fn radio_group_applies_typed_semantic_text_value_through_selection_callback() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        RadioGroup::new("Mode")
            .options(["Alpha", "Beta", "Gamma"])
            .selected(0)
            .on_change(move |index, value| on_change.borrow_mut().push((index, value))),
    );
    let group_id = runtime
        .render(window_id)?
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioGroup)
        .expect("radio group semantics present")
        .id;

    assert!(runtime.handle_semantics_action(
        window_id,
        group_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("Beta".to_string())),
    )?);
    assert!(!runtime.handle_semantics_action(
        window_id,
        group_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("Missing".to_string())),
    )?);
    assert_eq!(changes.borrow().as_slice(), &[(1, "Beta".to_string())]);

    let group = runtime
        .render(window_id)?
        .semantics
        .into_iter()
        .find(|node| node.id == group_id)
        .expect("radio group semantics remain present");
    assert_eq!(group.value, Some(SemanticsValue::Text("Beta".to_string())));
    Ok(())
}

#[test]
fn slider_accepts_keyboard_adjustment_and_reports_range_semantics() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        Slider::new("Opacity")
            .range(0.0, 1.0)
            .step(0.25)
            .value(0.0)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(12.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("ArrowRight", KeyState::Pressed)),
    )?;

    assert!(
        changes
            .borrow()
            .last()
            .is_some_and(|value| (*value - 0.25).abs() < 1e-6)
    );

    let output = runtime.render(window_id)?;
    let slider = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present");
    assert_eq!(
        slider.value,
        Some(SemanticsValue::Range {
            value: 0.25,
            min: 0.0,
            max: 1.0,
        })
    );
    assert_eq!(slider.numeric_step, Some(0.25));
    Ok(())
}

#[test]
fn slider_applies_typed_semantic_numeric_actions_through_step_and_callbacks() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        Slider::new("Opacity")
            .range(0.0, 1.0)
            .step(0.25)
            .value(0.25)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );
    let slider_id = runtime
        .render(window_id)?
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present")
        .id;

    assert!(runtime.handle_semantics_action(
        window_id,
        slider_id,
        SemanticsActionRequest::Increment,
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        slider_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Number(0.88)),
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        slider_id,
        SemanticsActionRequest::Decrement,
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        slider_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Range {
            value: 0.24,
            min: -100.0,
            max: 100.0,
        }),
    )?);
    assert!(!runtime.handle_semantics_action(
        window_id,
        slider_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("invalid".to_string())),
    )?);

    assert_eq!(changes.borrow().as_slice(), &[0.5, 1.0, 0.75, 0.25]);
    let slider = runtime
        .render(window_id)?
        .semantics
        .into_iter()
        .find(|node| node.id == slider_id)
        .expect("slider semantics remain present");
    assert_eq!(
        slider.value,
        Some(SemanticsValue::Range {
            value: 0.25,
            min: 0.0,
            max: 1.0,
        })
    );
    assert_eq!(slider.numeric_step, Some(0.25));
    Ok(())
}

#[test]
fn slider_value_when_syncs_external_value() -> Result<()> {
    let value = Rc::new(RefCell::new(0.25));
    let value_reader = Rc::clone(&value);
    let (mut runtime, window_id) = build_runtime(
        Slider::new("Opacity")
            .range(0.0, 1.0)
            .step(0.01)
            .value_when(move || *value_reader.borrow()),
    );

    let output = runtime.render(window_id)?;
    let slider = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present");
    assert_eq!(
        slider.value,
        Some(SemanticsValue::Range {
            value: 0.25,
            min: 0.0,
            max: 1.0,
        })
    );
    assert_eq!(slider.numeric_step, Some(0.01));

    *value.borrow_mut() = 0.75;
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(200.0, 32.0))),
    )?;
    let output = runtime.render(window_id)?;
    let slider = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present after external update");
    assert_eq!(
        slider.value,
        Some(SemanticsValue::Range {
            value: 0.75,
            min: 0.0,
            max: 1.0,
        })
    );
    assert_eq!(slider.numeric_step, Some(0.01));
    Ok(())
}

#[test]
fn slider_value_when_updates_on_repaint_without_slider_event() -> Result<()> {
    let value = Rc::new(RefCell::new(0.25));
    let value_reader = Rc::clone(&value);
    let theme = DefaultTheme::default();
    let (mut runtime, window_id) = build_runtime(ExternalValueInvalidationHost::new(
        SizedBox::new().width(200.0).height(32.0).child(
            Slider::new("Opacity")
                .range(0.0, 1.0)
                .step(0.01)
                .value_when(move || *value_reader.borrow()),
        ),
    ));

    let initial = runtime.render(window_id)?;
    let initial_thumb_x = slider_thumb_center_x(&initial, theme.palette.accent);

    *value.borrow_mut() = 0.75;
    runtime.handle_event(
        window_id,
        Event::Custom(CustomEvent::new(INVALIDATE_EXTERNAL_SLIDER_VALUE_KIND)),
    )?;
    let updated = runtime.render(window_id)?;
    let updated_thumb_x = slider_thumb_center_x(&updated, theme.palette.accent);
    assert!(
        updated_thumb_x > initial_thumb_x + 40.0,
        "expected repaint-only external value change to move slider thumb from {initial_thumb_x} to the right, got {updated_thumb_x}"
    );

    let slider = updated
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present after repaint-only external update");
    assert_eq!(
        slider.value,
        Some(SemanticsValue::Range {
            value: 0.75,
            min: 0.0,
            max: 1.0,
        })
    );
    Ok(())
}

#[test]
fn slider_on_change_with_ctx_receives_value() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new().width(200.0).height(32.0).child(
            Slider::new("Opacity")
                .range(0.0, 1.0)
                .step(0.01)
                .on_change_with_ctx(move |ctx, value| {
                    on_change.borrow_mut().push(value);
                    ctx.request_semantics();
                }),
        ),
    );
    let output = runtime.render(window_id)?;
    let slider = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present");
    let position = Point::new(
        slider.bounds.x() + (slider.bounds.width() * 0.5),
        slider.bounds.y() + (slider.bounds.height() * 0.5),
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, position, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, position, false),
    )?;

    assert!(
        changes
            .borrow()
            .last()
            .is_some_and(|value| (*value - 0.5).abs() < 1e-6)
    );
    Ok(())
}

#[test]
fn slider_clears_hover_state_after_pointer_moves_off_control() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        Slider::new("Opacity").range(0.0, 1.0).step(0.25).value(0.5),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(20.0, 20.0), false),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(4.0, 4.0), false),
    )?;

    let output = runtime.render(window_id)?;
    let slider = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Slider)
        .expect("slider semantics present");
    assert!(!slider.state.hovered);
    Ok(())
}

#[test]
fn number_input_nudges_value_and_exposes_numeric_semantics() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        NumberInput::new("Count")
            .range(0.0, 10.0)
            .step(2.0)
            .value(4.0)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("ArrowUp", KeyState::Pressed)),
    )?;

    assert_eq!(changes.borrow().as_slice(), &[6.0]);

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("spinbox semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Range {
            value: 6.0,
            min: 0.0,
            max: 10.0,
        })
    );
    assert_eq!(input.numeric_step, Some(2.0));
    Ok(())
}

#[test]
fn number_input_applies_typed_semantic_numeric_actions_through_step_and_callbacks() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        NumberInput::new("Count")
            .range(0.0, 10.0)
            .step(2.0)
            .precision(0)
            .value(4.0)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );
    let input_id = runtime
        .render(window_id)?
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("number input semantics present")
        .id;

    assert!(runtime.handle_semantics_action(
        window_id,
        input_id,
        SemanticsActionRequest::Increment,
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        input_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Range {
            value: 9.0,
            min: -100.0,
            max: 100.0,
        }),
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        input_id,
        SemanticsActionRequest::Decrement,
    )?);
    assert!(runtime.handle_semantics_action(
        window_id,
        input_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Number(3.1)),
    )?);

    assert_eq!(changes.borrow().as_slice(), &[6.0, 10.0, 8.0, 4.0]);
    let input = runtime
        .render(window_id)?
        .semantics
        .into_iter()
        .find(|node| node.id == input_id)
        .expect("number input semantics remain present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Range {
            value: 4.0,
            min: 0.0,
            max: 10.0,
        })
    );
    assert_eq!(input.numeric_step, Some(2.0));
    Ok(())
}

#[test]
fn number_input_preserves_raw_text_while_typing() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        NumberInput::new("Count")
            .range(0.0, 10.0)
            .precision(2)
            .value(0.0)
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 16.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Backspace", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("2", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new(".", KeyState::Pressed)),
    )?;

    assert_eq!(changes.borrow().as_slice(), &[2.0]);

    let output = runtime.render(window_id)?;
    let run = text_run_for(&output, "2.");
    assert_eq!(run.text, "2.");

    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("spinbox semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Range {
            value: 2.0,
            min: 0.0,
            max: 10.0,
        })
    );
    assert_eq!(input.numeric_step, Some(1.0));
    Ok(())
}

#[test]
fn number_input_clears_hover_state_after_pointer_moves_off_control() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        NumberInput::new("Count")
            .range(0.0, 10.0)
            .step(1.0)
            .value(4.0),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(20.0, 20.0), false),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(4.0, 4.0), false),
    )?;

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("spinbox semantics present");
    assert!(!input.state.hovered);
    Ok(())
}

#[test]
fn number_input_retains_stepper_ink_when_feathering_is_enabled() {
    let root = crate::Padding::all(
        12.0,
        NumberInput::new("Count")
            .range(0.0, 20.0)
            .step(1.0)
            .value(12.0),
    );

    let (feathered_output, feathered_image) = render_rgba(root, true);
    let number_input_bounds = feathered_output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .map(|node| node.bounds)
        .expect("number input semantics present");

    let (_, hard_image) = render_rgba(
        crate::Padding::all(
            12.0,
            NumberInput::new("Count")
                .range(0.0, 20.0)
                .step(1.0)
                .value(12.0),
        ),
        false,
    );

    let stepper_crop = Rect::new(
        number_input_bounds.max_x() - 32.0,
        number_input_bounds.y(),
        32.0,
        number_input_bounds.height(),
    );
    let feathered_ink = dark_pixel_count(&feathered_image, stepper_crop, 224);
    let hard_ink = dark_pixel_count(&hard_image, stepper_crop, 224);

    assert!(
        feathered_ink * 3 >= hard_ink * 2,
        "feathered number-input stepper lost too much dark ink (feathered={feathered_ink}, hard={hard_ink}, crop={stepper_crop:?})"
    );
}

#[test]
fn number_input_value_text_visual_center_matches_control_center() {
    let output = render(NumberInput::new("Count").value(12.0));
    let text = text_run_for(&output, "12");
    let layout = text_run_layout(&text);
    let line = layout
        .lines()
        .first()
        .expect("number input text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn number_input_value_uses_tabular_figures_and_end_alignment() {
    let theme = DefaultTheme::default();
    let output = render(
        SizedBox::new()
            .width(180.0)
            .child(NumberInput::new("Count").precision(0).value(12.0)),
    );
    let text = text_run_for(&output, "12");
    let spinbox = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("number input semantics present");
    let content_right = spinbox.bounds.max_x()
        - theme.metrics.number_input_stepper_width
        - theme.metrics.text_input_padding.right;

    assert!(
        text.style
            .features
            .iter()
            .any(|feature| feature.tag == FontFeature::TABULAR_FIGURES && feature.value == 1)
    );
    assert!((text.rect.max_x() - content_right).abs() < 1.0);
}

#[test]
fn number_input_value_preserves_tall_measurement_and_end_alignment() {
    let mut theme = DefaultTheme::default();
    theme.typography.body_font_size = 28.0;
    theme.typography.body_line_height = 12.0;
    theme.metrics.min_height = 64.0;
    let metrics = theme.metrics;
    let output = render_isolated(
        SizedBox::new().width(220.0).height(64.0).child(
            NumberInput::new("Count")
                .theme(theme)
                .precision(0)
                .value(12.0),
        ),
    );
    let text = text_run_for(&output, "12");
    let layout = text_run_layout(&text);
    let line = layout
        .lines()
        .first()
        .expect("number input text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let spinbox = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("number input semantics present");
    let content_right = spinbox.bounds.max_x()
        - metrics.number_input_stepper_width
        - metrics.text_input_padding.right;

    assert_eq!(text.style.font_size, 28.0);
    assert_eq!(text.style.line_height, 12.0);
    assert!(text.rect.height() >= layout.measurement().height - 0.01);
    assert!(text.rect.height() > text.style.line_height);
    assert!((text.rect.max_x() - content_right).abs() < 1.0);
    let control_center = spinbox.bounds.y() + (spinbox.bounds.height() * 0.5);
    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn number_input_value_when_syncs_unfocused_external_value() {
    let value = Rc::new(RefCell::new(12.0));
    let value_reader = Rc::clone(&value);
    let (mut runtime, window_id) = build_runtime(
        NumberInput::new("Count")
            .range(0.0, 96.0)
            .precision(0)
            .value_when(move || *value_reader.borrow()),
    );

    let output = runtime.render(window_id).unwrap();
    let count = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox && node.name.as_deref() == Some("Count"))
        .expect("number input semantics should exist");
    assert_eq!(
        count.value,
        Some(SemanticsValue::Range {
            value: 12.0,
            min: 0.0,
            max: 96.0,
        })
    );
    assert_eq!(count.numeric_step, Some(1.0));

    *value.borrow_mut() = 36.0;
    let position = Point::new(
        count.bounds.x() + (count.bounds.width() * 0.5),
        count.bounds.y() + (count.bounds.height() * 0.5),
    );
    let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
    move_event.pointer_id = 1;
    runtime
        .handle_event(window_id, Event::Pointer(move_event))
        .unwrap();
    let output = runtime.render(window_id).unwrap();
    let count = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox && node.name.as_deref() == Some("Count"))
        .expect("number input semantics should still exist");
    assert_eq!(
        count.value,
        Some(SemanticsValue::Range {
            value: 36.0,
            min: 0.0,
            max: 96.0,
        })
    );
    assert_eq!(count.numeric_step, Some(1.0));
    text_run_for(&output, "36");
}

#[test]
fn text_area_supports_multiline_input() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes").on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "Line 1".to_string(),
        }),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "Line 2".to_string(),
        }),
    )?;

    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("Line 1\nLine 2")
    );

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("Line 1\nLine 2".to_string()))
    );
    Ok(())
}

#[test]
fn bound_text_input_updates_validation_and_resets_without_change_callbacks() -> Result<()> {
    let name = Signal::new(String::new());
    let valid = name.select(|name| !name.trim().is_empty());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let changes = Rc::clone(&seen);
    let model = name.clone();
    let (mut runtime, window) = build_runtime(
        crate::containers::Flex::vertical()
            .align_items(Alignment::Start)
            .with_child(
                TextInput::new("Name")
                    .on_change(move |text| {
                        assert_eq!(model.get(), text);
                        changes.borrow_mut().push(text);
                    })
                    .bind_value(name.clone()),
            )
            .with_child(Button::new("Save").enabled_from(valid)),
    );
    let output = runtime.render(window)?;
    let field = text_input_semantics(&output).id;
    let save_disabled = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Button)
            .unwrap()
            .state
            .disabled
    };
    assert!(save_disabled(&output));
    runtime.handle_semantics_action(
        window,
        field,
        SemanticsActionRequest::InsertText("Ada".into()),
    )?;
    assert!(!save_disabled(&runtime.render(window)?));

    name.set("New\r\nname".into());
    let reset = runtime.render(window)?;
    assert_eq!(
        text_input_semantics(&reset).value,
        Some(SemanticsValue::Text("Newname".into()))
    );
    name.set(String::new());
    let empty = runtime.render(window)?;
    assert!(save_disabled(&empty));
    assert_eq!(text_input_semantics(&empty).id, field);
    assert_eq!(&*seen.borrow(), &["Ada"]);
    Ok(())
}

#[test]
fn bound_text_input_keeps_selection_and_preedit_on_signal_echo() -> Result<()> {
    let value = Signal::new("abc".to_string());
    let (mut runtime, window) = narrow_text_input(TextInput::new("Name").bind_value(value.clone()));
    focus_text_input(&mut runtime, window)?;
    let field = text_input_semantics(&runtime.render(window)?).id;
    runtime.handle_semantics_action(
        window,
        field,
        SemanticsActionRequest::SetSelection(SemanticsTextRange::new(1, 2)),
    )?;
    runtime.handle_event(window, Event::Ime(ImeEvent::CompositionStart))?;
    runtime.handle_event(
        window,
        Event::Ime(ImeEvent::CompositionUpdate {
            text: "文".into(),
            cursor_range: None,
        }),
    )?;
    value.mark_changed();
    let preedit = runtime.render(window)?;
    assert_eq!(value.get(), "abc");
    assert_eq!(
        text_input_semantics(&preedit).value,
        Some(SemanticsValue::Text("a文c".into()))
    );
    runtime.handle_event(
        window,
        Event::Ime(ImeEvent::CompositionCommit { text: "中".into() }),
    )?;
    assert_eq!(value.get(), "a中c");

    // An external write followed by input before a render edits the new buffer.
    value.set("new".into());
    runtime.handle_semantics_action(
        window,
        field,
        SemanticsActionRequest::InsertText("!".into()),
    )?;
    assert_eq!(value.get(), "new!");
    Ok(())
}

#[test]
fn text_area_binding_keeps_line_breaks_and_set_value_writes_back() {
    let value = Signal::new("first\nsecond".to_string());
    let mut area = TextArea::new("Notes").bind_value(value.clone());
    assert_eq!(area.current_value(), "first\nsecond");
    area.set_value("two\nlines");
    assert_eq!(value.get(), "two\nlines");
    let mut detached = area.value("local");
    detached.set_value("fixed");
    assert_eq!(value.get(), "two\nlines");
}

#[test]
fn text_inputs_apply_typed_semantic_value_selection_and_edit_actions() -> Result<()> {
    let input_changes = Rc::new(RefCell::new(Vec::new()));
    let on_input_change = Rc::clone(&input_changes);
    let (mut input_runtime, input_window_id) = build_runtime(
        TextInput::new("Name")
            .value("alpha")
            .on_change(move |value| on_input_change.borrow_mut().push(value)),
    );
    let input_id = input_runtime
        .render(input_window_id)?
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text input semantics present")
        .id;

    assert!(input_runtime.handle_semantics_action(
        input_window_id,
        input_id,
        SemanticsActionRequest::SetSelection(SemanticsTextRange::new(0, 5)),
    )?);
    assert!(input_runtime.handle_semantics_action(
        input_window_id,
        input_id,
        SemanticsActionRequest::InsertText("Ada\nLovelace".to_string()),
    )?);
    let input = input_runtime
        .render(input_window_id)?
        .semantics
        .into_iter()
        .find(|node| node.id == input_id)
        .expect("text input semantics remain present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("AdaLovelace".to_string()))
    );
    assert_eq!(
        input_changes.borrow().as_slice(),
        &["AdaLovelace".to_string()]
    );

    let area_changes = Rc::new(RefCell::new(Vec::new()));
    let on_area_change = Rc::clone(&area_changes);
    let (mut area_runtime, area_window_id) = build_runtime(
        TextArea::new("Notes")
            .value("old")
            .on_change(move |value| on_area_change.borrow_mut().push(value)),
    );
    let area_id = area_runtime
        .render(area_window_id)?
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present")
        .id;
    assert!(area_runtime.handle_semantics_action(
        area_window_id,
        area_id,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("Line 1\nLine 2".to_string())),
    )?);
    let area = area_runtime
        .render(area_window_id)?
        .semantics
        .into_iter()
        .find(|node| node.id == area_id)
        .expect("text area semantics remain present");
    assert_eq!(
        area.value,
        Some(SemanticsValue::Text("Line 1\nLine 2".to_string()))
    );
    assert_eq!(
        area_changes.borrow().as_slice(),
        &["Line 1\nLine 2".to_string()]
    );
    Ok(())
}

#[test]
fn text_area_accepts_printable_key_without_text_payload() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes").on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(window_id, key_without_text("h"))?;

    assert_eq!(changes.borrow().last().map(String::as_str), Some("h"));
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    assert_eq!(input.value, Some(SemanticsValue::Text("h".to_string())));
    Ok(())
}

#[test]
fn text_area_on_change_with_ctx_receives_text() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes")
            .on_change_with_ctx(move |_, value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "Line 1".to_string(),
        }),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;

    assert_eq!(
        changes.borrow().as_slice(),
        &["Line 1".to_string(), "Line 1\n".to_string()]
    );
    Ok(())
}

#[test]
fn text_area_on_submit_fires_on_plain_enter_and_shift_enter_inserts_newline() -> Result<()> {
    let submits = Rc::new(RefCell::new(Vec::new()));
    let on_submit = Rc::clone(&submits);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Composer")
            .value("hello")
            .on_submit(move |text| on_submit.borrow_mut().push(text.to_string())),
    );

    let _ = runtime.render(window_id)?;
    // Focus the composer.
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;

    // Shift+Enter inserts a newline rather than submitting.
    let mut shift_enter = KeyboardEvent::new("Enter", KeyState::Pressed);
    shift_enter.modifiers.shift = true;
    runtime.handle_event(window_id, Event::Keyboard(shift_enter))?;
    assert!(
        submits.borrow().is_empty(),
        "Shift+Enter must not submit; it inserts a newline"
    );

    // The Shift+Enter inserted exactly one newline into "hello" (the caret position depends on
    // the click hit-test, so assert on the newline count, not its placement).
    let after_shift = {
        let output = runtime.render(window_id)?;
        let input = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::TextInput)
            .expect("text area semantics present");
        match input.value.clone() {
            Some(SemanticsValue::Text(text)) => text,
            other => panic!("unexpected semantics value: {other:?}"),
        }
    };
    assert_eq!(
        after_shift.matches('\n').count(),
        1,
        "Shift+Enter inserts exactly one newline"
    );

    // A plain Enter fires on_submit once with the current text (and does NOT insert another
    // newline — it is consumed).
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    assert_eq!(
        submits.borrow().as_slice(),
        std::slice::from_ref(&after_shift),
        "plain Enter submits the current text exactly once"
    );

    // The submit consumed the Enter, so the value is unchanged (no extra newline).
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Text(after_shift)),
        "plain Enter does not append a second newline"
    );
    Ok(())
}

#[test]
fn text_area_without_on_submit_inserts_newline_on_enter() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(TextArea::new("Notes").value("a"));
    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    assert_eq!(
        input.value,
        Some(SemanticsValue::Text("a\n".to_string())),
        "with no on_submit, Enter inserts a newline (backward-compatible)"
    );
    Ok(())
}

#[test]
fn text_area_submits_with_only_the_ctx_callback() -> Result<()> {
    let submits = Rc::new(RefCell::new(Vec::new()));
    let on_submit = Rc::clone(&submits);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Composer")
            .value("hi")
            .on_submit_with_ctx(move |_ctx, text| on_submit.borrow_mut().push(text.to_string())),
    );
    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    assert_eq!(submits.borrow().as_slice(), &["hi".to_string()]);
    Ok(())
}

#[test]
fn text_inputs_submit_on_enter_and_report_focus() -> Result<()> {
    let submits = Rc::new(RefCell::new(Vec::new()));
    let focus = Rc::new(RefCell::new(Vec::new()));
    let (on_submit, on_submit_with_ctx) = (Rc::clone(&submits), Rc::clone(&submits));
    let (on_focus, on_focus_with_ctx) = (Rc::clone(&focus), Rc::clone(&focus));
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .with_child(
                TextInput::new("Search")
                    .value("query")
                    .on_submit(move |text| on_submit.borrow_mut().push(format!("plain {text}"))),
            )
            .with_child(
                PasswordInput::new("Password")
                    .value("secret")
                    .on_submit_with_ctx(move |_ctx, text| {
                        on_submit_with_ctx.borrow_mut().push(format!("ctx {text}"))
                    })
                    .on_focus_change(move |focused| on_focus.borrow_mut().push(focused))
                    .on_focus_change_with_ctx(move |_ctx, focused| {
                        on_focus_with_ctx.borrow_mut().push(focused)
                    }),
            ),
    );
    let output = runtime.render(window_id)?;
    let center = |name: &str| {
        let node = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name} has semantics"));
        super::rect_center(node.bounds)
    };
    let (search, password) = (center("Search"), center("Password"));
    let enter = || Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed));

    click(&mut runtime, window_id, search)?;
    runtime.handle_event(window_id, enter())?;
    click(&mut runtime, window_id, password)?;
    runtime.handle_event(window_id, enter())?;
    click(&mut runtime, window_id, search)?;

    assert_eq!(
        submits.borrow().as_slice(),
        &["plain query".to_string(), "ctx secret".to_string()]
    );
    assert_eq!(focus.borrow().as_slice(), &[true, true, false, false]);
    Ok(())
}

#[test]
fn text_area_uses_shared_editor_commands_and_semantics() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        TextArea::new("Notes")
            .value("alpha\nbeta")
            .on_change(move |value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(18.0, 18.0), true),
    )?;
    runtime.handle_event(window_id, command_key("a"))?;
    runtime.handle_event(
        window_id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "gamma".to_string(),
        }),
    )?;
    runtime.handle_event(window_id, command_key("z"))?;
    runtime.handle_event(window_id, command_key("y"))?;

    let output = runtime.render(window_id)?;
    let input = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::TextInput)
        .expect("text area semantics present");
    assert_eq!(input.value, Some(SemanticsValue::Text("gamma".to_string())));
    let editable = input
        .editable_text
        .as_ref()
        .expect("text area should expose editable semantics");
    assert!(editable.multiline);
    assert_eq!(editable.caret_offset, "gamma".len());
    assert_eq!(
        editable.selection,
        SemanticsTextRange::new("gamma".len(), "gamma".len())
    );
    assert_eq!(changes.borrow().last().map(String::as_str), Some("gamma"));
    Ok(())
}

#[test]
fn select_can_choose_option_from_keyboard() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"])
            .on_change(move |_, value| on_change.borrow_mut().push(value)),
    );

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("ArrowDown", KeyState::Pressed)),
    )?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["Final".to_string()]);

    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    assert_eq!(
        select.value,
        Some(SemanticsValue::Text("Final".to_string()))
    );
    Ok(())
}

#[test]
fn select_reports_open_changes_and_follows_an_observed_open_state() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (on_open_change, on_open_change_with_ctx) = (Rc::clone(&changes), Rc::clone(&changes));
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .options(["Draft", "Final"])
            .on_open_change(move |open| on_open_change.borrow_mut().push(("plain", open)))
            .on_open_change_with_ctx(move |_ctx, open| {
                on_open_change_with_ctx.borrow_mut().push(("ctx", open))
            }),
    );
    let _ = runtime.render(window_id)?;
    click(&mut runtime, window_id, Point::new(20.0, 20.0))?;
    runtime.handle_event(
        window_id,
        Event::Keyboard(KeyboardEvent::new("Enter", KeyState::Pressed)),
    )?;
    assert_eq!(
        changes.borrow().as_slice(),
        &[
            ("plain", true),
            ("ctx", true),
            ("plain", false),
            ("ctx", false)
        ]
    );

    let open = Signal::named("select_open", false);
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .options(["Draft", "Final"])
            .open_from(open.clone()),
    );
    let expanded = |runtime: &mut Runtime| -> Result<Option<bool>> {
        Ok(runtime
            .render(window_id)?
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ComboBox)
            .and_then(|node| node.state.expanded))
    };
    assert_eq!(expanded(&mut runtime)?, Some(false));
    assert!(open.set(true));
    assert_eq!(expanded(&mut runtime)?, Some(true));
    assert!(Select::new("Mode").open(true).is_open());
    Ok(())
}

#[test]
fn icon_resolves_a_live_theme_when_it_lays_out() -> Result<()> {
    let large = Rc::new(Cell::new(false));
    let reader = Rc::clone(&large);
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical().with_child(
            Icon::new(IconGlyph::Storage)
                .semantic_name("Storage")
                .theme_when(move || {
                    let mut theme = DefaultTheme::default();
                    theme.metrics.icon_size = if reader.get() { 40.0 } else { 16.0 };
                    theme
                }),
        ),
    );
    let width = |runtime: &mut Runtime| -> Result<f32> {
        Ok(runtime
            .render(window_id)?
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Storage"))
            .expect("icon semantics present")
            .bounds
            .width())
    };
    assert_eq!(width(&mut runtime)?, 16.0);
    large.set(true);
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(640.0, 420.0))),
    )?;
    assert_eq!(width(&mut runtime)?, 40.0);
    Ok(())
}

#[test]
fn select_handles_the_accessibility_actions_it_advertises() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"])
            .on_change(move |_, value| on_change.borrow_mut().push(value)),
    );
    let combo_box = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ComboBox)
            .cloned()
            .expect("select semantics present")
    };
    let output = runtime.render(window_id)?;
    let select = combo_box(&output);
    let act = |runtime: &mut Runtime, action: SemanticsActionRequest| {
        runtime.handle_event(
            window_id,
            Event::Semantics(sui_core::SemanticsEvent::new(select.id, action)),
        )
    };

    act(&mut runtime, SemanticsActionRequest::Expand)?;
    assert_eq!(
        combo_box(&runtime.render(window_id)?).state.expanded,
        Some(true)
    );
    act(&mut runtime, SemanticsActionRequest::Collapse)?;
    assert_eq!(
        combo_box(&runtime.render(window_id)?).state.expanded,
        Some(false)
    );

    act(
        &mut runtime,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("Review".into())),
    )?;
    act(
        &mut runtime,
        SemanticsActionRequest::SetValue(SemanticsValue::Text("Missing".into())),
    )?;
    assert_eq!(changes.borrow().as_slice(), &["Review".to_string()]);
    assert_eq!(
        combo_box(&runtime.render(window_id)?).value,
        Some(SemanticsValue::Text("Review".to_string()))
    );
    Ok(())
}

#[test]
fn select_selected_when_reads_external_selection() -> Result<()> {
    let selected = Rc::new(RefCell::new(Some(1usize)));
    let selected_reader = Rc::clone(&selected);
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"])
            .selected_when(move || *selected_reader.borrow()),
    );

    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    assert_eq!(
        select.value,
        Some(SemanticsValue::Text("Final".to_string()))
    );

    *selected.borrow_mut() = Some(2);
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 80.0))),
    )?;
    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after external selection changes");
    assert_eq!(
        select.value,
        Some(SemanticsValue::Text("Review".to_string()))
    );

    *selected.borrow_mut() = None;
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 80.0))),
    )?;
    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after external selection clears");
    assert_eq!(
        select.value,
        Some(SemanticsValue::Text("Choose mode".to_string()))
    );
    Ok(())
}

#[test]
fn switches_and_checkboxes_can_be_named_apart_from_their_labels() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(
        Stack::vertical()
            .with_child(Switch::new("Hinting").semantic_name("Hinting in Settings"))
            .with_child(Checkbox::new("Overlay").semantic_name("Overlay in Settings")),
    );
    let output = runtime.render(window_id)?;
    let named = |role, name: &str| {
        output
            .semantics
            .iter()
            .any(|node| node.role == role && node.name.as_deref() == Some(name))
    };
    assert!(named(SemanticsRole::Switch, "Hinting in Settings"));
    assert!(named(SemanticsRole::CheckBox, "Overlay in Settings"));
    Ok(())
}

#[test]
fn switch_on_when_follows_external_state_and_toggles_it() -> Result<()> {
    let on = Rc::new(Cell::new(true));
    let reader = Rc::clone(&on);
    let writer = Rc::clone(&on);
    let (mut runtime, window_id) = build_runtime(
        Switch::new("Hinting")
            .checked_when(move || reader.get())
            .on_change(move |value| writer.set(value)),
    );
    let checked = |runtime: &mut Runtime| -> Result<Option<ToggleState>> {
        let output = runtime.render(window_id)?;
        Ok(output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Switch)
            .and_then(|node| node.state.checked))
    };
    assert_eq!(checked(&mut runtime)?, Some(ToggleState::Checked));

    // Changed elsewhere.
    on.set(false);
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 80.0))),
    )?;
    assert_eq!(checked(&mut runtime)?, Some(ToggleState::Unchecked));

    // Toggled from the state it shows.
    let switch = runtime
        .semantics(window_id)?
        .iter()
        .find(|node| node.role == SemanticsRole::Switch)
        .map(|node| node.bounds)
        .expect("switch semantics present");
    let center = Point::new(
        switch.x() + switch.width() * 0.5,
        switch.y() + switch.height() * 0.5,
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, center, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, center, false),
    )?;
    assert!(on.get(), "toggling an off switch turns the state on");
    assert_eq!(checked(&mut runtime)?, Some(ToggleState::Checked));
    Ok(())
}

#[test]
fn radio_group_selected_when_reads_external_selection() -> Result<()> {
    let selected = Rc::new(RefCell::new(Some(1usize)));
    let selected_reader = Rc::clone(&selected);
    let (mut runtime, window_id) = build_runtime(
        RadioGroup::new("Mode")
            .options(["Manual", "Automatic", "Scheduled"])
            .selected_when(move || *selected_reader.borrow()),
    );

    let output = runtime.render(window_id)?;
    let group = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioGroup)
        .expect("radio group semantics present");
    assert_eq!(
        group.value,
        Some(SemanticsValue::Text("Automatic".to_string()))
    );

    *selected.borrow_mut() = Some(2);
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 120.0))),
    )?;
    let output = runtime.render(window_id)?;
    let group = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioGroup)
        .expect("radio group semantics present after external selection changes");
    assert_eq!(
        group.value,
        Some(SemanticsValue::Text("Scheduled".to_string()))
    );

    *selected.borrow_mut() = None;
    runtime.handle_event(
        window_id,
        Event::Window(WindowEvent::Resized(Size::new(320.0, 120.0))),
    )?;
    let output = runtime.render(window_id)?;
    let group = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::RadioGroup)
        .expect("radio group semantics present after external selection clears");
    assert_eq!(group.value, None);
    Ok(())
}

#[test]
fn select_clears_hover_state_after_pointer_moves_off_control() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"]),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(20.0, 20.0), false),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Move, Point::new(4.0, 4.0), false),
    )?;

    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    assert!(!select.state.hovered);
    Ok(())
}

#[test]
fn expanded_select_menu_uses_overlay_surface_layer_metadata() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"]),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    let descriptor = overlay_layer_descriptor(&output).expect("select menu overlay layer present");

    assert_eq!(select.state.expanded, Some(true));
    assert_eq!(descriptor.composition_mode, LayerCompositionMode::Overlay);
    assert!(
        layer_descriptor_for(&output, select.id).is_none(),
        "the combobox trigger should not own the floating menu layer"
    );
    Ok(())
}

#[test]
fn expanded_select_menu_entrance_uses_theme_motion_layer_properties() -> Result<()> {
    let theme = slow_normal_motion_theme();
    let duration = theme.motion.entrance_duration();
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        Select::new("Mode")
            .theme(theme)
            .placeholder("Choose mode")
            .options(["Draft", "Final", "Review"]),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let start = runtime.render(window_id)?;
    let start_descriptor =
        overlay_layer_descriptor(&start).expect("select menu overlay layer present");
    let menu_owner = overlay_layer_owner(&start).expect("select menu overlay owner present");
    assert_eq!(start_descriptor.properties.opacity, 0.0);
    assert!(start_descriptor.properties.translation.y < 0.0);

    runtime.tick(duration * 0.5);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let mid = runtime.render(window_id)?;
    let mid_descriptor =
        overlay_layer_descriptor(&mid).expect("select menu overlay layer still present");
    assert!(mid_descriptor.properties.opacity > 0.0);
    assert!(mid_descriptor.properties.opacity < 1.0);
    assert!(mid_descriptor.properties.translation.y < 0.0);
    assert!(
        mid_descriptor.properties.translation.y.abs()
            < start_descriptor.properties.translation.y.abs()
    );
    assert!(
        mid.frame.layer_updates.iter().any(|update| {
            update.owner == menu_owner
                && matches!(
                    update.kind,
                    SceneLayerUpdateKind::Transform | SceneLayerUpdateKind::Effect
                )
        }),
        "select menu entrance should update retained layer properties"
    );
    assert!(
        !mid.frame.layer_updates.iter().any(|update| {
            update.owner == menu_owner && update.kind == SceneLayerUpdateKind::Content
        }),
        "select menu entrance should not repaint option content"
    );
    assert!(runtime.next_wakeup_time(window_id)?.is_some());

    runtime.tick(duration);
    assert_eq!(handle_ready_events(&mut runtime)?, 0);
    let settled = runtime.render(window_id)?;
    let settled_descriptor =
        overlay_layer_descriptor(&settled).expect("select menu overlay layer still present");
    assert_eq!(settled_descriptor.properties.opacity, 1.0);
    assert_eq!(settled_descriptor.properties.translation.y, 0.0);
    assert_eq!(runtime.next_wakeup_time(window_id)?, None);
    Ok(())
}

#[test]
fn expanded_select_does_not_reflow_following_widgets() -> Result<()> {
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        crate::Stack::vertical()
            .gap(10.0)
            .with_child(Select::new("Mode").placeholder("Choose mode").options([
                "Automatic",
                "Linear",
                "Gamma",
            ]))
            .with_child(NumberInput::new("Gamma").value(1.4)),
    ));

    let before = runtime.render(window_id)?;
    let spin_before = before
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("spin box semantics present before expand")
        .bounds;

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let after = runtime.render(window_id)?;
    let spin_after = after
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::SpinBox)
        .expect("spin box semantics present after expand")
        .bounds;
    let select = after
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after expand");
    let descriptor = overlay_layer_descriptor(&after).expect("select menu overlay layer present");

    assert_eq!(spin_before.y(), spin_after.y());
    assert!(descriptor.paint_bounds.max_y() > select.bounds.max_y());
    Ok(())
}

#[test]
fn expanded_select_accepts_pointer_selection_in_floating_menu() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        crate::Stack::vertical()
            .gap(10.0)
            .with_child(
                Select::new("Mode")
                    .placeholder("Choose mode")
                    .options(["Automatic", "Linear", "Gamma"])
                    .on_change(move |_, value| on_change.borrow_mut().push(value)),
            )
            .with_child(NumberInput::new("Gamma").value(1.4)),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let expanded = runtime.render(window_id)?;
    let select = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after expand");
    let menu = overlay_layer_descriptor(&expanded).expect("select menu overlay present");
    let option_point = Point::new(
        menu.bounds.x() + 20.0,
        menu.bounds.y() + (select.bounds.height() * 1.5),
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, option_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, option_point, false),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["Linear".to_string()]);

    let output = runtime.render(window_id)?;
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after pointer selection");
    assert_eq!(
        select.value,
        Some(SemanticsValue::Text("Linear".to_string()))
    );
    Ok(())
}

#[test]
fn expanded_select_flips_above_when_below_space_is_constrained() -> Result<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new().size(Size::new(220.0, 180.0)).child(
            crate::Stack::vertical()
                .with_child(SizedBox::new().height(128.0))
                .with_child(
                    Select::new("Mode")
                        .placeholder("Choose mode")
                        .options(["Automatic", "Linear", "Gamma"])
                        .on_change(move |_, value| on_change.borrow_mut().push(value)),
                ),
        ),
    );

    let initial = runtime.render(window_id)?;
    let select_bounds = initial
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present before expand")
        .bounds;
    let header_point = Point::new(
        select_bounds.x() + 20.0,
        select_bounds.y() + (select_bounds.height() * 0.5),
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, header_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, header_point, false),
    )?;
    runtime.tick(entrance_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);

    let expanded = runtime.render(window_id)?;
    let select = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after expand");
    let descriptor =
        overlay_layer_descriptor(&expanded).expect("select menu overlay layer present");

    assert!(descriptor.paint_bounds.y() < select.bounds.y());

    let option_point = Point::new(
        select.bounds.x() + 20.0,
        select.bounds.y() - super::SELECT_MENU_GAP - (select.bounds.height() * 1.5),
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, option_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, option_point, false),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["Linear".to_string()]);
    Ok(())
}

#[test]
fn expanded_select_popover_paints_outside_layout_bounds() -> Result<()> {
    let root = crate::Background::new(
        Brush::Solid(Color::srgba(0.04, 0.045, 0.055, 1.0)),
        SizedBox::new().size(Size::new(220.0, 180.0)).child(
            crate::Stack::vertical()
                .with_child(SizedBox::new().height(128.0))
                .with_child(Select::new("Mode").placeholder("Choose mode").options([
                    "Automatic",
                    "Linear",
                    "Gamma",
                ])),
        ),
    );
    let (mut runtime, window_id) = build_runtime(root);
    let mut renderer = WgpuRenderer::default().with_feathering_enabled(false);

    let initial = runtime.render(window_id)?;
    renderer.render(&initial.frame)?;
    let select_bounds = initial
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present before expand")
        .bounds;
    let header_point = Point::new(
        select_bounds.x() + 20.0,
        select_bounds.y() + (select_bounds.height() * 0.5),
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, header_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, header_point, false),
    )?;
    runtime.tick(entrance_duration());
    assert_eq!(handle_ready_events(&mut runtime)?, 0);

    let expanded = runtime.render(window_id)?;
    let select = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present after expand");
    let descriptor =
        overlay_layer_descriptor(&expanded).expect("select menu overlay layer present");
    assert!(descriptor.paint_bounds.y() < select.bounds.y());

    renderer.render(&expanded.frame)?;
    let image = renderer.capture_last_frame_rgba(window_id)?;
    let menu_probe = Rect::new(
        select.bounds.x() + 4.0,
        select.bounds.y() - super::SELECT_MENU_GAP - (select.bounds.height() * 3.0) + 4.0,
        select.bounds.width() - 8.0,
        (select.bounds.height() * 3.0) - 8.0,
    );
    let bright_pixels = bright_pixel_count(&image, menu_probe, 160);

    assert!(
        bright_pixels > 200,
        "expanded select menu should paint outside layout bounds; bright_pixels={bright_pixels}, menu_probe={menu_probe:?}, select_bounds={:?}, paint_bounds={:?}",
        select.bounds,
        descriptor.paint_bounds
    );
    Ok(())
}

#[test]
fn expanded_select_in_modal_dialog_paints_and_hits_above_later_body_content() -> Result<()> {
    let mut menu_theme = DefaultTheme::default();
    let menu_red = Color::srgba(0.92, 0.04, 0.04, 1.0);
    menu_theme.palette.surface_raised = menu_red;
    menu_theme.palette.control_hover = menu_red;
    menu_theme.palette.selection = menu_red;

    let mut button_theme = DefaultTheme::default();
    let button_green = Color::srgba(0.04, 0.92, 0.04, 1.0);
    button_theme.palette.control = button_green;
    button_theme.palette.border = button_green;

    let changes = Rc::new(RefCell::new(Vec::new()));
    let on_change = Rc::clone(&changes);
    let presses = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&presses);
    let body = Stack::vertical()
        .alignment(Alignment::Stretch)
        .with_child(
            Select::new("Mode")
                .theme(menu_theme)
                .options(["Automatic", "Linear", "Gamma"])
                .open(true)
                .on_change(move |_, value| on_change.borrow_mut().push(value)),
        )
        .with_child(
            Button::new("Later dialog action")
                .theme(button_theme)
                .appearance(ButtonAppearance::Filled)
                .min_width(320.0)
                .on_press(move || *on_press.borrow_mut() += 1),
        );
    let (mut runtime, window_id) = build_runtime(
        SizedBox::new()
            .size(Size::new(640.0, 420.0))
            .child(crate::Dialog::new("Choose mode", body).max_width(420.0)),
    );

    let _ = runtime.render(window_id)?;
    runtime.tick(entrance_duration());
    let _ = handle_ready_events(&mut runtime)?;
    let expanded = runtime.render(window_id)?;
    let select = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present in modal dialog");
    let button = expanded
        .semantics
        .iter()
        .find(|node| {
            node.role == SemanticsRole::Button
                && node.name.as_deref() == Some("Later dialog action")
        })
        .expect("later dialog button semantics present");
    let menu = overlay_layer_descriptor(&expanded).expect("select menu overlay layer present");
    let overlap = menu
        .bounds
        .intersection(button.bounds)
        .expect("expanded menu should overlap the later dialog button");
    let probe = Point::new(overlap.max_x() - 12.0, overlap.y() + overlap.height() * 0.5);
    assert!(menu.bounds.contains(probe));
    assert!(button.bounds.contains(probe));

    let mut renderer = WgpuRenderer::default().with_feathering_enabled(false);
    renderer.render(&expanded.frame)?;
    let image = renderer.capture_last_frame_rgba(window_id)?;
    let probe_x = probe.x.floor() as usize;
    let probe_y = probe.y.floor() as usize;
    let pixel_offset = ((probe_y * image.width() as usize) + probe_x) * 4;
    let pixel = &image.pixels()[pixel_offset..pixel_offset + 4];
    assert!(
        pixel[0] > pixel[1],
        "the red select menu must paint above the later green dialog button; probe={probe:?}, rgba={pixel:?}, menu={:?}, button={:?}",
        menu.bounds,
        button.bounds,
    );

    let option_point = Point::new(
        menu.bounds.x() + 20.0,
        menu.bounds.y() + select.bounds.height() * 0.5,
    );
    assert!(button.bounds.contains(option_point));
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, option_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, option_point, false),
    )?;

    assert_eq!(changes.borrow().as_slice(), &["Automatic".to_string()]);
    assert_eq!(*presses.borrow(), 0);
    Ok(())
}

#[test]
fn select_header_text_visual_center_matches_control_center() {
    let output = render(Select::new("Mode").placeholder("Choose mode").options([
        "Automatic",
        "Linear",
        "Gamma",
    ]));
    let text = text_run_for(&output, "Choose mode");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("select header text should shape");
    let line = layout
        .lines()
        .first()
        .expect("select header text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let control_center = output.frame.viewport.height * 0.5;

    assert!((actual_visual_center - control_center).abs() < 0.75);
}

#[test]
fn select_chevron_icon_centers_in_reserved_slot() {
    let output = render(
        SizedBox::new().width(220.0).child(
            Select::new("Mode")
                .options(["Automatic", "Linear"])
                .selected(0),
        ),
    );
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    let slot = Rect::new(
        select.bounds.max_x() - super::SELECT_CHEVRON_SLOT_WIDTH,
        select.bounds.y(),
        super::SELECT_CHEVRON_SLOT_WIDTH,
        select.bounds.height(),
    );
    let chevron = icon_strokes(&output)
        .into_iter()
        .map(|(bounds, _, stroke)| {
            let side = stroke.width * 12.0;
            Rect::new(
                bounds.x() + (bounds.width() - side) * 0.5,
                bounds.y() + (bounds.height() - side) * 0.5,
                side,
                side,
            )
        })
        .find(|rect| slot.contains(super::rect_center(*rect)))
        .expect("select chevron should paint as a native Tabler path");

    assert!((super::rect_center(chevron).x - super::rect_center(slot).x).abs() < 0.75);
    assert!((super::rect_center(chevron).y - super::rect_center(slot).y).abs() < 0.75);
    assert!((chevron.width() - super::SELECT_CHEVRON_ICON_SIZE).abs() < 0.75);
    assert!((chevron.height() - super::SELECT_CHEVRON_ICON_SIZE).abs() < 0.75);
}

#[test]
fn select_header_placeholder_clips_before_chevron_slot() {
    let theme = DefaultTheme::default();
    let placeholder = "Choose an extremely detailed rendering pipeline preset";
    let output = render(
        SizedBox::new()
            .width(180.0)
            .child(Select::new("Mode").placeholder(placeholder).options([
                "Automatic",
                "Linear",
                "Gamma",
            ])),
    );
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    let text = text_run_for(&output, placeholder);
    let clip = draw_clip_rect_for(&output, placeholder);
    let expected_clip_max_x = select.bounds.max_x()
        - theme.metrics.text_input_padding.right
        - super::SELECT_CHEVRON_SLOT_WIDTH;

    assert_eq!(text.style.color, theme.placeholder_text_style().color);
    assert!((clip.max_x() - expected_clip_max_x).abs() < 0.75);
    assert!(clip.max_x() <= select.bounds.max_x() - super::SELECT_CHEVRON_SLOT_WIDTH + 0.75);
    assert!(
        (text_run_visual_center(&text) - (select.bounds.y() + select.bounds.height() * 0.5)).abs()
            < 0.75
    );
}

#[test]
fn select_header_and_options_preserve_tall_measurement_centering() -> Result<()> {
    let mut theme = DefaultTheme::default();
    theme.text.sm.size = 28.0;
    theme.text.sm.line_height = 10.0;
    theme.sync_derived_fields();
    theme.metrics.min_height = 52.0;
    let placeholder = "Choose mode";
    let option = "Automatic";
    let (mut runtime, window_id) = build_runtime(
        Select::new("Mode")
            .theme(theme)
            .placeholder(placeholder)
            .options([option, "Linear", "Gamma"]),
    );

    let collapsed = runtime.render(window_id)?;
    let select = collapsed
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    let placeholder_text = text_run_for(&collapsed, placeholder);
    let placeholder_layout = shaped_text_layout_for(&collapsed, placeholder);
    let placeholder_clip = draw_clip_rect_for(&collapsed, placeholder);
    let expected_clip_max_x = select.bounds.max_x()
        - theme.metrics.text_input_padding.right
        - super::SELECT_CHEVRON_SLOT_WIDTH;

    assert_eq!(
        placeholder_text.style.font_size,
        theme.typography.body_font_size
    );
    assert_eq!(
        placeholder_text.style.line_height,
        theme.typography.body_line_height
    );
    assert_eq!(
        placeholder_text.style.color,
        theme.placeholder_text_style().color
    );
    assert!((placeholder_clip.max_x() - expected_clip_max_x).abs() < 0.75);
    assert!(
        (text_run_visual_center(&placeholder_text) - super::rect_center(select.bounds).y).abs()
            < 0.75,
        "select placeholder should visually center in the header; rect={:?}, bounds={:?}, measurement={:?}",
        placeholder_text.rect,
        select.bounds,
        placeholder_layout.measurement()
    );

    let header_point = super::rect_center(select.bounds);
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, header_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, header_point, false),
    )?;

    let expanded = runtime.render(window_id)?;
    let option_text = text_run_for(&expanded, option);
    let option_layout = shaped_text_layout_for(&expanded, option);
    let option_clip = draw_clip_rect_for(&expanded, option);
    let menu = overlay_layer_descriptor(&expanded).expect("select menu overlay present");
    let row = super::select_option_rect(&theme, menu.bounds, 0);
    let expected_option_clip =
        super::horizontal_text_inset_rect(row, theme.metrics.menu_item_padding);

    assert_eq!(option_text.style.font_size, theme.typography.body_font_size);
    assert_eq!(
        option_text.style.line_height,
        theme.typography.body_line_height
    );
    assert!((option_clip.x() - expected_option_clip.x()).abs() < 0.75);
    assert!((option_clip.max_x() - expected_option_clip.max_x()).abs() < 0.75);
    assert!(
        (text_run_visual_center(&option_text) - super::rect_center(row).y).abs() < 0.75,
        "select option should visually center in its row; rect={:?}, row={:?}, measurement={:?}",
        option_text.rect,
        row,
        option_layout.measurement()
    );
    Ok(())
}

#[test]
fn expanded_select_option_text_visual_center_matches_row_center() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Select::new("Mode").placeholder("Choose mode").options([
            "Automatic",
            "Linear",
            "Gamma",
        ]));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let output = runtime.render(window_id)?;
    let text = text_run_for(&output, "Automatic");
    let layout = TextSystem::new()
        .shape_text_run(&text, &FontRegistry::new())
        .expect("select menu option text should shape");
    let line = layout
        .lines()
        .first()
        .expect("select menu option text should contain one line");
    let actual_visual_center =
        text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
    let menu = overlay_layer_descriptor(&output).expect("select menu overlay present");
    let row = super::select_option_rect(&DefaultTheme::default(), menu.bounds, 0);
    let row_center = row.y() + row.height() * 0.5;

    assert!((actual_visual_center - row_center).abs() < 0.75);
    Ok(())
}

#[test]
fn closed_select_does_not_block_immediate_clicks_before_next_render() -> Result<()> {
    let presses = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        crate::Stack::vertical()
            .gap(4.0)
            .with_child(Select::new("Mode").placeholder("Choose mode").options([
                "Automatic",
                "Linear",
                "Gamma",
                "Display P3",
                "HDR",
            ]))
            .with_child(Button::new("Apply").on_press(move || {
                *on_press.borrow_mut() += 1;
            })),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let expanded = runtime.render(window_id)?;
    let button = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics present after expand")
        .bounds;
    let descriptor =
        overlay_layer_descriptor(&expanded).expect("select menu overlay layer present");

    assert!(descriptor.paint_bounds.intersection(button).is_some());

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let button_center = Point::new(
        button.x() + (button.width() * 0.5),
        button.y() + (button.height() * 0.5),
    );
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, button_center, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, button_center, false),
    )?;

    assert_eq!(*presses.borrow(), 1);
    Ok(())
}

#[test]
fn outside_click_closes_select_without_blocking_following_interactions() -> Result<()> {
    let presses = Rc::new(RefCell::new(0usize));
    let on_press = Rc::clone(&presses);
    let (mut runtime, window_id) = build_runtime(crate::Padding::all(
        12.0,
        crate::Stack::vertical()
            .gap(4.0)
            .with_child(Select::new("Mode").placeholder("Choose mode").options([
                "Automatic",
                "Linear",
                "Gamma",
                "Display P3",
                "HDR",
            ]))
            .with_child(Button::new("Apply").on_press(move || {
                *on_press.borrow_mut() += 1;
            })),
    ));

    let _ = runtime.render(window_id)?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, Point::new(20.0, 20.0), true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, Point::new(20.0, 20.0), false),
    )?;

    let expanded = runtime.render(window_id)?;
    let button = expanded
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics present after expand")
        .bounds;
    let outside_point = Point::new(
        button.x() + (button.width() * 0.5),
        button.y() + (button.height() * 0.5),
    );

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, outside_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, outside_point, false),
    )?;

    assert_eq!(*presses.borrow(), 0);

    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Down, outside_point, true),
    )?;
    runtime.handle_event(
        window_id,
        primary_pointer(PointerEventKind::Up, outside_point, false),
    )?;

    assert_eq!(*presses.borrow(), 1);
    Ok(())
}

#[test]
fn select_retains_chevron_ink_when_feathering_is_enabled() {
    let root = crate::Padding::all(
        12.0,
        Select::new("Mode")
            .placeholder("Choose mode")
            .options(["Normal", "Multiply", "Screen"])
            .selected(0),
    );

    let (feathered_output, feathered_image) = render_rgba(root, true);
    let select_bounds = feathered_output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .map(|node| node.bounds)
        .expect("select semantics present");

    let (_, hard_image) = render_rgba(
        crate::Padding::all(
            12.0,
            Select::new("Mode")
                .placeholder("Choose mode")
                .options(["Normal", "Multiply", "Screen"])
                .selected(0),
        ),
        false,
    );

    let chevron_crop = Rect::new(
        select_bounds.max_x() - 30.0,
        select_bounds.y(),
        30.0,
        select_bounds.height(),
    );
    let feathered_ink = dark_pixel_count(&feathered_image, chevron_crop, 224);
    let hard_ink = dark_pixel_count(&hard_image, chevron_crop, 224);

    assert!(
        feathered_ink * 3 >= hard_ink * 2,
        "feathered select chevron lost too much dark ink (feathered={feathered_ink}, hard={hard_ink}, crop={chevron_crop:?})"
    );
}

fn painted_colors(output: &RenderOutput) -> (Vec<Color>, Vec<Color>) {
    (solid_fill_colors(output), solid_stroke_colors(output))
}

macro_rules! assert_previews_change_paint {
    ($name:literal, $build:expr) => {{
        let build = $build;
        let rest = painted_colors(&render(build(InteractionPreview::None)));
        for preview in [
            InteractionPreview::Hovered,
            InteractionPreview::Pressed,
            InteractionPreview::Focused,
        ] {
            let pinned = painted_colors(&render(build(preview)));
            assert_ne!(
                pinned, rest,
                "{} should paint {preview:?} differently from rest",
                $name
            );
        }
    }};
}

#[test]
fn interaction_previews_pin_control_visuals_without_input() {
    assert_previews_change_paint!("Button", |preview| Button::new("Save")
        .interaction_preview(preview));
    assert_previews_change_paint!("Primary button", |preview| Button::primary("Save")
        .interaction_preview(preview));
    assert_previews_change_paint!("IconButton", |preview| IconButton::new(
        IconGlyph::Search,
        "Search"
    )
    .interaction_preview(preview));
    assert_previews_change_paint!("Checkbox", |preview| Checkbox::new("Snap")
        .interaction_preview(preview));
    assert_previews_change_paint!("Switch", |preview| Switch::new("Snap")
        .interaction_preview(preview));
    assert_previews_change_paint!("RadioButton", |preview| RadioButton::new("Fast")
        .interaction_preview(preview));
    assert_previews_change_paint!("Slider", |preview| SizedBox::new().width(160.0).child(
        Slider::new("Opacity")
            .value(40.0)
            .interaction_preview(preview)
    ));
    assert_previews_change_paint!("NumberInput", |preview| NumberInput::new("Size")
        .value(12.0)
        .interaction_preview(preview));
    assert_previews_change_paint!("Select", |preview| Select::new("Blend")
        .options(["Normal", "Screen"])
        .selected(0)
        .interaction_preview(preview));
    assert_previews_change_paint!("TextInput", |preview| TextInput::new("Name")
        .value("Ada")
        .interaction_preview(preview));
    assert_previews_change_paint!("TextArea", |preview| TextArea::new("Notes")
        .value("Draft")
        .interaction_preview(preview));
    assert_previews_change_paint!("PasswordInput", |preview| PasswordInput::new("Secret")
        .value("hunter2")
        .interaction_preview(preview));
}

#[test]
fn focused_interaction_preview_paints_the_focus_ring() {
    let theme = DefaultTheme::default();
    let output = render(Button::new("Save").interaction_preview(InteractionPreview::Focused));
    let (fills, strokes) = painted_colors(&output);
    assert!(
        fills
            .iter()
            .chain(&strokes)
            .any(|color| *color == theme.palette.focus_ring),
        "focused preview should paint the theme focus ring"
    );
}

#[test]
fn disabled_controls_ignore_interaction_previews() {
    let rest = painted_colors(&render(Button::new("Save").enabled(false)));
    for preview in [
        InteractionPreview::Hovered,
        InteractionPreview::Pressed,
        InteractionPreview::Focused,
    ] {
        let pinned = painted_colors(&render(
            Button::new("Save")
                .enabled(false)
                .interaction_preview(preview),
        ));
        assert_eq!(pinned, rest, "disabled button ignores {preview:?}");
    }
}

#[test]
fn interaction_preview_keeps_real_semantics_state() {
    let output = render(Button::new("Save").interaction_preview(InteractionPreview::Hovered));
    let node = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::Button)
        .expect("button semantics present");
    assert!(!node.state.hovered);
    assert!(!node.state.focused);
}

#[test]
fn inline_select_lays_out_its_option_list_in_flow() {
    let theme = DefaultTheme::default();
    let output = render(
        Stack::vertical()
            .gap(8.0)
            .alignment(Alignment::Start)
            .with_child(
                Select::new("Blend mode")
                    .options(["Normal", "Multiply", "Screen"])
                    .selected(1)
                    .show_inline(),
            )
            .with_child(Label::new("After select")),
    );
    let select = output
        .semantics
        .iter()
        .find(|node| node.role == SemanticsRole::ComboBox)
        .expect("select semantics present");
    assert_eq!(select.state.expanded, Some(true));
    let header_height = theme.metrics.min_height.max(28.0);
    assert!(
        select.bounds.height() > header_height * 3.0,
        "inline select reserves room for its options: {:?}",
        select.bounds
    );
    let after = output
        .semantics
        .iter()
        .find(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("After select")
        })
        .expect("follower semantics present");
    assert!(after.bounds.y() >= select.bounds.max_y());
    let mut overlay_layers = 0;
    output.frame.scene.visit_layers(&mut |layer| {
        if layer.descriptor.composition_mode == LayerCompositionMode::Overlay {
            overlay_layers += 1;
        }
    });
    assert_eq!(overlay_layers, 0);
    assert!(text_run_for(&output, "Screen").rect.y() > select.bounds.y() + header_height);
}

#[test]
fn disabled_ghost_button_keeps_a_transparent_border() {
    let output = render(
        Button::new("Export")
            .appearance(ButtonAppearance::Ghost)
            .enabled(false),
    );
    let strokes = solid_stroke_colors(&output);
    assert!(
        strokes.iter().all(|color| color.alpha <= f32::EPSILON),
        "a disabled ghost button must not reveal its transparent border: {strokes:?}"
    );
}

#[test]
fn selected_filled_icon_button_keeps_its_icon_readable() {
    let theme = DefaultTheme::default();
    let output = render(
        IconButton::new(IconGlyph::Search, "Search")
            .appearance(ButtonAppearance::Filled)
            .tone(crate::SemanticTone::Accent)
            .selected(true)
            .theme(theme),
    );
    let mut icon_colors = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::StrokePath {
            brush: Brush::Solid(color),
            stroke,
            ..
        } = command
            && stroke.cap == sui_scene::StrokeCap::Round
        {
            icon_colors.push(*color);
        }
    });
    let fills = solid_fill_colors(&output);
    assert!(!icon_colors.is_empty(), "icon strokes present");
    assert!(
        icon_colors.iter().all(|icon| !fills.contains(icon)),
        "icon strokes {icon_colors:?} must differ from the fill {fills:?}"
    );
}

#[test]
fn focus_scope_request_focus_takes_focus_from_outside_the_scope() -> Result<()> {
    use sui_runtime::{FocusScope, FocusScopeState};

    let scope = FocusScopeState::new();
    let (mut runtime, window_id) = build_runtime(
        crate::Flex::new(sui_layout::Axis::Vertical)
            .align_items(Alignment::Start)
            .with_child(Button::new("Outside"))
            .with_child(FocusScope::new(Button::new("Inside")).state(scope.clone())),
    );
    let output = runtime.render(window_id)?;
    let id_of = |name: &str| {
        output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(name))
            .map(|node| node.id)
            .unwrap()
    };
    let (outside, inside) = (id_of("Outside"), id_of("Inside"));
    assert!(runtime.handle_semantics_action(window_id, outside, SemanticsActionRequest::Focus)?);

    // Each settle is a later frame, as on a platform host whose clock moves.
    let mut frame_time = 0.0;
    let mut settle = |runtime: &mut sui_runtime::Runtime| -> Result<()> {
        frame_time += 16.0;
        runtime.tick(frame_time);
        runtime.process_reactive_updates();
        let _ = runtime.render(window_id)?;
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event)?;
        }
        Ok(())
    };

    // A restore leaves focus the person put elsewhere alone.
    scope.request_restore();
    settle(&mut runtime)?;
    assert_eq!(runtime.focused_widget(window_id)?, Some(outside));

    scope.request_focus();
    settle(&mut runtime)?;
    assert_eq!(runtime.focused_widget(window_id)?, Some(inside));
    Ok(())
}

#[test]
fn icon_button_changes_its_icon_in_place() {
    use super::ButtonIcon;

    let mut button = IconButton::new(IconGlyph::Restore, "Copy");
    assert!(matches!(
        button.resolved_icon(),
        ButtonIcon::Glyph(IconGlyph::Restore)
    ));
    button.set_icon(IconGlyph::Check);
    assert!(matches!(
        button.resolved_icon(),
        ButtonIcon::Glyph(IconGlyph::Check)
    ));
    assert!(sui_runtime::Widget::supports_output_reuse(&button));

    let done = Rc::new(Cell::new(false));
    let button = IconButton::new(IconGlyph::Restore, "Copy").icon_when({
        let done = Rc::clone(&done);
        move || {
            if done.get() {
                IconGlyph::Check
            } else {
                IconGlyph::Restore
            }
        }
    });
    assert!(matches!(
        button.resolved_icon(),
        ButtonIcon::Glyph(IconGlyph::Restore)
    ));
    done.set(true);
    assert!(matches!(
        button.resolved_icon(),
        ButtonIcon::Glyph(IconGlyph::Check)
    ));
    assert!(
        !sui_runtime::Widget::supports_output_reuse(&button),
        "an icon that is read is drawn afresh each time"
    );
}
