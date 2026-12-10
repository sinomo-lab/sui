//! What `SectionLabel`, `ColorSwatch`, `BrushPreview` and `RichText` take from
//! the theme they resolve: the values a `_with_theme` setter makes, and the
//! ones they fall back on.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use sui_core::{
    Color, Event, Modifiers, Point, PointerButton, PointerButtons, PointerEvent, PointerEventKind,
    PointerKind, SemanticsRole, SemanticsValue, Size, Vector, WindowEvent, WindowId,
};
use sui_reactive::Signal;
use sui_runtime::{Application, RenderOutput, Runtime, Widget, WindowBuilder};
use sui_scene::{Brush, SceneCommand};
use sui_text::{TextDocument, TextStyle};

use crate::{
    BrushPreview, BrushPreviewShape, BrushPreviewSpec, ColorSwatch, DefaultTheme, RichText,
    SectionLabel, SelectionScope, SizedBox, Stack, ThemeScope,
    theme_scope_testing::{assert_follows_theme_scope, other_theme},
};

const RED: Color = Color::rgba(1.0, 0.0, 0.0, 1.0);

fn open_in(window: WindowBuilder) -> (Runtime, WindowId) {
    let mut runtime = Application::new().window(window).build().unwrap();
    let window_id = runtime.window_ids()[0];
    runtime
        .handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(480.0, 320.0))),
        )
        .unwrap();
    (runtime, window_id)
}

fn open(root: impl Widget + 'static) -> (Runtime, WindowId) {
    open_in(WindowBuilder::new().root(root))
}

fn render(root: impl Widget + 'static) -> RenderOutput {
    let (mut runtime, window_id) = open(root);
    runtime.render(window_id).unwrap()
}

/// The style of the first run of the first text `output` paints, in the
/// color it is painted in.
fn text_style(output: &RenderOutput) -> TextStyle {
    let registry = output.frame.text_layout_registry.as_ref();
    let mut style = None;
    output.frame.scene.visit_commands(&mut |command| {
        if style.is_none()
            && let SceneCommand::DrawShapedText(text) = command
            && let Some(layout) = text.resolve(registry)
        {
            let mut painted = if layout.runs().is_empty() {
                layout.style().clone()
            } else {
                layout.run_style(0).clone()
            };
            if let Some(color) = text.color_override {
                painted.color = color;
            }
            style = Some(painted);
        }
    });
    style.expect("the widget paints text")
}

/// The solid colors `output` fills with, in the order it paints them.
fn fills(output: &RenderOutput) -> Vec<Color> {
    let mut fills = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::FillRect {
            brush: Brush::Solid(color),
            ..
        }
        | SceneCommand::FillPath {
            brush: Brush::Solid(color),
            ..
        } = command
        {
            fills.push(*color);
        }
    });
    fills
}

/// The value the first widget of `role` reports to assistive technology.
fn value(output: &RenderOutput, role: SemanticsRole) -> String {
    let node = output
        .semantics
        .iter()
        .find(|node| node.role == role)
        .expect("the widget is described");
    match &node.value {
        Some(SemanticsValue::Text(text)) => text.clone(),
        other => panic!("the widget reports {other:?}"),
    }
}

/// The name the first widget of `role` has for assistive technology.
fn name(output: &RenderOutput, role: SemanticsRole) -> String {
    output
        .semantics
        .iter()
        .find(|node| node.role == role)
        .and_then(|node| node.name.clone())
        .expect("the widget is named")
}

