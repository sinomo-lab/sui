//! The pointer cursors the stock widgets choose.

use sui_core::{
    CursorIcon, Event, Point, PointerButton, PointerButtons, PointerEvent, PointerEventKind, Rect,
    Size, WindowEvent, WindowId,
};
use sui_layout::Axis;
use sui_runtime::{Application, Runtime, Widget, WindowBuilder};

use crate::{
    CursorRegion, Label, Link, NumberInput, ScrollBar, ScrollState, SelectionScope, SizedBox,
    SplitView, Stack, TextArea, TextInput,
};

const WINDOW: Size = Size::new(400.0, 300.0);

fn open(root: impl Widget + 'static) -> (Runtime, WindowId) {
    let mut runtime = Application::new()
        .window(
            WindowBuilder::new()
                .title("Cursors")
                .initial_size(WINDOW)
                .root(root),
        )
        .build()
        .unwrap();
    let window_id = runtime.window_ids()[0];
    runtime
        .handle_event(window_id, Event::Window(WindowEvent::Resized(WINDOW)))
        .unwrap();
    runtime.render(window_id).unwrap();
    (runtime, window_id)
}

/// Where the `index`-th widget whose type name ends in `name` is arranged.
fn bounds_of(runtime: &Runtime, window_id: WindowId, name: &str, index: usize) -> Rect {
    runtime
        .widget_graph(window_id)
        .unwrap()
        .nodes
        .iter()
        .filter(|node| node.widget_name.ends_with(name))
        .nth(index)
        .unwrap_or_else(|| panic!("no widget {name} #{index}"))
        .bounds
}

fn center(rect: Rect) -> Point {
    Point::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    )
}

fn send(
    runtime: &mut Runtime,
    window_id: WindowId,
    kind: PointerEventKind,
    position: Point,
) -> CursorIcon {
    let mut pointer = PointerEvent::new(kind, position);
    match kind {
        PointerEventKind::Down => {
            pointer.button = Some(PointerButton::Primary);
            pointer.buttons = PointerButtons::new(1);
        }
        PointerEventKind::Up => pointer.button = Some(PointerButton::Primary),
        _ => {}
    }
    runtime
        .handle_event(window_id, Event::Pointer(pointer))
        .unwrap();
    runtime.window_cursor_state(window_id).unwrap().icon
}

fn hover(runtime: &mut Runtime, window_id: WindowId, position: Point) -> CursorIcon {
    send(runtime, window_id, PointerEventKind::Move, position)
}

#[test]
fn text_fields_show_the_text_cursor_while_they_take_input() {
    let (mut runtime, window_id) = open(
        Stack::vertical()
            .gap(8.0)
            .with_child(TextInput::new("Name"))
            .with_child(TextInput::new("Locked").enabled(false))
            .with_child(TextArea::new("Notes")),
    );
    let name = center(bounds_of(&runtime, window_id, "::TextInput", 0));
    let locked = center(bounds_of(&runtime, window_id, "::TextInput", 1));
    let notes = center(bounds_of(&runtime, window_id, "::TextArea", 0));

    assert_eq!(hover(&mut runtime, window_id, name), CursorIcon::Text);
    assert_eq!(hover(&mut runtime, window_id, locked), CursorIcon::Default);
    assert_eq!(hover(&mut runtime, window_id, notes), CursorIcon::Text);
    assert_eq!(
        hover(&mut runtime, window_id, Point::new(390.0, 290.0)),
        CursorIcon::Default
    );
}

#[test]
fn number_input_shows_the_text_cursor_over_its_text_and_not_its_steppers() {
    let (mut runtime, window_id) = open(Stack::vertical().with_child(NumberInput::new("Count")));
    let field = bounds_of(&runtime, window_id, "::NumberInput", 0);

    assert_eq!(
        hover(
            &mut runtime,
            window_id,
            Point::new(field.x() + 8.0, center(field).y)
        ),
        CursorIcon::Text
    );
    assert_eq!(
        hover(
            &mut runtime,
            window_id,
            Point::new(field.max_x() - 2.0, center(field).y)
        ),
        CursorIcon::Default
    );
}

