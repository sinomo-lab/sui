# Widgets and Layout

[Previous: getting started](getting-started.md) · [API guide](README.md) ·
[Next: overlays and desktop interaction](overlays-and-desktop.md)

SUI widgets are retained Rust values. A window owns one root widget, container
widgets own child `WidgetPod`s, and the runtime revisits that tree for events,
measurement, arrangement, painting, and accessibility semantics.

## Built-in Widget Families

The public facade groups widgets by the job they perform. These are the useful
families to learn rather than an exhaustive symbol inventory.

| Family | Common types | Use for |
| --- | --- | --- |
| Text, documents, and actions | `Label`, `RichText`, `RichDocumentView`, `Button`, `IconButton`, `Link` | Display text or streaming Markdown and invoke commands |
| Boolean and choice controls | `Checkbox`, `Switch`, `RadioGroup`, `SegmentedControl`, `Select` | Small finite choices |
| Text and numeric input | `TextInput`, `PasswordInput`, `DateTimeInput`, `TextArea`, `NumberInput`, `Slider` | Editable values and ranges |
| Basic layout | `Padding`, `Align`, `SizedBox`, `Stack`, `Flex`, `Grid`, `AspectRatio`, `Background` | Size and position ordinary widget trees |
| Viewport and structure | `ScrollView`, `VirtualScrollView`, `SplitView`, `AdaptiveView`, `ConstraintView`, `ResponsiveSidebar`, `MasterDetail`, `SafeArea` | Overflow, panes, and adaptive workspace structure |
| Overlays and shells | `Dialog`, `CommandPalette`, `Popover`, `ContextMenu`, `Tooltip`, `SideSheet`, `BottomSheet` | Managed transient or elevated interface layers |
| Data and navigation | `ListView`, `VirtualList`, `TreeView`, `Table`, `VirtualTable`, `Breadcrumb`, `TabBar`, `Tabs` | Collections and navigation state |
| Creative tools | `Canvas`, `PixelCanvas`, `ColorPicker`, `LayerList`, `BrushPreview` | Editor-style and graphics interfaces |

Constructors generally take the accessible label or name first. Choose names
that remain meaningful to screen-reader users and test locators.

## A Form Layout

Use `sui::row![a, b]` and `sui::column![a, b]` to create horizontal and
vertical `Flex` containers. Both accept heterogeneous children, a trailing
comma, or an empty list. Chain `.gap(...)`, `.wrap(...)`, or any other flex
builder on the result. Import `use sui::{row, column};` for the short spellings.
Explicitly importing `column` disambiguates Rust's built-in source-location macro.

Use `Stack` for a simple sequence along one axis. It measures each child in
order and places a fixed amount of spacing between children.

```rust
use sui::prelude::*;

fn account_form() -> impl Widget {
    Padding::all(
        24.0,
        Stack::vertical()
            .gap(12.0)
            .alignment(Alignment::Stretch)
            .with_child(Label::new("Create account").font_size(22.0))
            .with_child(
                TextInput::new("Display name")
                    .placeholder("Ada Lovelace")
                    .min_width(280.0),
            )
            .with_child(
                PasswordInput::new("Password")
                    .placeholder("At least 12 characters")
                    .min_width(280.0),
            )
            .with_child(
                DateTimeInput::new("Reminder time")
                    .value("2026-08-01 09:30")
                    .min_width(280.0),
            )
            .with_child(Button::primary("Create account")),
    )
}
```

