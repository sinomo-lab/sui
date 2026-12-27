# Input and Text Editing

[Previous: rich documents](rich-documents.md) · [API guide](README.md) ·
[Next: state and events](state-events-and-async.md)

SUI's input widgets share the same retained editor behavior: keyboard and IME
text entry, pointer and keyboard selection, a visible caret and selection,
clipboard operations, and editable accessibility semantics. Applications own
the resulting domain values; widgets own the transient editing mechanics.

## Choose the Right Field

| Widget | Value contract | Important behavior |
| --- | --- | --- |
| `TextInput` | One `String` line | Newlines are removed from initial, pasted, and programmatic values |
| `PasswordInput` | One real `String` line | Rendering is masked and semantics mark it as a password |
| `DateTimeInput` | One `String` line | Suggested `YYYY-MM-DD HH:MM`; parsing and timezone policy are application-owned |
| `TextArea` | Multiline `String` | Supports line breaks and optional submit-on-Enter behavior |
| `TextSurface` | Multiline text/editor surface | Use for richer editor overlays, spans, and document-style behavior |
| `NumberInput` | `f64` | Range, step, precision, keyboard editing, and steppers |


The first constructor argument is the accessible name. Placeholder text is a
visual editing hint; it is not a replacement for a durable name.

## Tutorial: Capture a Form Draft

```rust
use std::{cell::RefCell, rc::Rc};
use sui::prelude::*;

#[derive(Default)]
struct Draft {
    name: String,
    password: String,
    reminder: String,
    notes: String,
}

fn profile_form() -> impl Widget {
    let draft = Rc::new(RefCell::new(Draft::default()));

    let name_draft = Rc::clone(&draft);
    let name = TextInput::new("Display name")
        .placeholder("Ada Lovelace")
        .on_change(move |value| name_draft.borrow_mut().name = value);

    let password_draft = Rc::clone(&draft);
    let password = PasswordInput::new("Password")
        .placeholder("At least 12 characters")
        .on_change(move |value| password_draft.borrow_mut().password = value);

    let reminder_draft = Rc::clone(&draft);
    let reminder = DateTimeInput::new("Reminder time")
        .on_change(move |value| reminder_draft.borrow_mut().reminder = value);

    let notes_draft = Rc::clone(&draft);
    let notes = TextArea::new("Notes")
        .placeholder("Optional notes")
        .min_height(120.0)
        .on_change(move |value| notes_draft.borrow_mut().notes = value);

    let submit_draft = Rc::clone(&draft);
    let submit = Button::primary("Save").on_press(move || {
        let draft = submit_draft.borrow();
        // Validate and hand the draft to application code. Do not log the
        // password or keep extra plaintext copies.
        let _is_valid = !draft.name.trim().is_empty()
            && draft.password.chars().count() >= 12;
    });

    Stack::vertical()
        .gap(10.0)
        .alignment(Alignment::Stretch)
        .with_child(name)
        .with_child(password)
        .with_child(reminder)
        .with_child(notes)
        .with_child(submit)
}
```

`value(...)` sets the initial edit buffer. `current_value()` returns the
widget's current buffer, and `set_value(...)` replaces it when an owning custom
widget has mutable access. `on_change` receives an owned string after edits;
`on_change_with_ctx` additionally lets the callback invalidate other output.

### Bind an editable value

`TextInput`, `PasswordInput`, `DateTimeInput`, and `TextArea` accept
`bind_value(Signal<String>)`. The signal supplies the initial text. User edits
write back before change callbacks run. Setting the signal updates the retained
field and its semantics on the next frame.

```rust
use sui::prelude::*;

let name = Signal::new(String::new());
let can_save = name.select(|text| !text.trim().is_empty());
let field = TextInput::new("Name").bind_value(name.clone());
let save = Button::new("Save").enabled_from(can_save);
let form = sui::column![field, save].gap(8.0);
```

An equal displayed value preserves selection, undo history, and IME preedit.
A different external value replaces the document and moves the caret to its end.
Single-line fields strip line breaks for display and keep externally supplied
signal values intact until the next edit. `set_value` writes through an active
binding. A subsequent `value(...)` builder selects a fixed initial value instead.