#[test]
fn links_and_selectable_labels_show_what_they_do() {
    let (mut runtime, window_id) = open(
        Stack::vertical()
            .gap(8.0)
            .with_child(Link::new("Documentation", "https://example.com/docs"))
            .with_child(Link::new("Unavailable", "https://example.com").enabled(false))
            .with_child(Label::new("Plain text"))
            .with_child(Label::new("Text to select").selectable(SelectionScope::new())),
    );
    let link = center(bounds_of(&runtime, window_id, "::Link", 0));
    let disabled = center(bounds_of(&runtime, window_id, "::Link", 1));
    let plain = center(bounds_of(&runtime, window_id, "::Label", 0));
    let selectable = center(bounds_of(&runtime, window_id, "::Label", 1));

    assert_eq!(hover(&mut runtime, window_id, link), CursorIcon::Pointer);
    assert_eq!(
        hover(&mut runtime, window_id, disabled),
        CursorIcon::Default
    );
    assert_eq!(hover(&mut runtime, window_id, plain), CursorIcon::Default);
    assert_eq!(hover(&mut runtime, window_id, selectable), CursorIcon::Text);
}

#[test]
fn cursor_region_shows_its_cursor_where_its_content_chooses_none() {
    let (mut runtime, window_id) = open(CursorRegion::new(
        CursorIcon::Pointer,
        Stack::vertical()
            .gap(8.0)
            .with_child(Label::new("A card that opens something"))
            .with_child(TextInput::new("Rename")),
    ));
    let label = center(bounds_of(&runtime, window_id, "::Label", 0));
    let field = center(bounds_of(&runtime, window_id, "::TextInput", 0));

    assert_eq!(hover(&mut runtime, window_id, label), CursorIcon::Pointer);
    assert_eq!(hover(&mut runtime, window_id, field), CursorIcon::Text);
}

#[test]
fn scroll_bar_shows_the_standard_cursor_over_text() {
    let (mut runtime, window_id) = open(CursorRegion::new(
        CursorIcon::Text,
        Stack::horizontal()
            .with_child(Label::new("Text beside a scroll bar"))
            .with_child(
                SizedBox::new()
                    .height(120.0)
                    .child(ScrollBar::vertical(ScrollState::new())),
            ),
    ));
    let label = center(bounds_of(&runtime, window_id, "::Label", 0));
    let bar = center(bounds_of(&runtime, window_id, "::ScrollBar", 0));

    assert_eq!(hover(&mut runtime, window_id, label), CursorIcon::Text);
    assert_eq!(hover(&mut runtime, window_id, bar), CursorIcon::Default);
}

#[test]
fn split_view_shows_the_resize_cursor_over_its_divider() {
    for (axis, resize) in [
        (Axis::Horizontal, CursorIcon::ColResize),
        (Axis::Vertical, CursorIcon::RowResize),
    ] {
        let (mut runtime, window_id) = open(SplitView::new(
            axis,
            Label::new("First"),
            Label::new("Second"),
        ));
        // The divider starts in the middle of the window.
        let divider = Point::new(WINDOW.width / 2.0, WINDOW.height / 2.0);
        let first = Point::new(40.0, 40.0);

        assert_eq!(hover(&mut runtime, window_id, divider), resize);
        assert_eq!(hover(&mut runtime, window_id, first), CursorIcon::Default);

        // Dragged, the divider keeps its cursor while the pointer runs
        // ahead of it over a pane.
        assert_eq!(
            send(&mut runtime, window_id, PointerEventKind::Down, divider),
            resize
        );
        let mut dragged = PointerEvent::new(PointerEventKind::Move, first);
        dragged.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(dragged))
            .unwrap();
        assert_eq!(runtime.window_cursor_state(window_id).unwrap().icon, resize);
    }
}