/// A theme whose text, accent and selection colors no other theme has.
fn third_theme() -> DefaultTheme {
    let mut theme = DefaultTheme::light();
    theme.palette.text = Color::rgba(0.3, 0.1, 0.5, 1.0);
    theme.palette.text_muted = Color::rgba(0.9, 0.1, 0.6, 1.0);
    theme.palette.accent = Color::rgba(0.1, 0.7, 0.6, 1.0);
    theme.palette.selection = Color::rgba(0.9, 0.8, 0.2, 1.0);
    theme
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

#[test]
fn section_label_color_is_made_from_the_theme_the_label_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let third = third_theme();
    assert_ne!(light.palette.text_muted, dark.palette.text_muted);
    assert_ne!(dark.palette.text_muted, dark.surfaces.text_faint);

    let label = || SectionLabel::new("Recent").color_with_theme(|theme| theme.palette.text_muted);
    let color = |output: RenderOutput| text_style(&output).color;

    // No theme anywhere, the window's, the scope's, the label's own, and
    // its own reader, each winning over the one before.
    assert_eq!(color(render(label())), default.palette.text_muted);
    let (mut runtime, window_id) = open_in(WindowBuilder::new().provide(light).root(label()));
    assert_eq!(
        color(runtime.render(window_id).unwrap()),
        light.palette.text_muted
    );
    let (mut runtime, window_id) = open_in(
        WindowBuilder::new()
            .provide(light)
            .root(ThemeScope::fixed(dark, label())),
    );
    assert_eq!(
        color(runtime.render(window_id).unwrap()),
        dark.palette.text_muted
    );
    assert_eq!(
        color(render(ThemeScope::fixed(dark, label().theme(light)))),
        light.palette.text_muted
    );
    assert_eq!(
        color(render(ThemeScope::fixed(
            dark,
            label().theme(light).theme_when(move || third)
        ))),
        third.palette.text_muted
    );

    // The label follows its scope as the scope's theme changes.
    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), label()));
    assert_eq!(
        color(runtime.render(window_id).unwrap()),
        light.palette.text_muted
    );
    theme.set(dark);
    assert_eq!(
        color(runtime.render(window_id).unwrap()),
        dark.palette.text_muted
    );
    assert_follows_theme_scope(label, SectionLabel::theme);

    // Of a fixed color and one made from the theme, the one set last wins.
    assert_eq!(
        color(render(ThemeScope::fixed(
            dark,
            SectionLabel::new("Recent")
                .color(RED)
                .color_with_theme(|theme| theme.palette.text_muted)
        ))),
        dark.palette.text_muted
    );
    assert_eq!(
        color(render(ThemeScope::fixed(
            dark,
            SectionLabel::new("Recent")
                .color_with_theme(|theme| theme.palette.text_muted)
                .color(RED)
        ))),
        RED
    );
}

