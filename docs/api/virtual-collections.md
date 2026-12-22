# Virtual Collections

[Previous: overlays and desktop interaction](overlays-and-desktop.md) ·
[API guide](README.md) ·
[Next: rich documents](rich-documents.md)

SUI has two complementary virtualization paths:

- `VirtualScrollView` owns a static set of retained child widgets. It measures
  all of them so heterogeneous heights are exact, but arranges, visits, and
  paints only the visible and overscanned range. With
  `estimated_item_heights` it measures only that range too.
- `VirtualList<K, T>` reads a keyed data source and realizes only the visible
  and overscanned rows. It is the appropriate foundation for large or
  incrementally changing application collections.

`VirtualTable` remains the lightweight painter-delegate path for very large
tables. It shares the collection extent index for variable-height rows and
adds stable row keys, range navigation, and resizable columns without
allocating a widget subtree for every row.

## Estimated Item Heights

In Rust, `VirtualScrollView::overscan_fraction` sets how much extra content
stays active above and below the viewport. The default is 0.75 viewport
heights on each side. Widget book uses `.overscan_fraction(0.25)` because
one off-screen story can contain hundreds of widgets.

A `VirtualScrollView` whose children are costly to measure can measure only
the ones near its viewport:

```rust
use sui::prelude::*;

fn chapters(titles: &[&str]) -> impl Widget {
    titles.iter().fold(
        VirtualScrollView::new()
            .name("Chapters")
            .estimated_item_heights(|_index, measured| measured.unwrap_or(320.0)),
        |view, title| view.with_child(Label::new(*title)),
    )
}
```

The closure gives the height of every child the view does not measure. It
gets the child's index and the height the child had when it was last
measured, or `None` before its first measure. Returning
`measured.unwrap_or(estimate)` keeps a measured height. Returning something
else overrules it, as for a child that application state has collapsed. The
view asks again on each measure pass, so request a measure when something the
closure reads has changed. A size query, such as the one a `Flex` makes
before it lays an item out, gets the size a measure would give. Where the
height and width are limited, that is the space given, and no child is
measured.

Item offsets, the scroll range, and the scroll bar include the estimates and
settle as children are measured. The view keeps its place while they do: the
child at the top of the viewport stays where it is, a view at its top or its
end stays there, and `ScrollState::scroll_to_item` brings an item to the top
whatever was estimated above it. A child that comes back near the viewport is
measured from scratch, so a change made while it was away is not missed.

The view saves work only where its height is limited. Given no limit on its
height, as in a column that is as tall as its content or a `Flex` item sized
by its content, it measures every child, and a size query asks every child
for its size. Make the view a `fill()` item or give it a height to keep the
saving. Given no limit on its width, it is as wide as the widest child it has
measured.

The children are still built up front. A child that is costly to build can
build its content the first time it is measured. Use `VirtualList` when the
collection changes or is too large to keep a widget for every item.

## Keyed Data Model

`VirtualCollectionModel<K, T>` is the default observable source:

```rust
use sui::prelude::*;

#[derive(Clone, PartialEq)]
struct Task {
    title: String,
    detail: String,
}

fn task_list() -> impl Widget {
    let tasks = VirtualCollectionModel::from_items(
        "Tasks",
        [
            (
                1_u64,
                Task {
                    title: "Index workspace".into(),
                    detail: "Queued".into(),
                },
            ),
            (
                2,
                Task {
                    title: "Run checks".into(),
                    detail: "Waiting".into(),
                },
            ),
        ],
    )
    .expect("unique task keys");

    VirtualList::new("Task queue", tasks, |_key, task| {
        let title = task.select_named("Task title", |task| task.title.clone());
        Label::new("").text_from(title)
    })
    .estimated_row_height(28.0)
}
```

The model accepts incremental changes:

```rust
tasks.apply(CollectionChange::Insert {
    index: 0,
    items: older_tasks,
})?;
tasks.update(task_id, changed_task)?;
tasks.move_to(task_id, new_index)?;
tasks.remove(task_id)?;
```

Keys must be unique. Invalid mutations fail without partially changing the
collection. The model retains a bounded key-only change journal; a consumer
that falls behind receives a complete key reset while preserving same-key row
state where possible.