`TextInput` is single-line and owns its editing selection, caret, clipboard,
and IME state. `TextArea` is the multiline editor. `PasswordInput` masks rendering, but its callback and stored
value are the real string; masking is not secret-memory protection. A
`TextInput` can show a value too wide for it shortened with "…" while it
does not have the focus; see
[long values in a narrow field](input-and-editing.md#long-values-in-a-narrow-field).

`DateTimeInput` is deliberately a lightweight string field. Its suggested
format is `YYYY-MM-DD HH:MM`; the application owns parsing, validation,
calendar selection, timezone policy, and conversion to domain types.

## Stack Versus Flex

Use `Stack` when children keep their measured sizes. Use `Flex` when children
must grow, shrink, wrap, or share remaining space.

```rust
use sui::prelude::*;

fn search_bar() -> impl Widget {
    Flex::horizontal()
        .gap(8.0)
        .align_items(Alignment::Center)
        .with_child(Label::new("Search"))
        .with_item(
            TextInput::new("Query").placeholder("Type a query"),
            FlexItem::flex(1.0).min_width(120.0),
        )
        .with_child(Button::primary("Run"))
}
```

`align_items` places children across the flex: up and down in a row, side to
side in a column. Unless it is set, children stretch, as they do in CSS: each
is as deep as its line, and a line is as deep as its deepest child. A flex
that does not wrap is one line as deep as the flex itself. So children fill a
row that a parent or a `SizedBox` has made taller than its content, and in a
row whose height is left free they are all as tall as the tallest of them.
`Alignment::Start`, `Center`, and `End` leave each child at the size it asks
for and place it within the line. `FlexItem::align_self` sets this for one
child.

A wrapping flex aligns children within each of its lines, and `align_content`
places those lines in the flex. Unless it is set, the lines share any depth
the flex has to spare.

A column stretches its children to its own width, and that width is the
widest child's unless the parent sets it. To have a column fill the width it
is offered, let its parent stretch it: a parent `Flex` does by default, and a
`Stack` does with `Alignment::Stretch`.

Frequently used `FlexItem` policies are:

- `FlexItem::new()` for intrinsic sizing with normal shrinking.
- `FlexItem::fill()` to consume remaining room.
- `FlexItem::flex(weight)` to divide remaining room by weight.
- `FlexItem::fixed(points)` for a non-shrinking basis.
- `basis_gap_aware_fraction(fraction)` for fractional wrapped rows that must
  also account for the container gap.
- `min_width`, `max_width`, `min_height`, and `max_height` to bound an item.

Growing and shrinking follow CSS flexbox. Free space goes to the items that
grow, in proportion to their grow factors. A shortfall comes off the items
that shrink, in proportion to their shrink factor times their size. An item
that reaches its minimum or maximum stays there, and the others take up the
difference. Factors smaller than one are not special: they still share out
all of the space.

Items flex from their basis, and `min_*` and `max_*` are limits on where they
end up. Three `FlexItem::flex(1.0)` panes in a row 900 wide are 300 each even
when one of them has `min_width(200.0)`. Give that pane `min_width(400.0)`
and it takes 400, leaving 250 to each of the others.

An item sized by its content, such as `FlexItem::new()`, takes as its basis
the size its content asks for with no limit, as CSS takes the max-content
size: a label's basis is its text on one line, however long. Two labels whose
texts are 1000 and 3000 wide therefore share a row 400 wide as 100 and 300,
each wrapping within its share. Unlike CSS, an item may shrink below what its
content needs; give it a `min_width` or `min_height` to keep it from doing so.
A child that takes all the room it is offered, without a size of its own, has
as its basis the room the flex may take.

A flex whose parent leaves its main size free is as long as its children's
base sizes, with room for what growing items such as `FlexItem::flex(1.0)`
hold. Give it a set size, or stretch it in its parent, to have growing items
take up room beyond that.

For a wrapping card row:

```rust
use sui::prelude::*;

fn cards() -> impl Widget {
    Flex::horizontal()
        .wrap(FlexWrap::Wrap)
        .gap(12.0)
        .with_item(
            Label::new("First card"),
            FlexItem::new()
                .basis_gap_aware_fraction(0.5)
                .min_width(240.0),
        )
        .with_item(
            Label::new("Second card"),
            FlexItem::new()
                .basis_gap_aware_fraction(0.5)
                .min_width(240.0),
        )
}
```

### Aligning Text by Its Baseline

Text of different sizes side by side reads as one line when it sits on one
baseline, not when the boxes around it share an edge. `Alignment::Baseline`
lines up the first baselines of the children of a row, as CSS
`align-items: baseline` does:

```rust
use sui::prelude::*;

fn page_header() -> impl Widget {
    Flex::horizontal()
        .gap(12.0)
        .align_items(Alignment::Baseline)
        .with_child(Label::new("Invoices").font_size(26.0))
        .with_child(Label::new("12 unpaid").font_size(13.0))
        .spacer()
        .with_child(Button::new("New invoice"))
}
```

The children that align by baseline form a group at the top of their line,
each placed so that its first baseline is level with the others'. The line is
as deep as the most any of them reaches above that baseline plus the most any
reaches below it, or as deep as a child that aligns otherwise, whichever is
deeper. `FlexItem::align_self(Alignment::Baseline)` puts one child in the
group, and `align_self` with another alignment takes one out of it. Each
line of a wrapping row aligns its own group.

A child's first baseline is the one it reports through
`Widget::first_baseline`: for `Label`, `Link`, and `RichText` the baseline of
their first line where they paint it, for `Button` that of its label, and for
`TextInput` and `TextArea` that of their text. Wrappers such as `Padding`,
`SizedBox`, `Align`, `Background`, `SemanticRegion`, `CursorRegion`, and
`Tooltip` report their child's baseline where they place it, so a padded
label aligns by its text. A `Stack` reports that of its first child that has
one. A nested `Flex` reports, as in CSS, the baseline its first line's
baseline group shares, or else that of its first child. A child with no
baseline of its own, such as an `IconButton`, an image, or an empty box, is
aligned by its bottom edge.

Only a row aligns by baseline. Down a column, where children are placed side
to side, and in `Stack`, `Align`, and `Grid`, `Alignment::Baseline` places a
child as `Alignment::Start` does.

## Sizing and Containment

- `Padding::{all, horizontal, vertical, new}` adds space around one child.
- `Align` places one child inside the space granted by its parent.
- `SizedBox` supplies an explicit width, height, or both.
- `Background` paints a brush behind one child.
- `SemanticRegion` adds an accessible grouping boundary without changing the
  visual hierarchy.

`Insets` is the layout-value type used by control builder methods such as
`Button::padding`. `Padding` in the prelude is the widget that wraps a child.

`AspectRatio` constrains any retained child, not only an image. `Contain` is
the default; `AspectRatioFit::Cover` fills and clips the available rectangle.

Use `Grid` when rows and columns must share track measurements:

```rust
use sui::prelude::*;

fn workspace_grid(sidebar: impl Widget + 'static, content: impl Widget + 'static) -> impl Widget {
    Grid::new([
        GridTrack::Fixed(240.0),
        GridTrack::MinMax {
            min: 320.0,
            max: GridTrackMax::Fraction(1.0),
        },
    ])
    .rows([GridTrack::Auto, GridTrack::Fraction(1.0)])
    .gap(12.0)
    .with_cell(GridCell::new(0, 0).span(2, 1), sidebar)
    .with_cell(GridCell::new(0, 1), Toolbar::horizontal())
    .with_cell(GridCell::new(1, 1), content)
}
```

`Auto` tracks consume natural child extents, fractional tracks share remaining
finite room, and `MinMax` supplies an explicit floor and automatic, point, or
fractional ceiling. Cells retain normal widget identities and support row and
column spans plus per-axis alignment.

## Scrolling and Large Collections

Wrap content in `ScrollView::vertical`, `horizontal`, or `both` when it can
overflow a bounded viewport:

```rust
use sui::prelude::*;

fn log_view(lines: impl IntoIterator<Item = String>) -> impl Widget {
    let mut content = Stack::vertical().gap(4.0);
    for line in lines {
        content.push(Label::new(line));
    }

    SizedBox::new()
        .height(320.0)
        .child(ScrollView::vertical(Padding::all(12.0, content)).name("Build log"))
}
```

Use `VirtualList` or `VirtualTable` when a collection is large enough that
constructing and laying out every row would be wasteful. `VirtualScrollView`
keeps a static retained child set and virtualizes arrangement, visitation, and
paint, but still measures every child to obtain exact heterogeneous heights.
With `estimated_item_heights` it measures only the children near its viewport
and takes the heights of the others from a closure.
Use an ordinary `ScrollView` for modest content. See
[Virtual collections](virtual-collections.md) for keyed incremental data,
anchoring, follow-end, and retained-row policies.

`ScrollState` can be shared with `ScrollView::state` when application code
needs to inspect or control an offset. Without it, the view retains its own
scroll state. For a `VirtualScrollView`, `scroll_to_item` jumps to a child and
`virtual_item_at`, `first_visible_item`, and `virtual_item_offset` report which
child sits at a content offset, which is enough to build scroll-spy navigation.
To follow the offset as it moves, use `on_offset_change` or
`on_offset_change_with_ctx`. They fire for every source: the wheel, keys, a
touch drag and the fling that coasts after it, a scroll bar, and code. A move
that happens during layout, such as a scroll bar drag or an item jump, is
reported on the next animation frame so the handler still gets an event
context.

Use `content_width` and `content_height` to separate the viewport from the
child's content offer. `ContentExtent::Viewport` enables wrapping at viewport
width, `Natural` allows growth, `AtLeastViewport` fills short viewports,
`AtLeast(points)` establishes an application minimum, and `MinContent` uses
the child's intrinsic minimum. The older `viewport_*_hint` methods remain
compatibility shims.

`ScrollView` and `VirtualScrollView` show interactive overlay scroll bars only
when their content exceeds the viewport. The bars do not consume layout space,
follow the view's static or dynamic theme, and support pointer dragging and
accessibility range actions. Scrollable containers also support direct touch
panning with nested inner-to-outer handoff at a scroll boundary. A quick
release keeps scrolling and slows to a stop; touching the view catches it.

For a traditional gutter, bind a standalone `ScrollBar` to the same
`ScrollState` and disable the built-in overlay:

```rust
let state = ScrollState::new();
let content = ScrollView::vertical(log_rows)
    .state(state.clone())
    .overlay_scroll_bars(false);
let gutter = ScrollBar::vertical(state);
```

### A Trail That Fits Its Width

A `Breadcrumb` asks for the width of all its items. In less room it starts
scrolled to its end, and the wheel or a drag brings earlier items back. With
`BreadcrumbOverflow::CollapseStart` it shows whole items only: the items at
the start that do not fit give way to one "…", which opens the nearest of
them.

```rust
use sui::prelude::*;

fn folder_trail(folders: Vec<String>, open: impl Fn(usize) + 'static) -> impl Widget {
    let current = folders.len().saturating_sub(1);
    Breadcrumb::new("Path")
        .items(folders.into_iter().map(BreadcrumbItem::new))
        .current(current)
        .overflow(BreadcrumbOverflow::CollapseStart)
        .on_activate(move |index, _label| open(index))
}
```

`current` and `on_activate` count the items given to the widget, whichever
of them are shown, and assistive technology gets the whole label of the
current item. Where "…" and the last item do not fit together, the last label
is shortened with a "…" of its own. A collapsed trail does not scroll, so the
items before the one "…" stands for come back only when the trail changes, as
it does when activating an item opens that folder. Keep the default for a
trail whose items stay the same.

## Responsive Structure

Most responsive changes only need `Flex` wrapping and item minimums. When the
presentation really changes at a breakpoint, use `AdaptiveView`. It derives
its class from its own incoming width constraints rather than global window
size, and retains all three variant subtrees while only visiting the active
one:

```rust
use sui::prelude::*;

fn adaptive_actions() -> impl Widget {
    AdaptiveView::new(
        Stack::vertical()
            .gap(8.0)
            .with_child(Button::primary("Save"))
            .with_child(Button::new("Cancel")),
        Flex::horizontal()
            .gap(8.0)
            .with_child(Button::primary("Save"))
            .with_child(Button::new("Cancel")),
        Flex::horizontal()
            .gap(12.0)
            .with_child(Button::primary("Save changes"))
            .with_child(Button::new("Cancel")),
    )
    .breakpoints(AdaptiveBreakpoints::new(520.0, 900.0))
}
```

For more specific local policies, use `ConstraintView`. Its ordered,
declarative queries can combine minimum and maximum width or height, aspect
ratio, and portrait/landscape orientation. The first match wins; the fallback
and every query branch stay retained:

```rust
let responsive = ConstraintView::new(compact)
    .when(
        ConstraintQuery::new()
            .min_width(720.0)
            .orientation(ConstraintOrientation::Landscape),
        wide,
    )
    .when(ConstraintQuery::new().min_height(600.0), tall);
```

Queries inspect incoming constraints, so a component embedded in a split pane
adapts to the pane rather than the outer window.

Each adaptive variant has a stable widget identity and focus scope. Returning
to a variant restores its last focused descendant, with first-focusable
fallback. A variant's state is retained, but the three variants are still
distinct trees. Do not copy one stateful editor into every variant when the
same logical pane should survive every presentation.

For common workspace structures, prefer the policy widgets that retain one
copy of each logical pane:

- `ResponsiveSidebar` keeps sidebar and content pods stable. Compact width
  turns the sidebar into a dismissible overlay; wider widths use a rail or
  inline pane. `ResponsiveSidebarState` controls overlay visibility and
  collapse, while `SplitState` supplies the persisted inline width.
- `MasterDetail` keeps master and detail pods stable. Compact width shows the
  route selected by `MasterDetailState`; wider widths show both. Escape moves
  from detail back to master in compact mode.
- `FocusScope` and `FocusScopeState` are available for custom adaptive
  containers that need the same last-focused-or-first-focusable restoration.
  `FocusScopeState::last_focused` is also the editor a toolbar should act on;
  `last_focused_observable` follows it.

`RebuildOnConstraints` remains available for genuinely disposable structure.
It replaces its child subtree and therefore resets local editor, focus,
selection, and animation state.

## Toolbars, Safe Areas, and Layout Motion

`Toolbar::wrapping()` flows retained actions onto additional rows or columns.
`cross_gap` controls the gap between lines; logical child order and keyboard
navigation do not change when wrapping changes.

`SafeArea` consumes `DpiInfo::safe_area` on selected `SafeAreaEdges`. Platform
or embedding adapters update it with `WindowEvent::SafeAreaChanged`; the
runtime invalidates layout without rebuilding. Use `minimum` when an edge also
needs application-defined padding:

```rust
let mobile_shell = SafeArea::new(content)
    .edges(SafeAreaEdges::TOP.union(SafeAreaEdges::HORIZONTAL))
    .minimum(SafeAreaInsets::new(12.0, 8.0, 12.0, 0.0));
```

Wrap a stable child in `LayoutTransition` when a retained layout policy moves
it between origins. Arrangement immediately settles at the destination while
the compositor animates translation from the previous visual origin:

```rust
let inspector = LayoutTransition::new(inspector)
    .duration(0.20)
    .easing(Easing::EaseOut);
```

Transition continuity follows the `WidgetPod` identity. When a keyed parent
reconciles around it, focus, selection, editor state, and scroll position stay
with the same child. Size changes currently snap; only origin movement is
animated because it can use transform-only invalidation without re-painting.

### Content That Comes and Goes

`Presence` shows or hides one child and animates it in and out. By default it
fades and grows from 96%; `PresenceTransition` sets the opacity, scale, and
offset content enters from and leaves to, and the enter and exit specs. With
`collapse`, the space the child takes grows and shrinks too, so the content
around it moves smoothly instead of jumping:

```rust
let shown = Signal::named("details shown", false);
let details = Presence::new(details)
    .shown_from(shown.clone())
    .collapse(Axis::Vertical);
```

A hidden child takes no space and stays retained, so it keeps its state for
the next time it shows. `appear()` animates the child in when it is first laid
out.

`KeyedStack` keeps a row or column in step with a list of keyed items. Each
item's widget is built once and kept while its key stays in the list; new
items enter one after another, removed items leave while the gap they leave
closes, and reordered items glide to their new places:

```rust
let tasks = Signal::named("tasks", vec![(1, "Draft".to_string())]);
let list = KeyedStack::vertical(
    tasks.clone(),
    |(id, _)| *id,
    |_, task| Label::new(task.get().1).text_when(move || task.get().1),
)
.gap(6.0);
```

`stagger`, `move_spec`, and `transition` tune the motion. Content that is
leaving is inert from the moment it starts to leave: it stays on screen until
its exit ends, but takes no clicks or focus and is gone from the accessibility
tree. Under reduced motion content only fades; space opens at once on entry
and closes after an exit.

## Split Pane State and Persistence

`SplitView` accepts either fractional or pixel sizing through `SplitExtent`.
Share a `SplitState` when application controls need to collapse a pane, update
its size, or persist it:

```rust
use sui::prelude::*;

let split = SplitState::pixels(320.0);
let layout = SplitView::horizontal(sidebar, content)
    .state(split.clone())
    .min_first(220.0)
    .min_second(360.0);

split.collapse(SplitPaneSide::First);
split.expand();

// Store this plain value in the application's settings format.
let persisted: SplitStateSnapshot = split.snapshot();
split.apply_snapshot(persisted);
```

SUI deliberately does not choose a settings store or serialization format.
The snapshot is the persistence boundary. Pointer dragging preserves the
state's authored unit: a pixel split remains pixel-sized and a fractional
split remains proportional.

## Drawers and Bottom Sheets

`SideSheet` anchors to the left or right edge.
`BottomSheet` uses the same modal scrim, actions, dismissal, entrance motion,
dialog semantics, and focus-return contract while exposing height rather than
width. Use `SheetState` to let sibling controls present either sheet without
rebuilding it:

```rust
use sui::prelude::*;

let sheet = SheetState::default();
let open_sheet = sheet.clone();

let open = Button::new("Filters").on_press(move || {
    open_sheet.show();
});
let panel = BottomSheet::new("Filters", filter_form)
    .state(sheet)
    .height(360.0);
```

When a state-backed sheet is dismissed by Escape or its scrim, it hides itself
and invokes `on_dismiss`. Focus returns to the widget that owned focus before
the sheet opened when that widget is still present.

## Dock Workspaces

`DockWorkspace` is a retained editor shell for tab groups, nested splits, and
floating panels inside one SUI window. Panel IDs are application-defined and
stable, while the registered widget instance remains owned by the workspace as
the panel is docked, hidden, shown, or floated. This preserves widget-local
state across layout changes.

```rust
use sui::prelude::*;

const SCENE: DockPanelId = DockPanelId::new(1);
const VIEWPORT: DockPanelId = DockPanelId::new(2);

let state = DockWorkspaceState::new(DockWorkspaceSnapshot::new(DockNode::split(
    Axis::Horizontal,
    0.25,
    DockNode::tabs([SCENE], SCENE),
    DockNode::tabs([VIEWPORT], VIEWPORT),
)))?;

let workspace = DockWorkspace::new(state.clone())
    .with_panel(SCENE, "Scene", scene_tree)
    .with_panel(VIEWPORT, "Viewport", viewport);

// Commands can be issued by menus, shortcuts, or other retained widgets.
state.float_panel(SCENE, Rect::new(80.0, 64.0, 360.0, 480.0))?;
state.dock(SCENE, VIEWPORT, DockZone::Left)?;
```

Dragging a tab reveals edge and center drop zones; dropping outside a dock
target creates a same-window floating group. Dragging a tab along a group's
header shows an insertion line and reorders the group, or inserts the tab at
that position when it comes from another group; `DockWorkspaceState::dock_tab`
does the same from code. Splitters and floating bounds are also
pointer-adjustable.

Register a panel with a title, or with `DockPanelOptions` to give its tab an
icon, a close button, an unsaved-changes marker, or a minimum content size.
Splits keep every docked group at least as large as its panels' minimum sizes
while the workspace has room, and shrink the minimums in proportion when it
does not. A floating group is likewise kept at least as large as the largest
minimum among its tabs, when it is laid out and while it is resized, unless
the workspace itself is smaller.

A floating group's bounds are relative to the workspace's top-left corner, so
a saved layout holds wherever the workspace sits in its window.

```rust
let workspace = DockWorkspace::new(state.clone())
    .with_panel(SCENE, "Scene", scene_tree)
    .with_panel(
        VIEWPORT,
        DockPanelOptions::new("Viewport")
            .icon(IconGlyph::Monitor)
            .closable(true)
            .min_size(Size::new(320.0, 240.0)),
        viewport,
    )
    .on_close_request(move |panel| {
        if documents.has_unsaved_changes(panel) {
            documents.confirm_close(panel);
            DockCloseAction::Keep
        } else {
            DockCloseAction::Remove
        }
    });
```

A press on a tab's close button asks `on_close_request` what to do: `Hide`
keeps the panel widget so `DockWorkspaceState::show` can bring it back,
`Remove` drops it, and `Keep` leaves it open. Without a handler the panel is
hidden.

Panels can also come and go while the workspace is mounted. The state stays
`Send + Sync` and holds no widgets: it queues the change, and the workspace,
which owns the panel widgets, applies it on its next layout pass and asks its
`panel_builder` for the new panel's widget:

```rust
let workspace = DockWorkspace::new(state.clone())
    .with_panel(VIEWPORT, "Viewport", viewport)
    .panel_builder(move |panel| documents.build_view(panel));

state.add_panel(
    LOG,
    DockPanelOptions::new("Log").closable(true),
    DockPlacement::Beside { target: VIEWPORT, zone: DockZone::Bottom },
)?;
state.update_panel(VIEWPORT, |options| options.dirty = true)?;
state.remove_panel(LOG)?;
```

`remove_panel` discards the panel's widget-local state and frees its ID.
Without a builder, an added panel has a tab and empty content.

Use `DockWorkspaceState::snapshot` as the persistence boundary.
`DockWorkspaceState::apply_snapshot` validates the split/tab graph, but state
does not own the panel widget registry. After registering panels, prefer
`DockWorkspace::apply_snapshot` for restored settings so both graph structure
and referenced panel IDs are validated. If state was restored first, call
`validate_registered_panels` before mounting the workspace. When a saved
layout may name panels that no longer exist, such as closed documents or
removed extensions, call `DockWorkspaceSnapshot::retain_panels` first to drop
them and collapse the groups they leave empty.

SUI does not prescribe a settings store. With the `serde` feature,
`DockWorkspaceSnapshot` implements `Serialize` and `Deserialize`;
deserializing validates the layout, so a malformed file is a deserialization
error. Without the feature, map the snapshot's public fields into the
application's own format.

An application that keeps several named layouts shows one at a time by
applying its snapshot. `DockWorkspace::lone_tab_header(false)` gives a layout
of one docked panel the whole workspace without a tab header, for when a tab
outside the workspace already names it; the header returns with a second
panel. `DockWorkspaceState::observe_snapshot` reports each rearrangement, so
the application can store the layout that is on screen.

Dragging a tab is an ordinary drag (see
[Drag and Drop](overlays-and-desktop.md#drag-and-drop)). Its payload is
`DockPanelId::drag_payload()`, and the workspace docks any drag with that
payload dropped on it. Give the workspace a `DragDropScope` it shares with
other widgets and panels travel between them:

```rust
let scope = DragDropScope::new();
let workspace = DockWorkspace::new(state.clone())
    .drag_scope(scope.clone())
    .with_panel(SCENE, "Scene", scene)
    .with_panel(LOG, "Log", log);

// A row in a list of panels that are not shown: dragging it into the
// workspace docks the panel where it is dropped.
let log_row = Draggable::new(Label::new("Log"))
    .scope(scope.clone())
    .payload(|| LOG.drag_payload());

// A tab for another saved layout: a panel held over it brings that layout
// forward, and the drag carries on into it.
let layout_tab = DropTarget::new(Label::new("Review"))
    .scope(scope)
    .accept(|drag| match DockPanelId::from_drag_payload(&drag.payload) {
        Some(_) => DropEffect::Move,
        None => DropEffect::None,
    })
    .on_hover_dwell(0.4, move |_, _| {
        let _ = state.apply_snapshot(review_layout());
    });
```

A panel dragged in must be registered; it may be hidden. A tab dropped on
another widget's `DropTarget` leaves the workspace's layout as it was: the
target decides what the drop means. A tab released where nothing takes it
floats, and Escape leaves it where it was. `on_tab_drag_start` and
`on_tab_drag_end` report the workspace's own tab drags.

The workspace draws the dragged tab under the pointer while a panel is over
it. If a `DragDropHost` in the same scope already draws a preview, turn that
off with `drag_preview(false)`.

Floating panels are overlays in the current SUI window. Native operating-system
tear-off windows are not part of `DockWorkspace`. `FloatingWorkspace` remains
available for simpler independent overlays that do not need dock/reparent
behavior.

A transparent `FloatingWorkspace` floats its views over other content, such as
a settings panel over a document: it paints no background, and points outside
every view reach what is behind it. A closable view has a close button in its
title bar and closes on Escape; closing hides it, and
`FloatingWorkspaceState::set_view_visible` shows it again:

```rust
use sui::prelude::*;

let state = FloatingWorkspaceState::new();
let settings = state.add_view(
    FloatingViewConfig::new("Settings", Rect::new(420.0, 72.0, 460.0, 620.0))
        .visible(false)
        .closable(true),
);
let overlay = FloatingWorkspace::new(state.clone())
    .transparent(true)
    .with_registered_view(settings, settings_panel);

// Later, from a menu command:
state.set_view_visible(settings, true);
state.bring_to_front(settings);
```

A view fits its content to its size. Content taller than the view, like a long
form, scrolls itself in a `ScrollView`.

## Zoomable Canvas Widgets

`Canvas` can retain an ordinary SUI widget subtree in world coordinates. The
default behavior uniformly scales the entire subtree—including text, images,
icons, nested layouts, input geometry, and semantics—without remeasuring it:

```rust
use sui::prelude::*;

let canvas = Canvas::new("Editor")
    .child(
        Stack::vertical()
            .with_child(Label::new("World-space title"))
            .with_child(Image::new(preview_image)),
    )
    .content_bounds(Rect::new(-160.0, -90.0, 320.0, 180.0));
```

Use `Canvas::widget` to mix independently positioned widgets. Uniform zoom is
the default; `widget_with_zoom` and `content_zoom` accept
`CanvasZoomBehavior::ScreenSpace` or a custom transform resolver. Screen-space
content follows its world anchor while keeping a constant visual size. Canvas
wheel and two-touch pinch gestures update the same viewport transform, and
hosted widgets receive inverse-mapped pointer coordinates.

Uniform zoom invalidates arrangement, paint, hit testing, and semantics but
keeps widget measurement cached. Consecutive uniformly zoomed Canvas children
share one transformed paint context; screen-space and custom policies split the
sequence into separate transform runs without changing child identity or event
mapping. Transform-only invalidations also preserve clean child arrangement and
refresh the runtime hit-test graph from the updated presentation state.
Custom canvas-like containers can use `PaintCtx::with_transform` for shared
painting and `EventCtx::request_transform` when layout bounds and child
structure remain stable. Use the ignored runtime transform benchmark listed in
the node-graph performance diagnostics when changing transformed subtree
traversal or scene composition.

Runtime hit-test graph rebuilds retain their backing allocations and recycle
child buffers. Identical presentation transforms share one inverse calculation
per rebuild, which is especially useful for Canvas children under a uniform
viewport transform.

Canvas-like containers can retain stable world drawing with
`PaintCtx::push_retained_scene_layer`. The layer owner remains a normal visited
widget and therefore participates in runtime ordering and diagnostics, while
its scene is shared across frames. The WGPU compositor normalizes layer packets
into local coordinates and applies the full inherited affine transform during
composition, so zoom and pan do not rebuild unchanged layer content.
`PaintCtx::with_retained_scene_layer` provides the callback form for normal
widget painting: child resources, invalidations, paint bounds, and IME geometry
are merged back while identical scene output retains the packet. Widget pods
store their local presentation transform and recompute absolute transforms from
the current parent, avoiding cumulative floating-point drift during long zoom
animations.

### Picking objects on a canvas

A Rust editor can draw many objects in one widget. Keep each `CanvasPath` in
the object's own coordinates. Draw its original `path()` and reuse its sampled
outline for stroke hits, marquee intersections and distance-based animation.
`CanvasPath::new` uses 48 segments per curve. Choose a different precision
with `with_curve_steps` when the zoom range calls for it.

```rust
use sui::prelude::*;

let mut builder = Path::builder();
builder.move_to(Point::ZERO).quad_to(Point::new(50., 80.), Point::new(100., 0.));
let curve = CanvasPath::new(builder.build());
let stroke = curve.stroke_region(4.);
let mut index = CanvasSpatialIndex::new(128.);
let id = index.insert(stroke.bounds(), "wire");

let canvas = Rect::new(20., 40., 800., 600.);
let surface = CanvasSurface::new(CanvasViewport::new().zoom(2.).rotation(0.3));
let placement = surface.placement(canvas, curve.bounds());
let pointer = placement.local_to_screen(Point::new(50., 40.));
let mut picked = None;
index.visit_point(surface.screen_to_world(canvas, pointer), |candidate, label| {
    if candidate == id && placement.hit_test(&stroke, pointer) {
        picked = Some(*label);
    }
});
assert_eq!(picked, Some("wire"));
```

Use one coordinate space per `CanvasSpatialIndex`. In this example the
curve's local coordinates are also world coordinates. Pan and zoom leave
the index untouched. For an independently moved or rotated object, index
its world-space bounding box and update it with `set_bounds`. Supply the
composed transform to `CanvasPlacement::new`. Use `placement.transform()`
when drawing, `screen_bounds()` for accessibility, and `screen_to_local()`
for captured drags. A singular placement has no inverse.

`visit_point` includes the boundary. `visit_rect` requires positive overlap.
Both visit each candidate once in unspecified order. Apply the editor's
paint order when multiple shapes match. Removing an item or calling `clear`
invalidates its `CanvasItemId`. Inflate narrow stroke bounds to include any
hit padding. For a constant screen-space tolerance under uniform zoom,
divide the tolerance by the zoom when testing in world coordinates.

`CanvasResizeHandle::CORNERS` names the four corner grips. Use
`placement.handle_point(handle)` or `placement.resize_handles()` to project
the centers, then paint and hit-test the grips in logical screen points
to keep their size stable during zoom.

## Layout Contract for Custom Widgets

The runtime uses two explicit phases:

1. `Widget::measure` receives `Constraints { min, max }` and returns a size
   clamped to that range.
2. `Widget::arrange` receives the final rectangle and positions retained
   children within it.

Painting must use the arranged bounds; it must not silently choose a different
layout. The built-in containers already honor this contract, so implement
custom layout only when the existing compositions cannot express it. See
[Custom widgets](custom-widgets.md) for the complete lifecycle.
