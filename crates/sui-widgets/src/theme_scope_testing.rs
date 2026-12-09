//! Checks, for tests, that a stock widget takes the theme of the scope it is
//! under.

use sui_core::{Event, Size, WindowEvent, WindowId};
use sui_reactive::Signal;
use sui_runtime::{Application, Runtime, Widget, WindowBuilder};
use sui_scene::SceneCommand;

use crate::{ControlSize, DefaultTheme, ThemeScope};

/// A theme that differs from the default theme in its colors and in its
/// sizes, so that a widget which misses it paints and measures differently.
pub(crate) fn other_theme() -> DefaultTheme {
    DefaultTheme::dark().with_size(ControlSize::Large)
}

fn open<W>(root: W) -> (Runtime, WindowId)
where
    W: Widget + 'static,
{
    let mut runtime = Application::new()
        .window(WindowBuilder::new().title("Theme scope").root(root))
        .build()
        .unwrap();
    let window_id = runtime.window_ids()[0];
    runtime
        .handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(640.0, 480.0))),
        )
        .unwrap();
    (runtime, window_id)
}

/// What the window paints, one line for each command, without the widget,
/// layer and text layout identities that differ from one window to the next.
fn painted(runtime: &mut Runtime, window_id: WindowId) -> Vec<String> {
    let output = runtime.render(window_id).unwrap();
    let registry = output.frame.text_layout_registry.as_ref();
    let mut commands = Vec::new();
    let shaped = |origin, bounds, color, layout: Option<&sui_text::TextLayout>| match layout {
        Some(layout) => {
            let runs = (0..layout.runs().len())
                .map(|run| layout.run_style(run))
                .collect::<Vec<_>>();
            format!(
                "text {:?} at {origin:?} in {bounds:?} color {color:?} box {:?} measured {:?} \
                 style {:?} runs {runs:?}",
                layout.text(),
                layout.box_size(),
                layout.measurement(),
                layout.style(),
            )
        }
        None => format!("text at {origin:?} in {bounds:?} color {color:?}, layout missing"),
    };
    output.frame.scene.visit_commands(&mut |command| {
        commands.push(match command {
            SceneCommand::Layer(layer) => {
                let layer = &layer.descriptor;
                format!(
                    "layer bounds {:?} content {:?} paint {:?} properties {:?}",
                    layer.bounds, layer.content_bounds, layer.paint_bounds, layer.properties
                )
            }
            SceneCommand::DrawShapedText(text) => shaped(
                text.origin,
                text.bounds,
                text.color_override,
                text.resolve(registry),
            ),
            SceneCommand::DrawShapedTextWindow(text) => format!(
                "lines {:?} of {}",
                text.line_range,
                shaped(
                    text.origin,
                    text.bounds,
                    text.color_override,
                    text.resolve(registry)
                )
            ),
            other => without_image_handles(&format!("{other:?}")),
        });
    });
    commands
}

/// `command` without the numbers of its image handles. A widget that paints
/// an image of its own registers it under a handle made from its widget id,
/// which differs from one window to the next.
fn without_image_handles(command: &str) -> String {
    const HANDLE: &str = "ImageHandle(";
    let mut kept = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(at) = rest.find(HANDLE) {
        kept.push_str(&rest[..at + HANDLE.len()]);
        rest = rest[at + HANDLE.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    kept.push_str(rest);
    kept
}

fn paint<W>(root: W) -> Vec<String>
where
    W: Widget + 'static,
{
    let (mut runtime, window_id) = open(root);
    painted(&mut runtime, window_id)
}

#[track_caller]
fn assert_same_paint(what: &str, painted: &[String], expected: &[String]) {
    if painted == expected {
        return;
    }
    let at = painted
        .iter()
        .zip(expected)
        .position(|(painted, expected)| painted != expected)
        .unwrap_or(painted.len().min(expected.len()));
    panic!(
        "{what}: {} commands painted, {} expected; they differ first at command {at}:\n  \
         painted:  {}\n  expected: {}",
        painted.len(),
        expected.len(),
        painted.get(at).map_or("nothing", String::as_str),
        expected.get(at).map_or("nothing", String::as_str),
    );
}

/// Asserts that `root` paints what `expected` paints.
#[track_caller]
pub(crate) fn assert_paints_like<W, E>(what: &str, root: W, expected: E)
where
    W: Widget + 'static,
    E: Widget + 'static,
{
    assert_same_paint(what, &paint(root), &paint(expected));
}

/// Asserts that `root`, shown and then changed by `change`, paints what
/// `expected` paints. Nothing but `change` tells the window to paint again.
#[track_caller]
pub(crate) fn assert_paints_like_after<W, E>(
    what: &str,
    root: W,
    change: impl FnOnce(),
    expected: E,
) where
    W: Widget + 'static,
    E: Widget + 'static,
{
    let (mut runtime, window_id) = open(root);
    let _ = painted(&mut runtime, window_id);
    change();
    assert_same_paint(what, &painted(&mut runtime, window_id), &paint(expected));
}

/// Asserts that the widget `build` makes takes its theme from the scope it
/// is under, and that a theme set on it with `set_theme` wins over the
/// scope's:
///
/// - under a scope, it paints what it paints with the scope's theme set on
///   it, so every part of it measures and paints with the inherited theme;
/// - it paints that again after the scope's theme changes to it, so every
///   part of it follows the theme.
///
/// `build` must make the same widget each time, and one that paints
/// something the theme shows in.
#[track_caller]
pub(crate) fn assert_follows_theme_scope<W>(
    build: impl Fn() -> W,
    set_theme: impl Fn(W, DefaultTheme) -> W,
) where
    W: Widget + 'static,
{
    let default = DefaultTheme::default();
    let plain = paint(ThemeScope::fixed(default, build()));

    // A theme that only recolors the widget leaves its size as it is, so
    // nothing but the theme tells the widget to paint again. One that also
    // resizes it shows whether it measures with the theme.
    let mut theme_shows = false;
    for (change, other) in [
        ("colors", DefaultTheme::dark()),
        ("colors and sizes", other_theme()),
    ] {
        let expected = paint(ThemeScope::fixed(default, set_theme(build(), other)));
        theme_shows |= plain != expected;

        assert_same_paint(
            &format!("under a scope, in a theme with other {change}"),
            &paint(ThemeScope::fixed(other, build())),
            &expected,
        );

        let theme = Signal::new(default);
        let (mut runtime, window_id) = open(ThemeScope::new(theme.clone(), build()));
        assert_same_paint(
            "under a scope whose theme can change",
            &painted(&mut runtime, window_id),
            &plain,
        );
        theme.set(other);
        assert_same_paint(
            &format!("after the scope's theme changed its {change}"),
            &painted(&mut runtime, window_id),
            &expected,
        );
    }
    assert!(
        theme_shows,
        "the widget paints the same in every theme, so this check says nothing about it"
    );
}