#[test]
fn color_swatch_color_is_made_from_the_theme_the_swatch_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let third = third_theme();
    assert_ne!(light.palette.text_muted, dark.palette.text_muted);

    let swatch = || ColorSwatch::from_theme("Muted", |theme| theme.palette.text_muted);
    // What a swatch of a fixed color reports as its value.
    let reported = |color: Color| {
        value(
            &render(ColorSwatch::new("Muted", color)),
            SemanticsRole::ColorSwatch,
        )
    };
    // The swatch fills with `color` and reports it.
    #[track_caller]
    fn assert_shows(output: &RenderOutput, color: Color, reported: &str) {
        assert!(fills(output).contains(&color), "the swatch fills with it");
        assert_eq!(value(output, SemanticsRole::ColorSwatch), reported);
    }
    assert_ne!(
        reported(light.palette.text_muted),
        reported(dark.palette.text_muted)
    );

    // No theme anywhere, the window's, the scope's, the swatch's own, and
    // its own reader, each winning over the one before.
    assert_shows(
        &render(swatch()),
        default.palette.text_muted,
        &reported(default.palette.text_muted),
    );
    let (mut runtime, window_id) = open_in(WindowBuilder::new().provide(dark).root(swatch()));
    assert_shows(
        &runtime.render(window_id).unwrap(),
        dark.palette.text_muted,
        &reported(dark.palette.text_muted),
    );
    let (mut runtime, window_id) = open_in(
        WindowBuilder::new()
            .provide(dark)
            .root(ThemeScope::fixed(light, swatch())),
    );
    assert_shows(
        &runtime.render(window_id).unwrap(),
        light.palette.text_muted,
        &reported(light.palette.text_muted),
    );
    let output = render(ThemeScope::fixed(dark, swatch().theme(light)));
    assert_shows(
        &output,
        light.palette.text_muted,
        &reported(light.palette.text_muted),
    );
    assert!(!fills(&output).contains(&dark.palette.text_muted));
    assert_shows(
        &render(ThemeScope::fixed(
            dark,
            swatch().theme(light).theme_when(move || third),
        )),
        third.palette.text_muted,
        &reported(third.palette.text_muted),
    );

    // The swatch follows its scope as the scope's theme changes, in what it
    // paints, in what it reports, and in the color it hands to a press.
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let presses = Rc::clone(&pressed);
    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(
        theme.clone(),
        swatch().on_press(move |color| presses.borrow_mut().push(color)),
    ));
    let press = |runtime: &mut Runtime| {
        let at = Point::new(16.0, 16.0);
        for (kind, down) in [
            (PointerEventKind::Down, true),
            (PointerEventKind::Up, false),
        ] {
            runtime
                .handle_event(window_id, primary_pointer(kind, at, down))
                .unwrap();
        }
    };
    assert_shows(
        &runtime.render(window_id).unwrap(),
        light.palette.text_muted,
        &reported(light.palette.text_muted),
    );
    press(&mut runtime);
    theme.set(dark);
    let output = runtime.render(window_id).unwrap();
    assert_shows(
        &output,
        dark.palette.text_muted,
        &reported(dark.palette.text_muted),
    );
    assert!(!fills(&output).contains(&light.palette.text_muted));
    press(&mut runtime);
    assert_eq!(
        pressed.borrow().as_slice(),
        [light.palette.text_muted, dark.palette.text_muted]
    );
    assert_follows_theme_scope(swatch, ColorSwatch::theme);
    assert_follows_theme_scope(
        || ColorSwatch::new("Muted", RED).color_with_theme(|theme| theme.palette.text_muted),
        ColorSwatch::theme,
    );

    // Of a reader and a color made from the theme, the one set last wins,
    // and either replaces the color the swatch was built with.
    let shown = |swatch: ColorSwatch| {
        value(
            &render(ThemeScope::fixed(dark, swatch)),
            SemanticsRole::ColorSwatch,
        )
    };
    let blue = Color::rgba(0.0, 0.0, 1.0, 1.0);
    assert_eq!(
        shown(ColorSwatch::new("Muted", RED).color_with_theme(|theme| theme.palette.text_muted)),
        reported(dark.palette.text_muted)
    );
    assert_eq!(
        shown(
            ColorSwatch::new("Muted", RED)
                .color_when(move || blue)
                .color_with_theme(|theme| theme.palette.text_muted)
        ),
        reported(dark.palette.text_muted)
    );
    assert_eq!(
        shown(
            ColorSwatch::new("Muted", RED)
                .color_with_theme(|theme| theme.palette.text_muted)
                .color_when(move || blue)
        ),
        reported(blue)
    );
    assert_eq!(shown(swatch().color_when(move || blue)), reported(blue));
}

