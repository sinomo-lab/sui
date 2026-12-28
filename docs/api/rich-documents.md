# Rich Documents

[Previous: virtual collections](virtual-collections.md) ·
[API guide](README.md) ·
[Next: input and text editing](input-and-editing.md)

Use `RichDocumentModel` and `RichDocumentView` for Markdown, streamed
transcripts, read-only reports, and mixed text/structured results. The API is a
general document layer: it does not define chat messages, roles, agents, tool
schemas, or application persistence.

```rust,no_run
use sui::prelude::*;

let document = RichDocumentModel::from_markdown(
    "# Run report\n\nWaiting for output…",
);
let view_state = RichDocumentViewState::new();

let view = RichDocumentView::new(document.clone())
    .state(view_state.clone())
    .on_link(|destination| {
        // Route through the application's URL policy.
        println!("open {destination}");
    });

// A streaming producer can retain its clone and append fragments later.
document.append_markdown("\n\n```text\nready\n```");
# let _ = view;
```

The model is an `Observable<u64>`. `RichDocumentView` observes a structural
selector plus the signal for each realized block, keeps one keyed `WidgetPod`
per `RichBlockId`, and invalidates only changed blocks when the key sequence is
stable. A streaming append reparses the final mutable Markdown block while
retaining the completed prefix. This preserves widget identity, persistent
text-layout handles, structured-block expansion, and selection anchors across
normal append-only updates.