Applications do not have to use this model. Implement
`VirtualCollectionSource<K, T>` to adapt a reducer, database window, actor
snapshot, or another observable store. A source without an incremental journal
may return `CollectionSync::Reset` after each revision.

Paged sources should also report the dataset-space window represented by their
current keys:

```rust
fn window(&self) -> CollectionWindow {
    CollectionWindow::loaded(
        self.page_start..self.page_start + self.rows.len(),
        self.total_count,
        self.has_previous_page,
        self.has_next_page,
    )
}
```

The default implementation describes a complete collection, so existing
sources remain source-compatible. SUI normalizes the end of `loaded_range` to
the actual key count and uses the window for dataset-relative accessibility and
viewport reporting.

## Variable Heights and Visible Ranges

`CollectionExtentIndex` is a safe implicit-tree prefix-sum index. It supports:

- index-to-offset and offset-to-index lookup
- measured extent corrections
- insert, remove, and move
- total content extent

These operations are expected logarithmic time. A `VirtualList` starts with
the configured estimated row height, realizes the overscanned viewport, and
corrects the index with measured row heights. The current visible key is held
as an anchor while corrections or model changes move preceding content.

Use a realistic estimate to reduce initial correction:

```rust
VirtualList::new("Messages", messages, build_message)
    .estimated_row_height(84.0)
    .overscan_viewports(0.75)
```

## Scroll Anchoring and Follow-End

Prepending items automatically preserves the first visible key and its offset
within the viewport. This is the normal history-loading behavior for chat,
logs, and event streams.

Enable follow-end through `VirtualListState`:

```rust
let state = VirtualListState::new();
let list = VirtualList::new("Operation log", entries, build_entry)
    .state(state.clone())
    .stick_to_end(true);
```

While following, appended rows keep the viewport at the end. A user scroll
beyond the end tolerance suspends following. Call `state.resume_follow_end()`
for an explicit "Jump to latest" action.

Programmatic key scrolling supports start, center, end, and nearest alignment:

```rust
state.scroll_to(message_id, ScrollAlignment::Center);
```

The underlying `ScrollState` is available through `state.scroll_state()` for a
standalone scroll bar or general offset inspection.

`state.viewport()` returns a `VirtualViewportSnapshot<K>`. Its loaded and
visible ranges are dataset-space ranges, not indices into the current page. It
also reports visible keys, known total count, paging edges, scroll offsets, the
current anchor, and follow-end state. Use `state.viewport_signal()` when other
widgets should react to those changes.

The application inspector reads the same state through the opt-in widget
diagnostics hook. A captured `WindowInspectorSnapshot` reports the virtual
list's loaded and visible ranges, known total, realized and cached row counts,
cache capacity, scroll offset, follow-end status, and source revision without
copying item values or keys into diagnostic history.

## Retained Rows and Recycling

Visible rows receive a per-item `Signal<T>` and a stable `WidgetPod` while
realized. Same-key updates change the signal rather than rebuilding the row.

Recently hidden rows stay in a bounded least-recently-used cache. A focused row
is retained automatically. Pin any other row whose local editor or interaction
state must survive a long off-screen interval:

```rust
state.pin(editing_record_id);
// Later, after committing or cancelling:
state.unpin(&editing_record_id);
```

Do not pin an unbounded number of rows. Durable document and form state should
live in the application model; pinning protects transient focus, IME,
selection, animation, and in-progress editor state.

`cache_capacity` controls additional recently hidden rows and defaults to 64:

```rust
VirtualList::new("Schema fields", fields, build_field)
    .cache_capacity(128)
```

## Selection, Navigation, and Loading Edges

`VirtualListState` stores selection by key, so insertion and sorting do not
silently select another item:

```rust
state.select(Some(task_id));
assert_eq!(state.selected_key(), Some(task_id));
```

Pointer activation and Up, Down, Home, End, Page Up, and Page Down navigation
use the same keyed selection. `on_change` reports the selected key.

Presentation collections such as transcripts can keep virtual scrolling and
row-local semantics without imposing list selection or SUI's default row
surface:

```rust
VirtualList::new("Transcript", messages, build_message)
    .selection_mode(VirtualListSelectionMode::None)
    .chrome(VirtualListChrome::Transparent)
```

Use `on_change_with_ctx`, `on_near_start_with_ctx`, or
`on_near_end_with_ctx` when a callback must request targeted invalidation or
start context-bound work. The context-free callback variants remain available
for architecture-neutral application actions.

Paged sources may use `on_near_start` and `on_near_end`. Notifications are
edge-triggered and reset after the viewport leaves the threshold:

```rust
VirtualList::new("History", history, build_row)
    .on_near_start(request_older_history)
    .on_near_end(request_newer_page)
```

Callbacks should enqueue or start work and return promptly.

## Accessibility

The virtual list exposes:

- total item count
- realized range
- counts before and after that range
- stable synthetic item identity by application key
- item position and set size
- focus and activation actions
- forward and backward range actions

Only realized rows emit item nodes. Synthetic actions route to the
graph-backed collection widget while retaining the original virtual item ID.
This avoids constructing an accessibility tree proportional to the complete
data set.

Rows may still emit their own child semantics. Interactive editors and buttons
therefore remain accessible without realizing off-screen siblings.

## VirtualTable and TreeView

`VirtualTable` supports:

- fixed or variable row heights with `row_heights`
- stable accessibility identity with `row_key`
- visible-range descriptions and range actions
- keyboard visibility tracking and page navigation
- resizable columns, optional per column, with `on_column_resize`
- leading pinned columns that remain fixed during horizontal trackpad scrolling
- application-owned sorting through sort indicators and header activation

Attach `VirtualTableState` when a table is rebuilt from application snapshots:

```rust
let state = VirtualTableState::new();

VirtualTable::new("Files")
    .state(state.clone())
    .columns([
        VirtualTableColumn::new("Name").key(1),
        VirtualTableColumn::new("Kind").key(2),
    ])
    .collection_window(CollectionWindow::loaded(
        page_start..page_start + rows.len(),
        Some(total_rows),
        page_start > 0,
        page_start + rows.len() < total_rows,
    ))
    .row_count(rows.len())
    .row_key(move |index| rows[index].stable_key);
```

The state retains selection by row key and resized width by column key, exposes
the shared two-axis `ScrollState`, accepts keyed `scroll_to` requests, and
publishes the same dataset-space viewport snapshot used by `VirtualList`.
When attached, keyed state is authoritative for selection unless
`selected_when` supplies an externally controlled index.
Without `.state(...)`, `VirtualTable` retains its previous instance-local
behavior. Without `.collection_window(...)`, it reports a complete table.

Sorting remains a model responsibility: SUI emits the header action and paints
the configured direction; it does not reorder remote or paged data.

`TreeItem::key` provides stable tree-row identity. `TreeView` caches its
flattened expanded rows, exposes visible row semantics with level and position,
and routes accessible expand/collapse actions to the keyed row.

A data-backed table row factory remains a separate policy layer. The retained
state and paging contract now provide the integration seam, but `VirtualTable`
still receives an application-owned row count and painter rather than a
`VirtualCollectionSource`. A future source-backed policy should build on the
keyed collection source while retaining the existing paint-delegate table for
lightweight read-only data.

## Choosing a Collection Widget

| Situation | Widget |
| --- | --- |
| Small list with built-in row appearance | `ListView` |
| Modest heterogeneous retained children | `ScrollView` |
| Static retained children with paint/visit virtualization | `VirtualScrollView` |
| Static retained children that are costly to measure | `VirtualScrollView` with `estimated_item_heights` |
| Large keyed interactive collection | `VirtualList` |
| Large lightweight painter-delegate table | `VirtualTable` |

A `ListView` is a bordered surface of its own unless it is told otherwise.
`ListView::appearance(ListAppearance::Plain)` draws only the rows, for a list
in a sidebar or a panel that already has a surface: no border or fill, rows
flush with the list's edges unless it is given `padding`, and a rounded fill
on the selected or hovered row in place of the edge-to-edge fill and accent
bar. Python `list_view(..., appearance="plain")` and JavaScript
`listView(..., { appearance: "plain" })` select the same look.
| Hierarchical navigation | `TreeView` |