#[test]
fn brush_preview_spec_is_made_from_the_theme_the_preview_resolves() {
    // A brush in the theme's muted text color, as wide as half a control of
    // the theme is high, so the theme shows in what the preview paints and
    // reports.
    fn spec(theme: &DefaultTheme) -> BrushPreviewSpec {
        BrushPreviewSpec::new(
            theme.palette.text_muted,
            theme.metrics.min_height * 0.5,
            1.0,
            BrushPreviewShape::Round,
        )
    }
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let large = other_theme();
    let third = third_theme();
    assert_ne!(light.palette.text_muted, dark.palette.text_muted);

    let preview = || BrushPreview::new("Brush").spec_with_theme(spec);
    // What a preview of a fixed brush reports as its value.
    let reported = |spec: BrushPreviewSpec| {
        value(
            &render(BrushPreview::new("Brush").spec(spec)),
            SemanticsRole::Image,
        )
    };
    // The preview draws the brush of `theme` and reports it.
    #[track_caller]
    fn assert_shows(output: &RenderOutput, theme: &DefaultTheme, reported: &str) {
        assert!(
            fills(output).contains(&theme.palette.text_muted),
            "the preview draws the brush in the theme's color"
        );
        assert_eq!(value(output, SemanticsRole::Image), reported);
    }
    assert_ne!(reported(spec(&default)), reported(spec(&large)));

    // No theme anywhere, the window's, the scope's, the preview's own, and
    // its own reader, each winning over the one before.
    assert_shows(&render(preview()), &default, &reported(spec(&default)));
    let (mut runtime, window_id) = open_in(WindowBuilder::new().provide(large).root(preview()));
    assert_shows(
        &runtime.render(window_id).unwrap(),
        &large,
        &reported(spec(&large)),
    );
    let (mut runtime, window_id) = open_in(
        WindowBuilder::new()
            .provide(large)
            .root(ThemeScope::fixed(light, preview())),
    );
    assert_shows(
        &runtime.render(window_id).unwrap(),
        &light,
        &reported(spec(&light)),
    );
    let output = render(ThemeScope::fixed(dark, preview().theme(light)));
    assert_shows(&output, &light, &reported(spec(&light)));
    assert!(!fills(&output).contains(&dark.palette.text_muted));
    assert_shows(
        &render(ThemeScope::fixed(
            dark,
            preview().theme(light).theme_when(move || third),
        )),
        &third,
        &reported(spec(&third)),
    );

    // The preview follows its scope as the scope's theme changes, in what
    // it paints and in what it reports.
    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), preview()));
    assert_shows(
        &runtime.render(window_id).unwrap(),
        &light,
        &reported(spec(&light)),
    );
    theme.set(large);
    let output = runtime.render(window_id).unwrap();
    assert_shows(&output, &large, &reported(spec(&large)));
    assert!(!fills(&output).contains(&light.palette.text_muted));
    assert_follows_theme_scope(preview, BrushPreview::theme);

    // Of a fixed brush, a reader and a brush made from the theme, the one
    // set last wins.
    let shown = |preview: BrushPreview| {
        value(
            &render(ThemeScope::fixed(dark, preview)),
            SemanticsRole::Image,
        )
    };
    let fixed = BrushPreviewSpec::new(RED, 9.0, 0.5, BrushPreviewShape::Square);
    let read = BrushPreviewSpec::new(RED, 31.0, 0.25, BrushPreviewShape::Square);
    let brush = || BrushPreview::new("Brush");
    assert_eq!(
        shown(brush().spec(fixed).spec_with_theme(spec)),
        reported(spec(&dark))
    );
    assert_eq!(
        shown(brush().spec_when(move || read).spec_with_theme(spec)),
        reported(spec(&dark))
    );
    assert_eq!(
        shown(brush().spec_with_theme(spec).spec(fixed)),
        reported(fixed)
    );
    assert_eq!(
        shown(brush().spec_with_theme(spec).spec_when(move || read)),
        reported(read)
    );
    assert_eq!(
        shown(brush().spec_when(move || read).spec(fixed)),
        reported(fixed)
    );
}

