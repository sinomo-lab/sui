# sinomo-ui

`sinomo-ui` brings [SUI](https://github.com/sinomo-lab/sui/blob/main/README.md), a Rust UI toolkit rendered with
`wgpu`, to Python. Applications build retained widget trees from ordinary
Python objects and callbacks, and get native desktop windows,
accessibility, rich text, virtualized collections, theming, animation, and
deterministic headless testing.

```bash
pip install sinomo-ui
```

```python
import sinomo_ui as sui

count = sui.State(0)

app = sui.App()
app.window(
    sui.Window("Counter", size=sui.Size(320, 160)).root(
        sui.surface(
            sui.column(
                [
                    sui.label(count),
                    sui.button("Add one", on_press=lambda: count.set(count.get() + 1)),
                ],
                gap=8,
                align_items="center",
            ),
            role="window",
            padding=16,
            fill_width=True,
            fill_height=True,
        )
    )
)
app.run()
```

The distribution is `sinomo-ui`; import the `sinomo_ui` package, which the
examples alias as `sui`. Widget factories are `snake_case` functions such as
`sui.label(...)`, and classes such as `sui.App` and `sui.State` are
`PascalCase`. The package is fully typed (`py.typed`).

The root `surface` explicitly paints the active theme's window background.
`fill_width=True` and `fill_height=True` make it fill the available space;
`padding=16` insets the controls. Window backgrounds are opt-in, so embedded
widget trees can leave their surroundings unpainted. Use
`sui.background(child, color)` for a fixed-color background over a child's
bounds; themed surfaces follow live theme changes.

## Platforms

Wheels are published for CPython 3.10 and newer, built against the stable ABI
(`abi3`), so one wheel per platform serves every supported Python version:

| Platform | Architectures | Minimum |
| --- | --- | --- |
| Windows | x86-64 | Windows 10 |
| macOS | x86-64, arm64 | macOS 11 |
| Linux | x86-64, aarch64 | glibc 2.28 (`manylinux_2_28`) |

Desktop windows need a graphics driver that `wgpu` supports (Vulkan, Metal,
DirectX 12, or OpenGL). On Linux, SUI loads X11 or Wayland libraries at
runtime, so a normal desktop session needs nothing extra. Host-driven use
through `App.start()`, including tests, needs no window system. Other
platforms can build from source; see [Building from source](#building-from-source).

SUI is pre-1.0 software, and this Python API may change between minor
releases. The [changelog](https://github.com/sinomo-lab/sui/blob/main/CHANGELOG.md) lists breaking changes.

The package wraps a native `sinomo_ui._native` extension and ships typed stubs
generated from the same binding specification as the native wrappers. It
supports retained widget trees, desktop event-loop execution, host-driven
rendering, thread-safe state updates, custom Python widgets, accessibility
semantics, renderer-neutral paint commands, image and font resources, live
theme handles, renderer and HDR policy, and external-surface descriptors.

## Open a desktop window

Use `App.run()` when Python owns the normal desktop event loop:

```python
import sinomo_ui as sui

app = sui.App()
app.window(
    sui.Window("Hello from Python").root(
        sui.surface(
            sui.column(
                [
                    sui.label("Ready"),
                    sui.button("Close terminal with Ctrl+C", on_press=lambda: None),
                ],
                gap=8,
            ),
            role="window",
            padding=16,
            fill_width=True,
            fill_height=True,
        )
    )
)
app.run()
```

Widget factories use Python `snake_case` (`sui.label(...)`, `sui.button(...)`);
keyword arguments are preferred for optional configuration. `PascalCase` names
are classes, such as `sui.App`, `sui.State`, and descriptors like
`sui.TableColumn`.

Interactive controls accept `enabled=`, a `bool` or a `State`; a disabled
control ignores input and reports itself as disabled to assistive technology.
`column(...)` and `row(...)` take `justify` (`"start"`, `"center"`, `"end"`,
`"space-between"`, `"space-around"`, `"space-evenly"`), `align_items`
(`"start"`, `"center"`, `"end"`, `"baseline"`, which lines up the first
baselines of the children of a row, or `"stretch"`, which is what children do
when it is left out), and `wrap`. Wrap a direct child
in `flex_item(child, grow=1)` to size it along the main axis with `grow`,
`shrink`, `basis`, minimum and maximum sizes, and `align_self`; `spacer()`
fills the remaining space:

```python
toolbar = sui.row(
    [sui.label("Untitled"), sui.spacer(), sui.button("Save", enabled=dirty)],
    gap=8,
    align_items="center",
)
```

Labels take `color`, `font_size`, `line_height`, `weight` (100 to 900),
`single_line`, and `selectable`. `list_view` items may be strings or
`ListItem(label, detail=..., trailing=..., icon=..., enabled=...)` objects.
`list_view(name, items, appearance="plain")` draws a list with no surface of
its own, for a sidebar or a panel that already has one: no border or fill, and
a rounded fill on the selected or hovered row.

Buttons take `appearance` (`"filled"`, `"tonal"`, `"outline"`, `"ghost"`),
`tone` (`"accent"`, `"danger"`, ...), `icon`, and `min_width`; a primary action
is `appearance="filled", tone="accent"`. Text fields take `read_only`,
`on_submit(text)`, and `on_focus_change(focused)`.

The built-in widgets choose the pointer cursor: the text cursor over text
fields, the pointing hand over links, and resize cursors over dividers.
`sui.cursor_region(child, cursor)` gives any widget a cursor, named as the CSS
`cursor` keywords are:

```python
project = sui.cursor_region(sui.label("Open project"), "pointer")
```

The region's cursor shows wherever its child and the widgets under it choose
none of their own, so a text field inside the region still shows the text
cursor. A custom widget takes a cursor the same way. `App.run()` shows the
cursor; a host that drives a `RunningApp` itself reads the keyword of the
cursor to show from `running.cursor()`.

The portable media surface includes both `color_picker(...)` and the compact,
mode-selectable `simple_color_picker(...)` (`hsl`, `hsv`, `rgb`, or `oklch`).
Editor shells can use `DockState`, serializable `DockLayout`/`DockNode` values,
stable `DockPanelSpec` descriptors, and `dock_workspace(...)` without exposing
Rust-local widget ownership. A `DockPanelSpec` or `DockPanelOptions` gives a
tab an icon, a close button, an unsaved-changes marker, and a minimum content
size. `DockState` changes a mounted workspace: `add_panel(id, options,
DockPlacement.beside(...))` registers a panel whose widget the workspace's
`panel_builder(id)` creates, `update_panel` replaces a tab's options,
`remove_panel` drops a panel, and `dock_tab` reorders tabs.
`on_close_request(id)` returns `"hide"` (the default), `"remove"`, or
`"keep"`; it runs synchronously, so return `"keep"` before asking about
unsaved changes and call `remove_panel` once the answer is in.
`DockLayout.retain_panels(ids)` prunes a saved layout to the panels that
still exist. `dock_workspace(..., lone_tab_header=False)` draws no tab header
while the workspace shows exactly one docked panel and no floating group.
Dragging a tab is an ordinary drag that carries the panel, in the `DragScope`
given as `dock_workspace(..., drag_scope=scope)`. Widgets sharing that scope
exchange panels with the workspace: `draggable(scope, child, payload,
dock_panel=id)` drags a panel in, for example a hidden one from a list, and
the workspace docks it where it is dropped; `drop_target(scope, child,
on_dock_panel_drop=callback)` receives the id of a tab dragged out. Without
`drag_scope`, the workspace keeps its tab drags to itself.
Responsive composition includes idiomatic `grid(...)`, `aspect_ratio(...)`,
`safe_area(...)`, and `layout_transition(...)` factories without exposing Rust
track or animation implementation types. `grid(columns=3)` makes three equal
columns; a list gives each track as a fixed size (a number), `"auto"`, a
fraction such as `"2fr"`, or `"minmax(120, 1fr)"`, and `rows=` takes the same
forms. Wrap a direct child in `grid_cell(child, row=..., column=...,
row_span=..., column_span=...)` to place it explicitly.
`adaptive_view(...)`, `constraint_view(...)`, `responsive_sidebar(...)`, and
`master_detail(...)` retain each branch or pane while exposing ordinary Python
state objects and callbacks.
`bottom_sheet(...)` uses height-oriented options and the same retained shown
state and dismissal callbacks as `side_sheet(...)`.
Thread-safe `NotificationCenter` producers feed `notification_host(...)`, and
`overlay_host(...)` creates an independent stacking root for embedded regions.
`command_palette(...)` exposes a retained shown state and dismissal callback;
querying, ranking, and command execution remain ordinary Python policy.
`VirtualListModel` provides stable keyed, thread-safe incremental text rows;
`virtual_list(...)` realizes only visible rows and exposes Python selection and
near-edge callbacks.
`CanvasViewport`, `CanvasStroke`, and `CanvasShape` are value descriptors used
by retained `canvas(...)` and `canvas_ruler(...)` factories.
Portable `DragScope`, `drag_drop_host(...)`, `draggable(...)`, and
`drop_target(...)` use text payloads and Python callbacks. A draggable given
`dock_panel` carries that dock panel instead of its text, while `on_start` and
`on_end` still receive the text. `on_drop` receives text payloads.
A dragged dock panel goes to `on_dock_panel_drop(panel)` and is
refused by a target without that callback. `on_dwell` runs once per visit
after an accepted drag has rested on the target for `dwell_seconds` (0.5 by
default), without ending the drag.

On Windows, macOS and Linux, register `on_file_drop` to import a selection
of paths from the file manager. With the default `"copy"` effect the target
accepts files. Any other effect refuses them. Coordinates are logical units
relative to the target's top left.

```python
scope = sui.DragScope()
target = sui.drop_target(
    scope, sui.label("Drop files here"),
    highlight=True,
    on_file_over=lambda paths, x, y: print("Over", x, y),
    on_file_drop=lambda paths, x, y: print("Import", paths, x, y),
)
root = sui.drag_drop_host(scope, target, external_file_preview=True)
```

The target receives the whole selection once on drop. The optional host
can show a preview and use `on_external_drop(path)` as a fallback. The app
decides how to open each path.

`FloatingWorkspaceState`, `FloatingView`, and `floating_workspace(...)` expose
stable same-window editor panes with move, resize, visibility, z-order, and
maximize controls.
`PixelCanvasState`, `PixelCanvasExport`, and `pixel_canvas(...)` expose editable
pixel documents, brush/tool controls, undo/redo requests, viewport commands,
and byte-oriented RGBA exports.

Streaming Markdown uses a thread-safe `RichDocument` model and a retained
`rich_document_view(...)`. `append_markdown(...)` preserves the native
incremental tail-reparse behavior; attachment and extension blocks use Python
keyword arguments and metadata mappings.

`style=` sets the document's typography and spacing: `"article"` (the
default), `"compact"` for a chat message or a side-panel note, or a
`RichDocumentStyle` that starts from a preset and changes part of it. Colors
are a `Color` or a theme color name, and what the style leaves out follows the
theme:

```python
style = sui.RichDocumentStyle(
    "compact",
    block_gap=10,
    body=sui.RichTextStyle(font_size=15),
    headings=[sui.RichHeadingStyle(font_size=20, space_above=8)],
    link=sui.RichSpanStyle(color="accent"),
)
view = sui.rich_document_view(document, style=style)
```

Use a live `Theme` handle for application-wide styling. Changes are posted to
the UI queue when needed and do not require rebuilding the foreign widget tree:

```python
theme = sui.Theme.dark()
app = sui.App(theme=theme)
app.window(sui.Window("Themed").root(sui.button("Save")))
running = app.start()

theme.set_accent(sui.Color.rgba(0.2, 0.55, 1.0, 1.0))
running.drain()
```

Use `theme.color(...)`/`set_color(...)` for source colors and
`theme.number(...)`/`set_number(...)` for spacing, radii, breakpoints, and
motion durations. Color tokens are the neutral ramp (`window`, `subtle`,
`panel`, `overlay`, `control`, `button`, `field`, `border`, `border-strong`,
`border-control`, `text`, `text-secondary`, `text-tertiary`, and their
hover/active variants), brand and status colors (`primary`, `secondary`,
`info`, `success`, `warning`, `danger`, each with an `on-*` content color),
and the decorative hues (`red`, `orange`, `amber`, `green`, `teal`, `cyan`,
`blue`, `violet`, `magenta`). Derived control palettes and metrics are
synchronized by the binding. Changing the primary/accent color re-derives
primary actions, checked controls, links, focus rings, thin indicators,
selection borders, and glows; surfaces, selection fills, fields, menus, and
scroll chrome remain neutral.

`sui.theme_scope(child, theme)` gives `child`, and every widget under it, a
theme in place of the app's: a dark sidebar in a light app, or a panel of
compact controls. Scopes nest, and a widget takes the theme of the nearest
one:

```python
sidebar_theme = sui.Theme.dark()
sidebar = sui.column([sui.button("Inbox"), sui.button("Sent")])
root = sui.row(
    [
        sui.theme_scope(sidebar, sidebar_theme),
        sui.label("No message selected"),
    ]
)
app = sui.App(theme=sui.Theme.light())
app.window(sui.Window("Mail").root(root))
running = app.start()

sidebar_theme.set_preset("high-contrast")
running.drain()
```

A scope follows its `Theme` handle as an app follows its own. A handle that
is never changed is a fixed theme. A scope given the app's handle follows the
app, which returns part of the interface inside another scope to the app's
theme. Widgets take no theme of their own; to theme one widget, put a scope
around it. A change to a scope's theme is posted to the UI queue like a
change to the app's, and lays out and paints the whole window again, not only
the widgets under the scope.

`App.run()` blocks until the desktop application exits, with the GIL
released so other Python threads keep running. Use
`App.run_with_handle(callback)` when startup code needs the thread-safe
`UiHandle` after the event loop is ready; `ui_handle.request_exit()` ends the
loop from any thread.

Ctrl+C stops a running app: `run()` raises `KeyboardInterrupt` within a
fraction of a second. A callback that raises `KeyboardInterrupt` or
`SystemExit` (for example `sys.exit()` in a button handler) also stops the
loop, and `run()` re-raises that exception. Call `run()` from the main thread,
once per process: the platform event loop cannot be created twice.

Use `App.start()` for embedding, deterministic tests, or host-driven rendering:

```python
running = app.start()
snapshot = running.render()
print(snapshot.command_count, snapshot.semantics_count)
```

The returned `RunningApp` can render windows, dispatch binding event
descriptors, drain posted work, request redraws, and expose window handles. It
does not create or present a native desktop surface by itself.

`running.set_inspector_tracing()` and `running.inspect()` expose a
renderer-neutral diagnostic snapshot: the accessibility nodes, focus and
pending phases, frame/widget timings, plus structured reactive, command,
invalidation, rebuild, and privacy-safe event-route histories.

## Text coverage and compositing

Text defaults to raw glyph coverage and linear-light blending, like other
canvas shapes. Use `text_coverage="perceptual"` for browser-style edge
weights. Choose `text_compositing="srgb"` independently to match the browser
blend on opaque SDR backgrounds. Keep both at `"linear"` for color work.
Set `use_system_text_smoothing=False` to disable automatic LCD smoothing.

```python
options = sui.RenderOptions(
    text_coverage="perceptual",
    text_compositing="srgb",
    use_system_text_smoothing=False,
)
app = sui.App(render_options=options)
```

## Animation and semantic testing

Animations use ordinary Python objects. `AnimationValue` supports scalar,
point/vector, size, rectangle, color, and transform values; `Transition`,
`Spring`, and `AnimatedValue` cover local motion. Reusable motion uses
`Keyframe`, `AnimationTrack`, `AnimationClip`, and `AnimationTimeline`, with
`AnimationPlayer`, serializable `AnimationDocument`, and undoable
`AnimationEditor` APIs for tools. Timelines carry named markers that players
report as the playhead passes them, players loop once, repeat, or ping-pong
with optional start and loop delays, and `Stagger` computes delays for
`AnimatedValue.set_target_after` so a group can cascade. `Presence` shows and
hides a widget with an enter and exit animation.

```python
zero = sui.AnimationValue.scalar(0)
one = sui.AnimationValue.scalar(1)
track = sui.AnimationTrack("card", "layer.opacity")
track.add_keyframe(sui.Keyframe(0, zero))
track.add_keyframe(sui.Keyframe(1, one, easing="ease-out"))
clip = sui.AnimationClip("fade", 0, 1)
clip.add_track(track)
timeline = sui.AnimationTimeline(1)
timeline.add_clip(clip)
```

`RenderSnapshot.find(...)` and `get_one(...)` query complete semantic nodes by
role, name, text, description, focus, and visibility. Nodes retain hierarchy,
bounds, actions, values, and interaction state; pass one to `running.hover`,
`click`, `press`, or `fill` for locator-style deterministic tests.
`find` and `get_one` accept `within=node` to search one subtree, and role
names in any spelling (`"text_input"` or `"text-input"`).

Host-driven tests control time and capture pixels:

- `running.advance_time(seconds)` moves the frame clock and runs the timers
  and animation frames that became due; `running.settle_animations()` advances
  until every animation has finished and returns how long that took.
- `sui.set_motion_preference("reduced" | "off" | "full" | None)` overrides the
  motion preference, for example to make transitions finish immediately.
- `running.screenshot_png()` renders a window offscreen and returns PNG data,
  and `running.save_screenshot(path)` writes it to a file. Screenshots use the
  window's `size`, or its content's size without one, and need a GPU adapter.

Value types (`Point`, `Size`, `Rect`, `Color`, `Constraints`, and handles)
compare and hash by value, and a `StateSubscription` works as a context
manager that unsubscribes on exit.

## State and threading

`State` holds a `str`, `int`, `float`, or `bool`, and `get()` returns the
same Python type that was stored. Selection widgets write their index back as
an `int`. Widgets bound to a `State` (labels, checked values, selections, and
the open state of `dialog`, `popover`, and the sheets) follow later changes to
it, and write user changes back.

`State` values used by an application are attached to its UI task queue when
the app starts or runs. Updates from outside the UI drain path are queued and
mark the affected windows for redraw. `UiHandle.post(callback)` is the normal
way to schedule arbitrary work back onto the UI thread.

Widget and custom-paint callbacks run synchronously on the UI thread. Keep them
short; perform blocking I/O or long computation elsewhere, then publish the
result through `State` or `UiHandle`.

A `ScrollController` scrolls a `scroll_view` or `virtual_scroll_view` from
code. `scroll_to(x=..., y=...)` and `scroll_to_item(index)` are thread-safe
requests applied at the view's next layout; `offset`, `max_offset`,
`viewport_size`, and `content_size` report the latest layout:

```python
scroll = sui.ScrollController()
log = sui.scroll_view(sui.column(lines), controller=scroll)
scroll.scroll_to(y=scroll.max_offset.y)
```

Use `rebuild_on_change(states, build)` when the structure of a subtree depends
on state, such as a list whose length changes. `build()` runs on the UI thread
when the widget is created and again whenever one of `states` changes; its
widgets replace the previous subtree:

```python
items = sui.State(3)
listing = sui.rebuild_on_change(
    [items],
    lambda: sui.column([sui.label(f"Item {i}") for i in range(items.get())]),
)
```

Widgets that only change their content, such as a label's text, do not need a
rebuild; pass the `State` to the widget instead.

`state.select(callable)` creates a retained derived state, and
`state.watch(callable)` returns an explicit `StateSubscription`. Selectors
suppress unchanged values; subscriptions can be released with `unsubscribe()`.

For application services and worker results, register a named handler with
`app.on(name, callback)` and publish through `ui_handle.emit(name, payload)`.
The binding maps this dynamic-language message API onto the UI task queue,
preserving UI-thread delivery without exposing Rust generic command keys.

## Virtual tables

`virtual_table(name, columns, model, ...)` shows a large table and realizes
only the rows in view. Rows live in a `TableModel` of `VirtualTableRow(key,
cells)` values with stable, non-zero integer keys. Any thread may call
`replace`, `append`, `insert`, `update`, or `remove`; the table wakes and
re-reads the visible rows. Each `VirtualTableColumn(key, title, ...)` sets a
width, `min_width`, `max_width`, `resizable`, `alignment`, and an initial
`sort_direction`.

Selection is by row key: a bound `selected` state receives the key as an
`int`, and `on_change(key)` reports it. `on_row_activate(key)` runs on
double-click or Enter, `on_column_resize(column_key, width)` while a column is
dragged, and `on_near_end()` when scrolling approaches the last row.

Sorting is application policy. Reorder the model in `on_header_activate` and
show the direction with `model.set_sort(column_key, "ascending" | "descending")`;
call `set_sort()` with no arguments to clear it. Selection follows the key
through the reorder:

```python
model = sui.TableModel([sui.VirtualTableRow(i, [f"File {i}", f"{i} KB"]) for i in range(1, 10_001)])
selected = sui.State(0)
descending = False

def sort_by(column_key):
    global descending
    descending = not descending
    keys = sorted(range(1, 10_001), reverse=descending)
    model.replace([sui.VirtualTableRow(key, model.get(key)) for key in keys])
    model.set_sort(column_key, "descending" if descending else "ascending")

table = sui.virtual_table(
    "Files",
    [sui.VirtualTableColumn(1, "Name", width=240), sui.VirtualTableColumn(2, "Size", alignment="end")],
    model,
    selected=selected,
    on_header_activate=sort_by,
)
```

## Timers, dialogs, clipboard, and focus

A `UiHandle` (from `App.run_with_handle`, or `RunningApp.ui_handle()`)
schedules work on the UI thread from any thread:

- `ui.call_later(seconds, callback)` and `ui.call_every(seconds, callback)`
  return a `Timer` with `cancel()` and `active`. A repeating timer stops when
  its app is gone.
- `ui.show_file_dialog(on_result, mode="open", title=..., filters=[("Images",
  ["png", "jpg"])], directory=..., name=...)` shows a native dialog and calls
  `on_result(paths)` on the UI thread, with `None` when the user cancels.
  Modes are `"open"`, `"open-multiple"`, `"save"`, `"folder"`, and
  `"folders"`.

`sui.clipboard_text()` and `sui.set_clipboard_text(text)` use the system
clipboard on desktops with a display, and process memory otherwise; widget
copy and paste in the same process use the same clipboard.

Activating a link only calls its `on_open` callback. `sui.open_url(url)`
opens a URL in the default browser or the app registered for its scheme, so
`link("Docs", url, on_open=sui.open_url)` opens the link, and a button can
call it from `on_press`. By default only `http`, `https`, and `mailto` URLs
open. `sui.set_url_policy(policy)` replaces that check with
`policy(url) -> bool`; call `sui.url_allowed_by_default(url)` from it to extend
the default, return `True` to open everything, or pass `None` to restore the
default.

Wrap part of a window in `focus_scope(child, controller=FocusController())`
and call `controller.focus()` to move keyboard focus to the scope's last
focused control, or its first focusable one, at the next frame.

### asyncio

`sinomo_ui.aio.AsyncRunner(ui)` runs an asyncio event loop on a background
thread. `runner.submit(coroutine, on_done=..., on_error=...)` runs a
coroutine there and calls `on_done(result)` on the UI thread; an exception
without `on_error` is reported like a callback exception. Inside a coroutine,
`await run_on_ui(ui, function)` runs a function on the UI thread and returns
its result, and `await file_dialog(ui, ...)` awaits a native file dialog:

```python
from sinomo_ui.aio import AsyncRunner

runner = AsyncRunner(ui)

async def load(path):
    return await asyncio.to_thread(Path(path).read_text)

runner.submit(load("notes.txt"), on_done=text.set)
```

## Errors in callbacks

Callbacks have no Python caller to receive their exceptions, so SUI reports
each one with its full traceback through `sys.excepthook` and keeps the app
running. Install your own handler to log, collect, or re-raise them:

```python
errors = []
previous = sui.set_exception_handler(errors.append)
```

The handler receives the exception object; its traceback is in
`__traceback__`. Pass `None` to restore the default. If the handler itself
raises, both exceptions are reported through `sys.excepthook`.

`KeyboardInterrupt` and `SystemExit` are never reported this way: they stop
the app and are re-raised by the call that drove it, `App.run()` for desktop
apps or the `RunningApp` method (`click`, `drain`, `render`, ...) in
host-driven tests.

## Custom widgets and resources

A Python object wrapped with `sui.Widget(object)` may implement:

- `measure(constraints)` to return a `Size`;
- `event(event)` to process binding-safe event descriptors;
- `semantics(semantics)` to expose roles, names, values, ranges, and actions;
- `paint(paint)` to emit validated scene commands.

For interaction services, implement `event_with_context(event, context)`.
`EventContext` exposes focus, handled state, targeted paint/layout/semantics
requests, animation-frame requests, pointer capture, clipboard access, stable
IDs, bounds, routing phase, and frame time. The one-argument `event(event)`
callback remains supported for simple and existing widgets.

`sui.Widget(callbacks, children=[...])` creates a retained foreign composite.
Use `measure_with_children(constraints, child_sizes)` and
`arrange(bounds, child_sizes)` for custom layout; return one `Rect` per child.
Children are painted after the custom paint commands and are automatically
included in semantics unless the callback explicitly includes them.

The paint surface supports styled text, paths and path clips, rounded
rectangles, shadows, transforms, image quads and shaders.
Applications can register RGBA, PNG, or SVG images and TrueType, OpenType,
WOFF, or WOFF2 fonts from bytes or files; a `FontHandle`'s `family` reads the
font's family name. See [`examples/custom_widget.py`](https://github.com/sinomo-lab/sui/blob/main/crates/sui-python/examples/custom_widget.py) for a
complete custom control.

### Custom WGSL and ShaderEffect

`Shader.wgsl(source, uniforms, textures)` validates a trusted fragment
program at construction. Create it once and reuse it. Both input maps are
optional. Uniforms accept a finite number or a sequence of one to four finite
numbers. A texture named `tile` accepts an `ImageHandle` and exposes
`sample_tile(uv)`. A subtree effect also receives `sample_child(uv)`.

```python
tint = sui.Shader.wgsl(
    "fn shade(uv: vec2f) -> vec4f { return sample_child(uv) * uniforms.tint; }",
    uniforms={"tint": [0.4, 1, 0.6, 1]},
)
screen = sui.shader_effect(sui.text_area("Console"), tint)
```

In a custom paint callback, use `paint.draw_shader_rect(paint.bounds, shader)`
to draw a procedural rectangle. A direct draw can use images from
`paint.rgba_image`. For `shader_effect`, use app-registered handles.

A color filter keeps the child's input geometry by default. If the shader
moves pixels, pair its sampling function with a reverse mapping. For
example, a horizontal mirror is its own inverse.

```python
flip = sui.Shader.wgsl(
    "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(1.0 - uv.x, uv.y)); }"
)

def mirror(bounds, point):
    return (2 * bounds.x + bounds.width - point.x, point.y)

editor = sui.text_area("Console").with_coordinate_map(mirror, mirror)
mirrored = sui.shader_effect(editor, flip)
```

`with_coordinate_map(to_input, to_output)` uses logical points in the same
space as the bounds. Return a finite `(x, y)` pair, even outside the
rectangle during capture. The first function maps events to the source.
The second places accessibility nodes and the IME caret on screen.

Use `widget.with_hit_test(predicate)` to mask a whole subtree. The
predicate receives the bounds and the point. A false result lets widgets
behind it receive the hit. Place the mask outside the effect to test the
displayed shape. Keep callbacks synchronous and free of side effects.
For a simple offset, `widget.transformed(sui.Transform.translation(12, 0))`
moves pixels and input together without a callback. Transforms use the
top left as origin.

See the [WGSL
interface](https://github.com/sinomo-lab/sui/blob/main/docs/api/shaders.md) for color conventions,
resource limits and caching. Only use application-controlled shader source.

### External surfaces

`ExternalSurface` accepts CPU-upload, shared-texture, and shared-render-target
descriptors. The CPU-RGBA path renders today. Shared descriptors are validated
and retained for host integration, but zero-copy renderer composition is not
implemented yet.

## Current limitations

- `App.run()` can run once per process, so notebooks cannot re-run a desktop
  app in the same kernel. Use `App.start()` for repeatable host-driven runs.
- Every public Rust widget is classified as directly bound, manually wrapped,
  or represented by a documented Python-level equivalent. Some equivalents
  intentionally expose portable value models instead of Rust closure or `Any`
  implementation details.
- Desktop `run` entry points exist, but the repository does not yet have broad
  real-window smoke coverage for every supported platform.
- Shared textures and shared render targets are descriptor-level APIs today;
  only the portable CPU-upload external surface is rendered end to end.
- The API is pre-release and may change before the first stable release.

## Building from source

Building the package requires:

- Rust 1.92 or newer and Cargo;
- [uv](https://docs.astral.sh/uv/), which provides Python 3.10 and the
  development tools;
- for `App.run()`, a desktop supported by SUI's `winit` and `wgpu` backends.

### Build for development

From `crates/sui-python`, create the development environment:

```bash
uv sync
```

This creates `.venv` with the pinned Python version (`.python-version`, the
oldest supported release), installs maturin, pytest, and mypy from the locked
`dev` group, and builds `sinomo_ui` in editable mode. After changing Rust
code, rebuild the extension in place:

```bash
uv run maturin develop --uv
```

Add `--release` for an optimized development build. To create an installable
wheel instead:

```bash
uv run maturin build --release
```

Maturin prints the resulting wheel path when the build completes. Wheels use
the stable ABI, so the `cp310-abi3` wheel installs on every supported Python
version.

### Validate source distributions

The Python package keeps a copy of the workspace `LICENSE` beside
`pyproject.toml`. Its explicit `project.license-files` entry makes maturin
include that file at the sdist root, where `PKG-INFO` declares it. Keep the
two license files identical when updating the license.

From the workspace root, with maturin, packaging, and twine installed:

```bash
sdist_dir=$(mktemp -d)
maturin sdist --manifest-path crates/sui-python/Cargo.toml --out "$sdist_dir"
python -m unittest discover -s crates/sui-python/packaging -v
python crates/sui-python/packaging/check_sdist.py "$sdist_dir"/sinomo_ui-0.9.1.tar.gz --version 0.9.1 --license LICENSE
python -m twine check --strict "$sdist_dir"/*.tar.gz
```

The Python workflow runs these checks on every built sdist before uploading
the artifact. The checks read the archive's `PKG-INFO`, validate its core
metadata and filename, and require every declared license file to exist.

### Run the examples

After `uv sync`, run these commands from `crates/sui-python`:

```bash
uv run python examples/counter.py
uv run python examples/custom_widget.py
uv run python examples/external_surface.py
```

Or run them from the workspace root:

```bash
uv run --project crates/sui-python python crates/sui-python/examples/counter.py
uv run --project crates/sui-python python crates/sui-python/examples/custom_widget.py
uv run --project crates/sui-python python crates/sui-python/examples/external_surface.py
```

Each example calls `App.run()` and opens a desktop window with an explicitly
painted background. Close the window to exit.

- [`counter.py`](https://github.com/sinomo-lab/sui/blob/main/crates/sui-python/examples/counter.py) counts button presses, enables or disables
  the button, and switches between light and dark themes.
- [`custom_widget.py`](https://github.com/sinomo-lab/sui/blob/main/crates/sui-python/examples/custom_widget.py) supplies Python measurement,
  event, semantics, and paint callbacks for a clickable meter.
- [`external_surface.py`](https://github.com/sinomo-lab/sui/blob/main/crates/sui-python/examples/external_surface.py) renders a CPU-RGBA
  texture through `ExternalSurface`.

### Validate binding changes

Rust-side binding tests do not require an installed extension module:

```bash
cargo test -p sinomo-ui-python
```

The Python test suite runs against the extension built by `uv sync` or
`uv run maturin develop --uv`, from `crates/sui-python`. It checks example
rendering and interactions through `App.start()` without opening windows:

```bash
uv run pytest
```

Tests that open real desktop windows are skipped unless enabled:

```bash
SUI_DESKTOP_TESTS=1 uv run pytest
```

## More documentation

- [Examples catalog](https://github.com/sinomo-lab/sui/blob/main/docs/examples.md)
- [Rust API guide](https://github.com/sinomo-lab/sui/blob/main/docs/api/README.md)
- [Testing guide](https://github.com/sinomo-lab/sui/blob/main/docs/testing.md)
- [Cross-language binding roadmap](https://github.com/sinomo-lab/sui/blob/main/docs/plans/cross-language-bindings-plan.md)
- [Documentation index](https://github.com/sinomo-lab/sui/blob/main/docs/README.md)