## Long Values in a Narrow Field

A `TextInput` cuts a value wider than itself at its edge and scrolls it with
the caret. A field that mostly shows a value, such as a path, can shorten it
with "…" instead while nobody edits it:

```rust
use sui::prelude::*;

fn folder_field(path: &str) -> impl Widget {
    TextInput::new("Folder path")
        .value(path)
        .elision(Elision::PATH)
}
```

`elision(Elision::PATH)` keeps the end of a path, from a `/` or `\` on, as in
"…/assets/images". `text_overflow(TextOverflow::Ellipsis)` on its own leaves
out the end, as in "/services/web…", and `Elision::before(&[':'])` takes
separators of your own. Setting an elision turns the ellipsis on. An explicit
`text_overflow(TextOverflow::Clip)` keeps the value cut at the edge, whichever
of the two is set first.

Only the painted text changes:

- The value, the selection, `on_change` and accessibility keep the whole
  text. Size and baseline of the field stay the same.
- A focused field shows and scrolls the whole value, as it does without the
  option. The shortened value comes back when the focus leaves, also when the
  window loses it, and an edit that is not finished is shortened with it.
- The option is set when the field is built. A field in the tree has no
  setter for it. A widget of your own that holds the `TextInput` can build it
  anew to show the whole value for a time, and ask for a paint:

  ```rust
  let input = std::mem::replace(&mut self.input, TextInput::new(""));
  self.input = input.text_overflow(TextOverflow::Clip);
  ctx.request_paint();
  ```
- A press puts the caret at the character that was pressed, and a press on a
  "…" at the nearest end of the text beside it. The whole value then shows,
  scrolled so that the letters that were shown stay where they were, as far
  as the scroll range allows and the caret stays in view. In a value that
  mixes directions, such as a path with Hebrew names in it, the text also
  moves to bring the caret into view, because a caret where the direction
  changes can stand away from the pressed character. A separator that reads
  the other way in the whole value, as the "/" between two Hebrew names does,
  goes to the other side of its neighbours. Because the text can move, the
  pointer selects nothing until it has moved more than 3 px to the side of
  the press. From there it selects up to the character under it, as in any
  drag. Shift and a press extend the selection to the pressed character.
- Focus by Tab or from code leaves the caret where it was and scrolls it into
  view.
- A selection in a field without the focus is kept and can be copied, but it
  is not painted over a shortened value. It shows again with the focus.
- A read-only or disabled field shortens its value in its own colors.
- A placeholder too wide for the field ends in "…", with or without the
  focus, and never loses its start.

`PasswordInput` and `DateTimeInput` do not take these options.

## Selection and Clipboard

Focused text fields support ordinary platform editing gestures:

- Pointer click and drag place the caret or select a range.
- Shift-modified navigation extends keyboard selection.
- Select all, copy, cut, and paste use the runtime clipboard service.
- Clipboard and semantic edit operations honor `read_only`.
- Selection and caret offsets use UTF-8 byte positions internally while text
  movement respects grapheme boundaries.

The concrete input types expose `selected_text`, `select_all`, `copy`, `cut`,
and `paste` for a composite widget that directly owns the field and has an
`EventCtx`. Application menus should normally route a command to the retained
editor instead of reaching into it:

```rust,ignore
// `editor_id` is the WidgetId of the retained input or text surface.
ctx.post_command(editor_id, TEXT_COMMAND, TextCommand::Paste);
```

`TextCommand::{Cut, Copy, Paste, SelectAll}` is understood by `TextInput`,
`TextArea`, and `TextSurface`. Posting the command after a context-menu action
keeps focus and editor ownership in one place.

A toolbar that acts on the editor being typed in should leave focus there.
Build its buttons with `focus_on_press(false)`, and send to the editor a
`FocusScope` around the editors last gave focus to:

```rust,ignore
let editors = FocusScopeState::new();
let copy = Button::new("Copy").focus_on_press(false).on_press_with_ctx({
    let editors = editors.clone();
    move |ctx| {
        if let Some(editor) = editors.last_focused() {
            ctx.post_command(editor, TEXT_COMMAND, TextCommand::Copy);
        }
    }
});
let fields = FocusScope::new(editor_column).state(editors);
```

Clicking the button then leaves the selection it copies in place. The button
stays focusable: Tab reaches it, Enter and Space press it, and assistive
technology can focus and activate it. An editor that receives a text command
without focus takes focus back, so pressing a toolbar button from the keyboard
returns to the editor. `FocusScopeState::last_focused_observable` follows the
same widget, for a label saying which editor the toolbar acts on.

## Shared Selection Scope

Each editable field works without a `SelectionScope`. Create and clone a scope
only when labels, rich text, or editor surfaces must participate in one
coordinated application selection:

```rust
use sui::prelude::*;