#[test]
fn rich_text_style_is_made_from_the_theme_the_widget_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let large = other_theme();
    let third = third_theme();
    assert_ne!(light.body_text_style(), dark.body_text_style());
    assert_ne!(
        default.body_text_style().font_size,
        large.body_text_style().font_size
    );

    let text = || {
        RichText::from_plain_text_with_theme("Several words of text", DefaultTheme::body_text_style)
    };
    let style = |output: RenderOutput| text_style(&output);

    // No theme anywhere, the window's, the scope's, the widget's own, and
    // its own reader, each winning over the one before.
    assert_eq!(style(render(text())), default.body_text_style());
    let (mut runtime, window_id) = open_in(WindowBuilder::new().provide(light).root(text()));
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        light.body_text_style()
    );
    let (mut runtime, window_id) = open_in(
        WindowBuilder::new()
            .provide(light)
            .root(ThemeScope::fixed(large, text())),
    );
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        large.body_text_style()
    );
    assert_eq!(
        style(render(ThemeScope::fixed(dark, text().theme(light)))),
        light.body_text_style()
    );
    assert_eq!(
        style(render(ThemeScope::fixed(
            dark,
            text().theme(light).theme_when(move || third)
        ))),
        third.body_text_style()
    );

    // The widget follows its scope as the scope's theme changes: it is
    // measured again, and paints the text in the new style.
    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), text()));
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        light.body_text_style()
    );
    theme.set(large);
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        large.body_text_style()
    );
    assert_follows_theme_scope(text, RichText::theme);

    // The document the widget holds is the text in the default theme's
    // style, whatever theme it is shown in.
    assert_eq!(
        text().document(),
        &TextDocument::from_plain_text("Several words of text", default.body_text_style())
    );
}

#[test]
fn rich_text_document_is_made_from_the_theme_the_widget_resolves() {
    // A document whose text and whose style come from the theme.
    fn document(theme: &DefaultTheme) -> TextDocument {
        TextDocument::from_plain_text(
            format!("Rows are {} high", theme.metrics.min_height),
            theme.text_style(theme.palette.text_muted),
        )
    }
    let shown = |theme: &DefaultTheme| document(theme).plain_text();
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let large = other_theme();
    assert_ne!(shown(&default), shown(&large));
    assert_ne!(light.palette.text_muted, dark.palette.text_muted);

    let text = || RichText::default().document_with_theme(document);
    #[track_caller]
    fn assert_shows(output: &RenderOutput, theme: &DefaultTheme) {
        assert_eq!(
            text_style(output),
            theme.text_style(theme.palette.text_muted),
            "the style the text is painted in"
        );
        assert_eq!(
            name(output, SemanticsRole::Text),
            document(theme).plain_text()
        );
    }

    assert_shows(&render(text()), &default);
    assert_shows(&render(ThemeScope::fixed(large, text())), &large);
    assert_shows(
        &render(ThemeScope::fixed(large, text().theme(light))),
        &light,
    );

    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), text()));
    assert_shows(&runtime.render(window_id).unwrap(), &light);
    theme.set(large);
    assert_shows(&runtime.render(window_id).unwrap(), &large);
    assert_follows_theme_scope(text, RichText::theme);

    // Of a reader and a document made from the theme, the one set last
    // wins, and a document set on the widget replaces both.
    let read = || TextDocument::from_plain_text("Read", DefaultTheme::light().body_text_style());
    let named = |text: RichText| name(&render(ThemeScope::fixed(large, text)), SemanticsRole::Text);
    assert_eq!(
        named(
            RichText::plain("Fixed")
                .document_when(read)
                .document_with_theme(document)
        ),
        shown(&large)
    );
    assert_eq!(
        named(
            RichText::plain("Fixed")
                .document_with_theme(document)
                .document_when(read)
        ),
        "Read"
    );
    let mut replaced = RichText::plain("Fixed").document_with_theme(document);
    replaced.set_document(TextDocument::from_plain_text(
        "Set later",
        light.body_text_style(),
    ));
    assert_eq!(named(replaced), "Set later");
    // The document the widget was built with stays the one it holds.
    assert_eq!(
        RichText::plain("Fixed")
            .document_with_theme(document)
            .document()
            .plain_text(),
        "Fixed"
    );
}