A built-in block also keeps its text layout from one measure to the next. A
block that is measured again, because a widget above it asked for a layout, a
container probed its size or the selection changed, asks the text system for
nothing while all of the following are as they were: the block's content, the
width it is set in, the view's style and theme, the registered fonts, and for
an extension block whether it is unfolded. A change of the window's scale
factor lays the blocks out again as well. Code is laid out without a width,
so a code block keeps its layout at any width. A table lays all of its cells
out again when the fonts or the scale factor change. A block renderer of your
own is your widget and decides this for itself; see
[Measurement and Arrangement](custom-widgets.md#measurement-and-arrangement).

The text layouts of a long document are more than the text system's layout
cache keeps alive on its own. The cache still finds those that blocks hold,
while their keys fit in a limit of 4 MiB. An application that shows very long
documents can raise that limit with `App::text_layout_cache_limits`; see
[the layout cache](../text-system.md).

## Model and streaming contract

`RichDocumentModel` supports three update paths:

- `set_markdown` replaces the Markdown source, reconciles block IDs by source
  origin and block kind, and places existing structured blocks after the new
  Markdown segment.
- `append_markdown` appends a streaming fragment, reparsing only the previous
  tail block and the new fragment. `last_update` reports the reparsed byte
  range, reused prefix length, changed IDs, and whether the edit was
  append-only. If a structured block is currently last, the fragment begins a
  new independent Markdown segment after it; subsequent fragments continue
  that segment. This preserves Markdown → result → Markdown ordering.
- `append_attachment`, `append_extension`, and `update_structured` manage
  application-provided blocks after the Markdown portion of the document.

The built-in parser preserves paragraphs, headings, block quotes, ordered and
unordered lists with their nesting, task-list state, tables, fenced code
blocks, thematic breaks, links, inline code, emphasis, strong text,
strikethrough, and images. Source ranges are UTF-8 byte ranges into the
Markdown string. Struck text is drawn with a line through it.

A list and the lists nested in its items are one block. Each `RichListItem`
carries its `depth` and, in an ordered list, its `number`. A block that
interrupts a list, such as code inside an item, ends that list block; the
items after it form a new one that continues the numbering.

`snapshot` is a read-only diagnostic/export view. Its block vector is the
authoritative mixed-content order; its Markdown string concatenates the
Markdown segments. Do not mutate a snapshot and expect the view to update;
write through the model methods.

## Selection and actions

`RichDocumentView` coordinates character selection across block boundaries.
Dragging from a heading through paragraphs, lists, or code produces one ordered
selection. `Control/Command+A`, `Control/Command+C`, `TextCommand::SelectAll`,
and `TextCommand::Copy` operate on the whole document. The selected plain text
is also available from `RichDocumentViewState::selected_text`.

A list draws its bullets, numbers, and checkboxes in a column beside the item
text, so the lines an item wraps to start under its first line and the items
of a numbered list line up. A nested item moves in by one such column for
each level, and its bullet tells the level. The markers are not part of the
selectable text.
A selection that spans list items copies each item it enters at its start
with that item's marker; a selection inside one item copies only its text.

Links and images are inert until the application supplies `on_link` or
`on_image`; SUI never opens an external URL by itself. Both pointer activation
and accessibility activation use the same callbacks. To open a link in the
browser, call `ctx.open_url(destination)` from `on_link_with_ctx`; see
[Opening links](overlays-and-desktop.md#opening-links) for the URL policy.

Markdown image sources are strings rather than network requests. Use
`image_resolver` to map a `RichInlineImage` to an `ImageHandle` already
registered with the SUI runtime:

```rust,no_run
# use sui::prelude::*;
# let document = RichDocumentModel::new();
# let cached_image: Option<ImageHandle> = None;
let view = RichDocumentView::new(document).image_resolver(move |image| {
    (image.source == "asset:plot").then_some(cached_image).flatten()
});
# let _ = view;
```

Until resolution succeeds, the renderer displays the image's alt text and
retains image semantics and activation. Attachments similarly carry portable
metadata; `on_attachment` lets the application present, save, preview, or
otherwise act on them.

## Typography and spacing

A view sets its document in a `RichDocumentStyle`: the text of paragraphs,
headings, quotes, code, and list markers, what strong, emphasized, linked, and
inline-code spans change of the text around them, and the space between
blocks and inside tables. The view makes the style from its theme whenever it
lays the document out, so the style follows a theme that changes.

Two presets cover the common cases:

- `RichDocumentStyle::article` is for a document read on its own, such as a
  report or a help page. Headings climb the theme's type ramp to `text._3xl`.
  A view that is given no style uses it.
- `RichDocumentStyle::compact` is for a document set among other things, such
  as a chat message or a note in a side panel. Headings stay near the size of
  the text they head and get space above instead.

```rust,no_run
# use sui::prelude::*;
# let document = RichDocumentModel::new();
let message = RichDocumentView::new(document).style(RichDocumentStyle::compact);
# let _ = message;
```

To change part of a preset, pass a closure that starts from it:

```rust,no_run
# use sui::prelude::*;
# let document = RichDocumentModel::new();
let view = RichDocumentView::new(document).style(|theme| {
    let mut style = RichDocumentStyle::article(theme);
    style.block_gap = 12.0;
    style.headings[0].space_above = 16.0;
    // Links keep the weight of the text around them.
    style.link.weight = None;
    style
});
# let _ = view;
```

A heading's `space_above` is added to `block_gap` above it; the first block of
a document has none. A `RichSpanStyle` names only what a span changes: its
color, weight, slant, or font. Strong text in a heading therefore keeps the
heading's size.

Surfaces, rules, the selection, and syntax colors are not part of the style.
The view takes those from its theme. A block renderer receives the document's
style as `context.style`, so a custom block can set its text to match the
blocks around it.

### Python and JavaScript

The bindings set a document's style with the `style` option of the view: the
name of a preset, or a style that names a preset (`article` unless given) and
the parts of it that differ. A part that is left out stays as the preset makes
it from the view's theme, so it follows a theme that changes.

```python
message = sui.rich_document_view(document, style="compact")

report = sui.rich_document_view(
    document,
    style=sui.RichDocumentStyle(
        "article",
        block_gap=12,
        body=sui.RichTextStyle(font_size=15, line_height=22),
        headings=[sui.RichHeadingStyle(font_size=26, space_above=16)],
        code=sui.RichTextStyle(font=mono_font),
        link=sui.RichSpanStyle(color="accent", weight=400),
    ),
)
```

```javascript
const message = sui.richDocumentView(document, { style: "compact" });

const report = sui.richDocumentView(document, {
  style: {
    preset: "article",
    blockGap: 12,
    body: { fontSize: 15, lineHeight: 22 },
    headings: [{ fontSize: 26, spaceAbove: 16 }],
    code: { font: monoFont },
    link: { color: "accent", weight: 400 },
  },
});
```

The style has the fields of `RichDocumentStyle`, in snake case in Python and
lower camel case in JavaScript:

- `body`, `quote`, `code`, and `list_marker` take a `RichTextStyle`: `color`,
  `font_size`, `line_height`, `font` (a registered `FontHandle`), `weight`
  (100 to 900), and `style` (`normal`, `italic`, or `oblique`). A body font
  is also the font of headings, quotes, and list markers, and a body size and
  line height are those of quotes and list markers, as in the presets; their
  own settings come first.
- `headings` lists `RichHeadingStyle`s from the first level down: the text
  settings and `space_above`. A `None` or `null` entry, and every level past
  the list, keeps the preset's heading.
- `strong`, `emphasis`, `link`, `inline_code`, and `table_header` take a
  `RichSpanStyle`: `color`, `weight`, and `style`.
- `block_gap`, `table_column_gap`, and `table_row_inset` are numbers.

A color is a `Color`, or the name of a theme color as `Theme.color` takes it,
such as `"accent"`, `"text-secondary"`, or `"success"`. A named color is looked
up in the view's theme each time the document is laid out. Sizes must be
positive and spaces not negative; an unknown preset, color name, or a seventh
heading level is an error when the style is made. In Python, `RichTextStyle`,
`RichHeadingStyle`, and `RichSpanStyle` take keyword arguments only. In
JavaScript, a style is a plain object; `index.d.ts` declares its shape as
`RichDocumentStyle`.

## Tables

A Markdown table is one block, a `RichTable` of header cells, rows, and column
alignments. The view lays it out in columns of body text. Each cell is set to
the side of its column that the column's alignment names. The header row is
heavier and sits above a rule, and a fainter rule parts each row under it from
the next.

A column is as wide as its widest cell while the table fits the view. When it
does not fit, the wide columns narrow and their cells wrap, and a row is as
deep as its deepest cell. Columns stop narrowing at a width that still reads:
a table with more columns than fit that way is wider than the view and scrolls
sideways the way a code block does.

A selection runs through the cells in reading order. It copies them a tab
apart with a line for each row, which pastes into a spreadsheet as the table
it was. Links, images, and struck text work in a cell as they do in a
paragraph.

## Code blocks and highlighting

The default code renderer provides a language header, a pointer- and
accessibility-invokable copy action, horizontal clipping and scrolling, and a
lightweight `BasicSyntaxHighlighter`. Horizontal wheel deltas scroll directly;
Shift plus a vertical wheel delta provides the desktop fallback. On touch
screens, a drag that starts on an overflowing code block and moves mostly
sideways pans its code; other touch drags select text as before, or scroll an
enclosing `ScrollView` when they start outside the text. Selection and
pointer hits follow the scrolled code.

The block ends on its last line of code: the line break before the closing
fence is not shown as an empty line. The copy action copies the code as
written, with that line break.

The copy control in the header answers the pointer like a quiet button. It
copies when a press is let go of over it, and reads "Copied" for a moment
afterwards; its accessible description says the same.

Replace highlighting without replacing the code renderer:

```rust,no_run
# use sui::prelude::*;
# let document = RichDocumentModel::new();
let view = RichDocumentView::new(document).syntax_highlighter(
    |_language: Option<&str>, source: &str| {
        // Return non-overlapping UTF-8 byte ranges from a parser, LSP, syntect,
        // tree-sitter, or another application-owned service.
        if source.starts_with("fn") {
            vec![RichSyntaxSpan {
                range: 0..2,
                kind: RichSyntaxTokenKind::Keyword,
            }]
        } else {
            Vec::new()
        }
    },
);
# let _ = view;
```

The highlighter is synchronous and should return cached or inexpensive data.
Run expensive parsing outside the widget lifecycle and expose its current
result through a lightweight implementation.

A code block calls the highlighter when it lays its code out: for new code or
another language, and when the style, the theme, the scale factor or the
fonts change. It does not call it each time the block is measured. If the
same code can be highlighted differently later, for example once a grammar
has loaded, implement `RichSyntaxHighlighter::revision` and ask for a measure
of the view when it changes. The view calls the highlighter again for every
code block whose revision is no longer the one it was highlighted under.
Return a stored number so that reading it on every measure is cheap.
Replacing the highlighter through `syntax_highlighter` also refreshes
existing code blocks on the next measure, even if the two highlighters
report the same revision.

```rust,no_run
# use sui::prelude::*;
# use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
struct Grammars {
    /// Counts the grammars that have finished loading.
    loaded: Arc<AtomicU64>,
}

impl RichSyntaxHighlighter for Grammars {
    fn highlight(&self, _language: Option<&str>, _source: &str) -> Vec<RichSyntaxSpan> {
        // What the grammars loaded so far tell apart.
        Vec::new()
    }

    fn revision(&self) -> u64 {
        self.loaded.load(Ordering::Relaxed)
    }
}
```

A closure is a highlighter of revision `0`: one that always gives the same
answer for the same code.

## Structured and extensible blocks

`RichExtensionBlock` is the fallback representation for tool calls, diffs,
logs, operation results, and similar structured regions. It carries a renderer
key, title, summary, body, status, metadata, and initial expansion policy. The
default renderer exposes it as an expandable status region.

```rust,no_run
# use sui::prelude::*;
# let document = RichDocumentModel::new();
let mut call = RichExtensionBlock::new("tool-call", "Search files");
call.status = RichDocumentStatus::Running;
call.summary = Some("Searching workspace".into());
let id = document.append_extension(call);

let mut completed = RichExtensionBlock::new("tool-call", "Search files");
completed.status = RichDocumentStatus::Success;
completed.summary = Some("3 matches".into());
completed.body = "src/lib.rs\nsrc/state.rs\ntests/state.rs".into();
document.update_structured(id, RichDocumentBlockKind::Extension(completed));
```

Register a specialized retained widget when the fallback is insufficient:

```rust,no_run
# use sui::prelude::*;
# struct ToolCallBlock;
# impl ToolCallBlock {
#   fn new(_block: Signal<RichDocumentBlock>, _state: RichDocumentViewState) -> Self { Self }
# }
# impl Widget for ToolCallBlock {}
let renderers = RichDocumentRendererRegistry::new();
renderers.register("extension:tool-call", |context| {
    ToolCallBlock::new(context.block, context.state)
});

# let document = RichDocumentModel::new();
let view = RichDocumentView::new(document).renderer_registry(renderers);
# let _ = view;
```

The registry closure runs when a block identity first appears or its renderer
key changes. Payload changes update `context.block` without replacing the
widget. A custom renderer should call `ctx.observe(&block)` from `measure` (or
the corresponding `observe_with` method) to declare its invalidation needs.
Keep editor or disclosure state in the retained widget or the supplied
`RichDocumentViewState`, not in the renderer closure.

## Accessibility

The view emits a document root and semantic nodes for paragraphs, headings,
lists and list items, code, links, images, attachments, and status regions.
Task items expose checked state; running and pending extension blocks expose
busy state; expandable blocks expose Expand/Collapse; code exposes Copy.

These roles are mapped on desktop, web, and TUI surfaces. Custom renderers own
the semantics of their replacement widget and should keep the extension title,
status, actions, and expanded state discoverable.
