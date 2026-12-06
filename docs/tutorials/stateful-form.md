# Build a Stateful Form

This tutorial builds a practical profile form with editable text, a masked
password, a local date/time field, dynamic validation, and a submit callback.
The complete runnable source is
[`crates/sui/examples/stateful_form.rs`](../../crates/sui/examples/stateful_form.rs).

Run the repository example with:

```bash
cargo run -p sinomo-ui --example stateful_form
```

## Bind the edit buffers

The application owns a signal for each domain value. The field owns its caret,
selection, undo history, and IME preedit. A user edit updates the signal before
any `on_change` callback runs.

```rust
use sui::prelude::*;

let name = Signal::new(String::new());
let name_field = TextInput::new("Display name")
    .placeholder("Ada Lovelace")
    .bind_value(name.clone());
```

The first argument is the accessible name. A placeholder provides a visual hint.
`PasswordInput` uses the same binding and masks the text on screen. The example
derives a password length for validation so the status label only receives the
length. `DateTimeInput` binds a string as well. The application owns date parsing
and timezone selection.

## Derive validation and status

Use `select` for a value derived from one signal and `sui::combine` for several.
Bind the results to the button and label. The runtime updates each dependent
widget when the result changes.

```rust,ignore
let password_length = password.select(|text| text.chars().count());
let can_submit = sui::combine(
    (name.clone(), password_length, scheduled_for.clone()),
    |(name, length, schedule)| {
        !name.trim().is_empty() && *length >= 8 && !schedule.trim().is_empty()
    },
);
let save = Button::new("Save profile")
    .enabled_from(can_submit)
    .on_press(move || { submissions.update(|count| *count += 1); });
```

The example binds a second selector to `Label::text_from` for the draft and
submission summaries. Reset uses `sui::batch` to write the initial values to
the signals together. The fields display those values on the next update.

## Lay out the form

`row!` and `column!` accept different widget types and return a `Flex`.
Import the macros by name when using their short spellings.

```rust,ignore
use sui::{column, row};

let form = column![
    name_field,
    password_field,
    schedule_field,
    row![save, reset].gap(8.0),
    status_label,
].gap(12.0);
```

The example places the form inside a padded panel and window. The fields
stretch across the column, as children of a flex do unless told otherwise. Use
`align_items(Alignment::Start)` to leave each field at its own width.

## Apply a theme

The runnable example starts with `DefaultTheme::dark()` and passes that value
to every control and surface. `DefaultTheme` is `Copy`, so this does not require
shared ownership or theme state:

```rust,ignore
let theme = DefaultTheme::dark();
let field = TextInput::new("Name").theme(theme);
let action = Button::primary("Save").theme(theme);
```

Use palette tokens such as `theme.palette.text` and
`theme.palette.text_muted` instead of hard-coded colors. Starting from one of
the built-in themes and changing semantic tokens keeps controls, focus rings,
selection, and surfaces coherent.

For a runtime-switchable theme, use the widgets' `theme_when` readers and
invalidate the affected window after replacing the shared theme value.

## Production checklist

Before adapting the example into a real account or scheduling flow:

- validate and normalize text at the domain boundary;
- store password material only in the component that needs it and never include
  it in diagnostic output;
- parse date/time text explicitly and ask the user for a timezone when an
  instant is required;
- surface validation errors with visible text and accessible descriptions;
- move blocking I/O off the UI thread and wake the UI after results arrive;
- test controls by accessible role and name rather than widget-tree position.

Check both examples whenever tutorial code changes:

```bash
cargo check -p sinomo-ui --example quickstart
cargo check -p sinomo-ui --example stateful_form
```