#[test]
fn rich_text_is_measured_again_for_the_theme_only_when_the_theme_makes_its_document() {
    // Counts the calls of the function that supplies a document, in a
    // window that holds enough other widgets for a change to stay with the
    // widgets that follow it.
    let window = |theme: &Signal<DefaultTheme>, text: fn(Rc<Cell<usize>>) -> RichText| {
        let calls = Rc::new(Cell::new(0_usize));
        let mut stack = Stack::vertical().with_child(text(Rc::clone(&calls)));
        for _ in 0..16 {
            stack = stack.with_child(SizedBox::new().size(Size::new(40.0, 20.0)));
        }
        let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), stack));
        runtime.render(window_id).unwrap();
        (runtime, window_id, calls)
    };

    // A document made from the theme is made again when the theme changes.
    let theme = Signal::new(DefaultTheme::light());
    let (mut runtime, window_id, calls) = window(&theme, |calls| {
        RichText::default().document_with_theme(move |theme| {
            calls.set(calls.get() + 1);
            TextDocument::from_plain_text("Made", theme.body_text_style())
        })
    });
    let before = calls.get();
    assert!(before > 0);
    theme.set(DefaultTheme::dark());
    runtime.render(window_id).unwrap();
    assert!(calls.get() > before);

    // A document a reader supplies does not depend on the theme, so a
    // change of the theme leaves the widget as it is.
    let theme = Signal::new(DefaultTheme::light());
    let (mut runtime, window_id, calls) = window(&theme, |calls| {
        RichText::default().document_when(move || {
            calls.set(calls.get() + 1);
            TextDocument::from_plain_text("Read", DefaultTheme::light().body_text_style())
        })
    });
    let before = calls.get();
    assert!(before > 0);
    theme.set(DefaultTheme::dark());
    runtime.render(window_id).unwrap();
    assert_eq!(calls.get(), before);
}

#[test]
fn plain_rich_text_takes_the_body_style_of_the_theme_it_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let large = other_theme();
    assert_ne!(light.body_text_style(), dark.body_text_style());

    let text = || RichText::plain("Several words of text");
    let style = |output: RenderOutput| text_style(&output);

    assert_eq!(style(render(text())), default.body_text_style());
    assert_eq!(
        style(render(ThemeScope::fixed(large, text()))),
        large.body_text_style()
    );
    assert_eq!(
        style(render(ThemeScope::fixed(dark, text().theme(light)))),
        light.body_text_style()
    );

    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), text()));
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        light.body_text_style()
    );
    theme.set(large);
    assert_eq!(
        style(runtime.render(window_id).unwrap()),
        large.body_text_style()
    );
    assert_follows_theme_scope(text, RichText::theme);

    // The document the widget holds is the text in the default theme's
    // style, and a document set on it replaces the one the theme makes.
    assert_eq!(
        text().document(),
        &TextDocument::from_plain_text("Several words of text", default.body_text_style())
    );
    let mut replaced = text();
    replaced.set_document(TextDocument::from_plain_text(
        "Set later",
        light.body_text_style(),
    ));
    assert_eq!(
        style(render(ThemeScope::fixed(dark, replaced))),
        light.body_text_style()
    );
}

/// Selects the start of the first line of the text at the top of the window
/// by dragging over it.
fn select_text(runtime: &mut Runtime, window_id: WindowId) {
    runtime.render(window_id).unwrap();
    for (kind, x, down) in [
        (PointerEventKind::Down, 2.0, true),
        (PointerEventKind::Move, 90.0, true),
        (PointerEventKind::Up, 90.0, false),
    ] {
        runtime
            .handle_event(window_id, primary_pointer(kind, Point::new(x, 8.0), down))
            .unwrap();
    }
}