fn selectable_document() -> impl Widget {
    let selection = SelectionScope::new();

    Stack::vertical()
        .gap(8.0)
        .with_child(Label::new("Selectable heading").selectable(selection.clone()))
        .with_child(
            TextArea::new("Document body")
                .value("Select text across the document surface.")
                .selection_scope(selection),
        )
}
```

The scope tracks selection owners, ordering, payloads, and the active text
range. It can also represent image or application-defined selections, so it is
broader than an edit-buffer cursor.

## IME and Keyboard Text

The platform normalizes composed text into `ImeEvent` values. Built-in fields
handle composition start, update, commit, and end, including the composition
rectangle used by native candidate windows. Do not implement text entry by
concatenating `KeyboardEvent.key`; that fails for dead keys, input methods, and
many international layouts.

Keyboard events remain important for navigation and commands. Custom editors
should separate navigation/shortcut handling from committed text insertion in
the same way.

The IME is on while a widget paints a composition rectangle, as a focused
built-in field does, and on touch screens that shows the soft keyboard. A
touch that moves focus off an editor, such as a tap on a button below it,
leaves the keyboard up until the finger lifts, so the layout does not move
under the tap. A touch press on a `Button` or `IconButton` is also judged by
where the button was when the finger went down, so a relayout during the tap
does not cancel it. Build a submit button with `focus_on_press(false)` to keep
the editor, and its keyboard, after the tap.

## Pointer Cursors

The built-in widgets choose the pointer cursor for what is under it:

- the text cursor over text fields, editors, and text that can be selected;
- the pointing hand over links, including links in a rich document that has
  an `on_link` callback;
- resize cursors over a `SplitView` divider, a dock splitter, the corner of a
  floating dock panel, and the edge of a `VirtualTable` column that can be
  resized.

Everything else shows the platform's standard cursor. A disabled field or
link chooses none.

Wrap a widget in `CursorRegion` to give it a cursor:

```rust
use sui::prelude::*;