#[test]
fn rich_text_selection_is_drawn_in_the_selection_color_of_the_theme_it_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let dark = DefaultTheme::dark();
    let third = third_theme();
    assert_ne!(light.palette.selection, dark.palette.selection);

    // The text keeps one style in every theme, so that only its selection
    // shows the theme.
    let text = || {
        RichText::from_plain_text("Several words of text", light.body_text_style())
            .selectable(SelectionScope::new())
    };
    let selected = |root: Box<dyn FnOnce() -> (Runtime, WindowId)>| {
        let (mut runtime, window_id) = root();
        select_text(&mut runtime, window_id);
        fills(&runtime.render(window_id).unwrap())
    };

    // Nothing is selected, so nothing is filled.
    assert_eq!(fills(&render(text())), []);

    // No theme anywhere, the window's, the scope's, the widget's own, and
    // its own reader, each winning over the one before.
    assert_eq!(
        selected(Box::new(move || open(text()))),
        [default.palette.selection]
    );
    assert_eq!(
        selected(Box::new(move || open_in(
            WindowBuilder::new().provide(dark).root(text())
        ))),
        [dark.palette.selection]
    );
    assert_eq!(
        selected(Box::new(move || open_in(
            WindowBuilder::new()
                .provide(dark)
                .root(ThemeScope::fixed(third, text()))
        ))),
        [third.palette.selection]
    );
    assert_eq!(
        selected(Box::new(move || open(ThemeScope::fixed(
            dark,
            text().theme(light)
        )))),
        [light.palette.selection]
    );
    assert_eq!(
        selected(Box::new(move || open(ThemeScope::fixed(
            dark,
            text().theme(light).theme_when(move || third)
        )))),
        [third.palette.selection]
    );

    // A color set on the widget wins over the theme's.
    assert_eq!(
        selected(Box::new(move || open(ThemeScope::fixed(
            dark,
            text().selection_color(RED)
        )))),
        [RED]
    );

    // The selection follows the scope as the scope's theme changes, with
    // nothing else of the widget depending on the theme.
    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), text()));
    select_text(&mut runtime, window_id);
    assert_eq!(
        fills(&runtime.render(window_id).unwrap()),
        [light.palette.selection]
    );
    theme.set(dark);
    assert_eq!(
        fills(&runtime.render(window_id).unwrap()),
        [dark.palette.selection]
    );
}

#[test]
fn brush_preview_with_no_spec_draws_in_the_accent_of_the_theme_it_resolves() {
    let default = DefaultTheme::default();
    let light = DefaultTheme::light();
    let third = third_theme();
    assert_ne!(third.palette.accent, default.palette.accent);
    assert_ne!(third.palette.accent, light.palette.accent);

    let preview = || BrushPreview::new("Brush");
    let draws =
        |output: &RenderOutput, theme: &DefaultTheme| fills(output).contains(&theme.palette.accent);

    assert!(draws(&render(preview()), &default));
    let output = render(ThemeScope::fixed(third, preview()));
    assert!(draws(&output, &third));
    assert!(!draws(&output, &default));
    let output = render(ThemeScope::fixed(third, preview().theme(light)));
    assert!(draws(&output, &light));
    assert!(!draws(&output, &third));

    let theme = Signal::new(light);
    let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), preview()));
    assert!(draws(&runtime.render(window_id).unwrap(), &light));
    theme.set(third);
    let output = runtime.render(window_id).unwrap();
    assert!(draws(&output, &third));
    assert!(!draws(&output, &light));
    assert_follows_theme_scope(preview, BrushPreview::theme);

    // The brush is the same in every theme but for its color, and a spec
    // set on the preview replaces it.
    assert_eq!(
        value(&render(preview()), SemanticsRole::Image),
        value(
            &render(preview().spec(BrushPreviewSpec::new(
                RED,
                18.0,
                1.0,
                BrushPreviewShape::Round
            ))),
            SemanticsRole::Image
        )
    );
    let output = render(ThemeScope::fixed(
        third,
        preview().spec(BrushPreviewSpec::new(
            RED,
            18.0,
            1.0,
            BrushPreviewShape::Round,
        )),
    ));
    assert!(fills(&output).contains(&RED));
    assert!(!draws(&output, &third));
}