fn recent_project(name: &str) -> impl Widget {
    CursorRegion::new(CursorIcon::Pointer, Label::new(name))
}
```

A region's cursor shows wherever its content chooses none, so a text field
inside the region still shows the text cursor.

A custom widget chooses its cursor by implementing `Widget::cursor_at`. It is
asked with its arranged bounds and the pointer position, so it can answer for
a part of itself:

```rust,ignore
fn cursor_at(&self, bounds: Rect, point: Point) -> Option<CursorIcon> {
    self.handle_rect(bounds)
        .contains(point)
        .then_some(CursorIcon::Grab)
}
```

`None` leaves the choice to the nearest ancestor that makes one. Return
`Some(CursorIcon::Default)` to keep an ancestor's cursor out, as `ScrollBar`
does over text. A widget that has captured the pointer is asked wherever the
pointer goes, so answer with the drag's cursor for as long as the drag lasts.
A popover, menu, or other floating surface takes nothing from the widgets
under it.

A widget that acts on a press before its children do, in the capture phase,
implements `Widget::capture_cursor_at` for those points. That choice holds
whatever the children under the pointer choose. `DockWorkspace` uses it for
the resize corner it draws over a floating panel's content.

A widget that hands its `Widget` methods to another widget it owns directly,
rather than through a child pod, forwards both methods too.

`CursorIcon` names the shapes as the CSS `cursor` keywords do, and a platform
shows the nearest shape it has. Touch pointers have no cursor. A host reads
the shape to show from `Runtime::window_cursor_state`.

Python and JavaScript have the same region. `sui.cursor_region(child,
"pointer")` and `sui.cursorRegion(child, "pointer")` take the cursor as its
CSS keyword, and an app driven through `App.start()` reads the keyword of the
cursor to show from `running.cursor()`.

## Relative Mouse Motion and Cursor Grabs

Viewport, camera, and canvas widgets can request host cursor policy directly
from `EventCtx`:

```rust,ignore
match event {
    Event::Pointer(pointer)
        if pointer.kind == PointerEventKind::Down
            && pointer.button == Some(PointerButton::Secondary) =>
    {
        ctx.request_cursor_grab(CursorGrabMode::Locked);
        ctx.request_cursor_visibility(false);
        ctx.set_handled();
    }
    Event::RawMouseMotion(motion) => {
        camera.rotate(motion.delta);
        ctx.request_paint();
        ctx.set_handled();
    }
    Event::Pointer(pointer)
        if pointer.kind == PointerEventKind::Up
            && pointer.button == Some(PointerButton::Secondary) =>
    {
        ctx.request_cursor_grab(CursorGrabMode::None);
        ctx.request_cursor_visibility(true);
        ctx.set_handled();
    }
    _ => {}
}
```

`Locked` is best effort: the desktop host tries a locked cursor, falls back to
`Confined`, and otherwise leaves it ungrabbed. Web uses the browser pointer-lock
request through Winit, so request it synchronously from the activating pointer
callback. `RawMouseMotionEvent::delta` preserves Winit's raw, device-relative
units without DPI normalization and routes to the widget that owns the grab.
Apply an application-defined camera sensitivity rather than treating it as a
layout-space distance. Window focus loss, host suspension, widget removal, and
window removal release the grab and restore cursor visibility; applications
must request it again after focus returns.

Cursor visibility and grabbing are separate requests. Pair them explicitly if
the interaction needs both, and retain Escape or button-release behavior that
lets the user leave a capture intentionally.

## Multiline Submit Behavior

By default, Enter inserts a newline in `TextArea`. Adding `on_submit` changes
plain Enter into a submit action while modified Enter, including Shift+Enter,
continues to insert a line break:

```rust
use sui::prelude::*;

fn message_composer() -> impl Widget {
    TextArea::new("Message")
        .placeholder("Write a message")
        .min_height(96.0)
        .on_submit(|message| {
            if !message.trim().is_empty() {
                // Send through the application's command layer.
            }
        })
}
```

The callback borrows the current text. Clear or replace the field from its
owner after the application accepts the message.

## Read-only, Disabled, and Selectable Content

Call `read_only(true)` when users may focus and copy a value but must not
modify it. Call `enabled(false)`, or bind it with `enabled_when` or
`enabled_from`, when the field is unavailable altogether: a disabled input
ignores input, can't take focus, draws in the theme's disabled colors, and
tells assistive technology it is unavailable. Use a selectable `Label`,
`RichText`, or `TextSurface` when the content is display-oriented rather than a
form field. Read-only state should also remain visible in semantics so
assistive technologies do not advertise unavailable edit actions.

## Password Security Boundary

`PasswordInput` masks graphemes on screen and sets the editable password flag
used by platform accessibility adapters. Its Rust value and change callback
still contain plaintext. The internal semantics snapshot also retains the
actual editable value so the runtime and testing layer can represent the field
consistently; platform adapters are responsible for secure presentation.

Therefore:

- Do not log, serialize, or include password state in ordinary debug output.
- Treat screenshots as visual masking, not proof that memory or automation
  snapshots contain no plaintext.
- Move accepted credentials promptly into the application's secure handling
  path and avoid redundant copies.

## Date and Time Boundary

`DateTimeInput` does not claim a locale, calendar, UTC offset, or timezone. It
is a text-editing convenience with a suggested placeholder. Validate the
string on change or submission and convert it to the domain type chosen by the
application. If the product needs a calendar popover, locale-specific
formatting, or ambiguity handling, compose that UI around the field rather
than relying on implicit parsing.
