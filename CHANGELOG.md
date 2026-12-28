# Changelog

All notable changes to SUI are documented in this file. SUI follows Semantic
Versioning, with the usual expectation that the API may change during the
`0.x` series.

## [Unreleased]

- `PaintCtx::snap_rect_to_pixels` and `PaintCtx::snap_width_to_pixels` let
  custom widgets align painted edges without changing layout or hit testing.
  Toolbar and status bar dividers now use one physical pixel, as do
  `paint_hairline` and `paint_border`. They appear thinner on high-density
  screens. The web demo now uses the desktop default for edge smoothing.
- Text uses raw coverage and linear-light blending by default, including
  on HDR and wide-gamut canvases. `Perceptual` now selects only the mask.
  Use `WindowRenderOptions::with_browser_text()` or
  `TextRenderPolicy::browser()` for browser-style grayscale SDR text.
  Nested scopes inherit unspecified settings. Rust struct literals need
  the new `text_compositing` window field or `compositing` scope field.
  JavaScript and Python render options expose both choices.
- Text baselines now round ascent, descent and leading in logical units.
  Existing lines can move vertically. Glyphs rasterize at 1/64 px size
  increments independently of the font's design units.
- Explicit font handles select the registered face even when a system font
  has the same name. Registering fonts refreshes cached fallback choices.
  Plain digits prefer text fonts during fallback, and the renderer can
  now draw layered COLR v1 emoji.

### Widgets

- `Breadcrumb::overflow(BreadcrumbOverflow::CollapseStart)` shows whole items
  only, with one "…" for those that do not fit. It activates the nearest item
  left out. Trails still scroll by default.
- `TextInput::text_overflow(TextOverflow::Ellipsis)` shortens a long value
  with "…" while the field is not focused. `TextInput::elision(Elision::PATH)`
  keeps the end of a path, as in "…/assets/images". Editing and accessibility
  keep the whole value.

### Custom widgets

- `LayoutContext::font_registry` is new: it returns the fonts that a measure
  lays text out with, as `PaintCtx::font_registry` does for a paint. A
  widget that keeps a text layout across measures needs it to see that a
  font was registered. Hold a `Weak` of the registry beside the layout: the
  runtime gives its contexts a new registry when a font is registered, and
  the weak reference then no longer points at the registry of the context.

- `ElidedLine::with_elision` can leave out the start of a text up to a
  separator you choose.

### Fixed

- `Breadcrumb`, `TabBar`, `Tabs`, `Tooltip` and disabled buttons no longer
  lose the last letter or word of a label at some text sizes.
- `Breadcrumb` labels follow the theme's `breadcrumb_item_padding`. A padding
  under 8 px no longer cuts them short, and in the touch density they move
  2 px to the right.
- An enabled `Button` whose label has text on several lines shows all of
  them, as a disabled one does. It was placed by its first line, which cut
  the last one off. A button with such a label reports the baseline of its
  first line.
- Text of two lines keeps both in a rect that is a rounding step lower than
  the lines, as the label of a button is at some line heights. `paint_text`
  and `Paragraph` centered the first line there and cut the second off.
- A label shortened with "…" keeps its first character wherever that and "…"
  fit. It showed "…" alone where the two kern and so take less room together.
  This holds for `SegmentedControl`, `BrowserTabBar` and action tiles with
  `TextOverflow::Ellipsis`, for `paint_text_line_elided` and for `ElidedLine`.
- A label shortened with "…" keeps the direction of the whole text, in the
  same widgets. What is left of a title that starts with digits and goes on
  in Hebrew ran left to right.
- A line that is not wrapped keeps digits that come before Hebrew or Arabic
  text, as in "2024 תמונות". In 0.9.0 menus, links, single-line labels and
  other text painted on one line lost them, and so did a `TextSurface` that
  does not wrap.
- A `TextInput` that is disabled while a selection is dragged in it ends the
  drag when the button is released.

### Rich documents

- A block of a `RichDocumentView` keeps its text layout from one measure to
  the next. A block that is measured again asks the text system for nothing
  while its content, its width, the document's style and theme and the
  registered fonts are as they were. Until now it built its text again and
  looked its layout up on every measure: when a widget above it asked for a
  layout, when a container probed its size, and when the selection changed.
  A code block is laid out without a width and keeps its layout at any
  width. A change of the window's scale factor lays the blocks out again as
  well. A table now lays all of its cells out again after a font is
  registered or the scale factor changes, where 0.9.0 kept the layout of
  every cell whose text and column width were unchanged.
- `RichSyntaxHighlighter::revision` tells a view when the same code can be
  highlighted differently than before, for example once a grammar has
  loaded. A code block now calls its highlighter when it lays its code out
  again, and no longer each time it is measured, so a highlighter whose
  answers change over time returns a new revision and asks for a measure of
  the view. The default revision is `0`, which suits a highlighter that
  always answers the same for the same code.

### Text

- The text layout cache keeps finding the layouts that widgets and frames
  hold beyond its own limits. It keeps up to 4,096 layouts and 32 MiB of
  them alive itself, and remembers the key of a layout that it gives up
  while something still holds it. 0.9.0 remembered such a key for one frame
  without a request, kept at most 4,096 keys and 4 MiB of them, and kept
  none in a text system that was told of no frame. So a layout that a widget
  still held was shaped again when it was asked for after a frame in which
  nothing had asked for it, or when more layouts or bytes were held beyond
  the cache's limits than it kept keys for. A key now lasts for as long as
  its layout is held, whatever the number of keys and of frames that do not
  ask for it, while the keys together fit in `max_held_key_bytes`, 4 MiB by
  default. Beyond that limit layouts are still shaped again when asked for.
  A long document can reach it: the keys of a document of 1.1 MiB of text
  with highlighted code took 11.1 MiB. Raise the limit for such documents
  with `App::text_layout_cache_limits`. The cache keeps no reference of its
  own to these layouts, so their memory is freed with their last holder as
  before.
  This changes a default. The keys of held layouts were part of the 32 MiB
  the cache may use and are now 4 MiB on top of it, so the cache is bounded
  by 36 MiB where it was by 32 MiB. When the keys take more than their
  limit, the cache forgets the keys of layouts that are gone and then the
  least recently used ones, and a layout whose key was forgotten is shaped
  again when asked for.
- `TextLayoutCacheLimits` sets how much the layout cache of a text system
  keeps: `max_entries` and `max_bytes` for the layouts it keeps alive on its
  own, and `max_held_key_bytes` for the keys of layouts it gave up while a
  widget or a frame still held them. An application sets them on its builder
  with `App::text_layout_cache_limits`, which `Application` has too, so that
  they hold from the first frame on. `Runtime::text_layout_cache_limits`
  reads them and `Runtime::set_text_layout_cache_limits` changes them for a
  runtime that is built. `TextSystem::layout_cache_limits` and
  `TextSystem::set_layout_cache_limits` do the same for a text system used on
  its own. The defaults are the limits the cache had: 4,096 layouts, 32 MiB
  and 4 MiB. New limits take effect at the next layout the cache takes in,
  and lower ones evict then.

### Runtime measurements

A layout pass that reaches a long rich document no longer costs the document
its text again.

| Workload | 0.9.0 median | Unreleased median |
| --- | ---: | ---: |
| Forced layout of an unchanged document of 1,024 paragraphs | 1.64 ms | 0.44 ms |
| Forced layout of a document of 6,000 blocks after two frames without a layout | 151.93 ms | 6.19 ms |

These are local [`sui-bench` runtime measurements](crates/sui-bench/README.md#fixtures-and-mutations)
of the `streaming-document` fixture with the `relayout` and
`relayout-after-idle` mutations, on Windows x86-64 with an AMD Ryzen 9 7950X.
Each is the median of three runs of 400 and of 60 layouts. Timing starts with
the request for the layout and includes accessibility output. GPU rendering
and presentation are excluded. The change to the layout cache alone brings
the second workload to 19.99 ms. In the `held_lookup` workload of the
`text_layout` bench, asking for one of 6,000 held layouts again takes 0.3 to
0.4 microseconds where it took 46.

## [0.9.0] - 2026-12-26

SUI 0.9.0 adds custom WGSL drawing, shader effects on live widgets and
shape-aware picking for canvas editors. Try the [CRT monitor](https://sinomo-lab.github.io/sui/?demo=crt)
to edit text through a curved screen.

Scrolling, editing long documents and rebuilding a widget tree each frame
take less CPU work. Custom widgets that rely on every paint callback or
on absolute window coordinates may need changes.

### Upgrading from 0.8.2

- Update the SUI crates together to `0.9.0`. The minimum Rust version is
  now 1.92, up from 1.90.
- SUI now reuses clean widget output and skips offscreen painting by
  default. Review [custom widget invalidation and painting](https://github.com/sinomo-lab/sui/blob/v0.9.0/docs/api/custom-widgets.md#reusing-output-and-skipping-offscreen-paint)
  if your widget reads untracked state, depends on global position or
  needs to paint outside the viewport.
- Read `WidgetPod::bounds()` at run time. It now includes the current scroll
  displacement and is no longer a `const fn`.
- If you pass textures or other GPU objects between your code and SUI,
  update your direct `wgpu` dependency to 31. Linux webview integrations
  that use GTK types directly should use `gtk` 0.19 with Wry 0.58.
- Handle `DrawCustomShader` in exhaustive matches on `SceneCommand` or
  `sui_bindings_core::PaintCommand`. The scene command's optional input
  holds the child scene in the same logical coordinates.
- Handle `DragPayload::Files` in exhaustive matches. A custom window root
  using the per-file events should mark `ExternalFileHovered` handled to
  accept a drop. Existing `DragDropHost` callbacks do this automatically.
- Explicit layer translation and scale now move input, accessibility and
  IME geometry along with the pixels. Remove any manual compensation.
  Nested drawing transforms now apply the child's transform first and
  the parent's last, matching arrangement.

### Desktop file drops

Windows, macOS and Linux (X11 and Wayland) can route native file drags to
individual widgets. `DropTarget::on_file_drop` receives the ordered selection
and a point relative to the target. Use `highlight(true)` for feedback or
`on_drag_over` for a custom insertion guide. Scroll views follow drags at
their edges. The demo's **Drag and drop** board shows where the filenames
will land. Python and Node expose `on_file_drop` and `onFileDrop`.

### Custom shaders

Rust widgets can draw WGSL with `PaintCtx::draw_custom_shader`. Wrap a
child in `ShaderEffect` to sample its pixels while keeping its input,
focus and accessibility behavior. The renderer reuses clean inputs when
only uniforms change. Run `cargo run -p sinomo-ui --example crt --release`
to see both APIs. Python and JavaScript expose `Shader.wgsl` for custom
painting and `shader_effect` or `shaderEffect` for a live child.

### Hit testing and coordinates

- Override `Widget::hit_test_region` or `child_hit_test_region` to give a
  widget and its descendants independent shapes. Misses pass through to
  lower widgets before event dispatch.
- Match a visual warp with `ShaderEffect::coordinate_map` or
  `WidgetPod::arrange_mapped`. The CRT demo uses both directions of the
  curvature map for its live editor. See [shader input](https://github.com/sinomo-lab/sui/blob/v0.9.0/docs/api/shaders.md#match-input-to-a-warp).
- Query the current presentation with `Runtime::hit_test`,
  `window_to_widget` and `widget_to_window`. Python and JavaScript widgets
  can also apply an affine transform, mask input or supply a coordinate map.
- Rotated and sheared rectangles, gradients and clips keep their orientation
  through retained layers. On the web, pointer coordinates stay aligned
  when a browser reports CSS dimensions for a high-density canvas.
- The vector editor keeps its rotation grip aligned with its target at
  every zoom. The node editor respects custom widget hit regions and
  positions ports, edges and selection grips using the displayed node.
  Use [`node_hit_region`](https://github.com/sinomo-lab/sui/blob/v0.9.0/docs/api/node-graphs.md#picking-custom-shapes)
  to give a whole node kind a custom input shape.
- Rust editors can use [`CanvasPath`, `CanvasPlacement` and
  `CanvasSpatialIndex`](https://github.com/sinomo-lab/sui/blob/v0.9.0/docs/api/widgets-and-layout.md#picking-objects-on-a-canvas)
  to draw and pick objects in a shared canvas. The graph reuses edge
  outlines and finds node and edge candidates in one grid traversal.
- Graph step offsets and corner radii scale with zoom in both direct and
  retained painting. Partial marquee selection detects crossings between
  curve samples.

### Custom widgets and painting

Containers can arrange children through their pods and call
`child.paint(ctx)`. Layout, hit testing and accessibility still cover
offscreen widgets. Scroll views share a content origin when possible.

- Use current bounds when handling input, painting and producing semantics.
  Return `true` from `Widget::depends_on_global_position` if moving the
  widget changes its layout, drawing or semantics beyond a translation.
  This also keeps position-sensitive descendants up to date inside a
  moving layer. For just a position-dependent accessible name, return
  `SemanticsReuse::Exact` from `Widget::semantics_reuse`.
- Return `true` from `Widget::paint_when_offscreen` for required paint
  callbacks or unbounded drawing. If only some positions need an overhang,
  implement `Widget::can_skip_paint` to check the ink against the viewport.
  Expose children through both widget visitors so the runtime can respect
  their bounds, layers and opt-outs.
- Observe changing data or explicitly invalidate the affected widget.
  For an untracked getter call `sui::mark_output_untracked()` while producing
  the output. Return `false` from `Widget::supports_output_reuse` to opt the
  subtree out of caching. This is independent of offscreen culling.
- To export a complete scene, use `ctx.with_full_paint(|ctx| child.paint(ctx))`
  or `.viewport_paint(false)` on a `Stack`, `Grid`, `Flex` or
  `RichDocumentView`. These options keep rendering clips in effect.

### Layout, rendering and accessibility

- Flex and grid layouts skip redundant measurements. Use
  `Grid::natural_cell_widths(true)` for unbreakable content such as groups
  of controls. Leave it off for wrapping text or when cells must fit
  narrow columns.
- Appending to a rich document preserves measurements for unchanged
  blocks. Scrolling reuses text layouts and glyph data. To propagate
  movement through each child explicitly, set
  `ScrollView::local_content_layout(false)`.
- Replacing part of a widget tree preserves clean sibling output. Building
  a fresh tree each frame also benefits from smaller controls and reuse of
  short text measurements and allocation capacity.
- The renderer batches uploads with draws and renders full SDR frames
  directly to the swapchain. On Android, first-frame pipeline compilation
  overlaps initial layout.
- Hosts can share read-only accessibility snapshots with
  `Runtime::render_shared` and use `Runtime::refresh_semantics_only` when
  the accessibility tree is the only pending update. Older snapshots
  remain valid across frames.

### Runtime measurements

The same single-label edit took less time both when keeping the grid
and when rebuilding all its widgets. Scrolling and appending text also
benefited from reusing layout and painting work.

| Workload | 0.8.2 median | 0.9.0 median |
| --- | ---: | ---: |
| Edit one label in a retained grid of 384 control groups | 0.69 ms | 0.43 ms |
| Apply the same edit and rebuild the entire grid | 2.03 ms | 1.17 ms |
| Scroll a flat stack of 1,024 labels | 0.85 ms | 0.27 ms |
| Append to a document starting with 1,024 paragraphs | 7.17 ms | 0.31 ms |

These are local [`sui-bench` runtime measurements](https://github.com/sinomo-lab/sui/blob/v0.9.0/crates/sui-bench/README.md#fixtures-and-mutations)
on Linux x86-64 with an Intel Core i9-12900H. Each median covers 1,920
updates across 12 paired runs. Timing starts with the mutation and
includes accessibility output. GPU rendering and presentation are
excluded.

### Fixes

- On X11, enabling an input method when a window gains focus no longer
  suppresses ordinary typing. Composition starts with the first preedit.
- In the browser, clicking a text field that supports Copy places the
  caret. Dedicated copy controls still activate on click.
- The native renderer waits for background pipeline compilation to finish
  before releasing the graphics device. This prevents a shutdown race
  when an application exits immediately after its first frame.

## [0.8.2] - 2026-12-22

Scroll views reuse painted rows, dotted grids take one draw command, and
brush strokes can update a small region of a canvas. Switching themes now
refreshes text colors in bare fields. Toggling line wrapping keeps the first
visible document line in view.

### Upgrading from 0.8.1

Update the SUI crates together to `0.8.2`.

- If you match `WidgetShader` exhaustively, add an arm for
  `WidgetShader::DotGrid { .. }`. The shader draws the repeating dots in
  `CanvasGridStyle::Dots`, including the grid behind a node graph.
- If a custom widget returns `true` from `Widget::supports_output_reuse`,
  the runtime can now move its painted output without calling `paint`.
  Draw relative to the widget's bounds. If the drawing depends on its
  absolute position in the window, return `false` (the default).

### Widgets and themes

- `FloatingWorkspace::scroll_bar_colors` and
  `FloatingWorkspace::scroll_bar_colors_with_theme` set the colors of the
  scroll bars that appear when a view overflows its frame. Previously, those
  bars always used the workspace's theme.
- `VirtualScrollView::overscan_fraction` sets how much content stays active
  above and below the viewport. The default remains 0.75 viewport heights on
  each side. The widget book uses 0.25 to keep fewer offscreen stories active.
- Custom widgets can use `ctx.inherited_shared::<T>()` to share an `Rc<T>`
  snapshot of an inherited value such as a theme. The same observation rules
  apply as for `ctx.inherited::<T>()`.

### Performance

- `ScrollView` and `VirtualScrollView` can move unchanged rows by whole
  device pixels without repainting them, even as a virtual view measures
  newly visible rows with estimated heights. Both views opt into output
  reuse unless a reader supplies their theme. Widgets that paint under
  their own transform still repaint when they move.
- A widget in `LayerCompositionMode::Scroll` can request measurement,
  arrangement or a partial repaint and keep the output of children that
  only moved. A full repaint still paints the whole subtree. Requests from
  rows that the view does not draw no longer force a full window repaint.
- The renderer can offset existing geometry on the GPU when every point
  moves by the same whole number of device pixels. It rebuilds geometry
  under transforms and path clips, and where content crosses the edge of
  a stationary clip.
- Rebuilding a widget subtree reuses text layouts for unchanged labels,
  along with storage for layout, painting and accessibility. The renderer
  skips offscreen paths and text before building draw packets. Repeated
  reads of an observed value no longer scan the widget's subscriptions.
- After the first frame, the native renderer prepares the widget shader and
  gradient pipelines in the background. On native targets,
  `LayoutContext::prepare_emphasis` lets an application start matching fonts
  for headings and emphasized text before they appear.
- `PixelCanvas` packs and uploads the bounding rectangle of an edit when
  the texture holds the previous revision. A new texture, a skipped revision
  or a change of compositing source still needs the full image. Exports
  always include the whole bitmap. `RegisteredImage::with_rgba8_region`
  makes the same kind of update available for RGBA8 images without mipmaps.
- On Windows, SUI sends AccessKit just the changed nodes and text runs when
  the accessibility tree is stable. Changes to focus or tree structure still
  trigger a full update.

In the [December 21 web demo tests](docs/plans/rendering-performance-plan.md#web-retest),
the 95th percentile of frame callback time while painting with a brush fell
from 16.83 ms to 2.46 ms on one machine. The same tests showed no consistent
improvement in frame cadence for the widget book or the animation demo.

### Fixed

- The renderer redraws text when only its color changes. A field with
  `FieldAppearance::Bare` could keep its old text color after a theme change.
  Layouts that differ only in color still share the shaped text and the
  same `TextLayoutId`, but now have distinct versions.
- Scrolling keeps transformed children aligned with their parent. Zooming a
  child no longer scales the distance it moves during a scroll.
- Layout and paint use the last animation frame's presentation time even
  after the scheduler goes idle. The demo's tab strip now settles into its
  final position without waiting for another input event.
- `TextSurface` keeps the first visible document line and consistent line
  spacing when wrapping changes. Tall glyphs no longer shift the baseline
  or caret on lines that still fit in one row.
- `TextSurfaceStatus::visible_lines` includes partially visible document
  lines and excludes rows that only touch the viewport edge. The demo's
  **On screen** count follows the same rule with and without wrapping.

## [0.8.1] - 2026-12-20

A scroll bar takes colors of its own on the widget that shows it, and an
icon button, an action card, and a browser tab bar each gain a property that
used to need a theme remapped for the one widget. The facade's unused `Theme`
container is removed.

### Upgrading from 0.8.0

Update the SUI crates together to `0.8.1`.

`Theme`, `ThemeExtension`, and `ThemeExtensions` are removed from the `sui`
facade. Nothing in SUI read them: they were a container an application passed
to its own widgets by hand. Give a style value of your own to a window with
`Window::provide`, or to part of one with `Provide`, and read it in a widget
with `ctx.inherited::<T>()`. A `DefaultTheme` goes to a window or to a
`ThemeScope` the same way. See
[Style Values of Your Own](docs/api/themes-and-resources.md#style-values-of-your-own).

### Themes

- The theme belongs to the built-in widgets, and the
  [crate guide](docs/crate-architecture.md) now says so: the runtime carries
  inherited values by type and names no theme, and `DefaultTheme`,
  `ThemeScope`, and the widgets that read them live in `sinomo-ui-widgets`.
  An application that draws with its own widgets can leave the theme alone,
  and a widget library adds style values by providing types of its own.
- `ScrollBarColors` gives a scroll bar colors of its own: the track, the
  thumb at rest, under the pointer and while it is dragged, and the thumb's
  outline. A field left unset keeps following the theme, and the alpha of a
  color scales the opacity the bar draws that part at. `ScrollBar::colors`
  sets them on a bar, and `ScrollView`, `VirtualScrollView`, and
  `VirtualList` take them for their bars with `scroll_bar_colors`. `Table`
  and `VirtualTable` have the same setter; they draw the thumb alone, so
  `thumb` is the field they use. The `colors_with_theme` and
  `scroll_bar_colors_with_theme` forms make the colors from the widget's
  theme and follow it. Until now the only way to recolor one view's scroll
  bars was to give the view a theme with remapped palette roles.

### Widgets

- `IconButton::size_with_theme` makes the button's size from its theme, such
  as `|theme| theme.metrics.touch_target_size`, and follows the theme.
- `ActionCard::without_chevron` leaves out the chevron and the space kept for
  it, and `ActionCard::without_accent_rail` leaves out the rail along the
  leading edge.
- `BrowserTabBar::min_tab_width` sets the narrowest a tab may be in place of
  the theme's minimum tab width, so a bar in a narrow pane can let its tabs
  shrink further.

## [0.8.0] - 2026-12-16

This release makes `Flex` lay out the way CSS flexbox does, which moves some
existing layouts, and lets a theme or any other value be given to part of a
window with `ThemeScope` and `Provide`. Widgets choose the pointer cursor,
rich documents lay out nested lists and tables and take a style sheet, and a
`VirtualScrollView` can measure only the children near its viewport.

### Upgrading from 0.7

Update the SUI crates together to `0.8.0`.

`Flex` follows CSS flexbox more closely, and four of the changes move
existing layouts.

- **Children stretch by default.** `align_items` defaults to
  `Alignment::Stretch` and `align_content` to `FlexAlignContent::Stretch`.
  Both were `Start`. To keep a row or column as it was, add
  `.align_items(Alignment::Start)` to each `Flex`, `FlexStyle`, `row![]`, and
  `column![]` that does not set `align_items`, and
  `.align_content(FlexAlignContent::Start)` to each wrapping one that does not
  set `align_content`. Python and JavaScript rows and columns stretch their
  children too; pass `align_items="start"` or `alignItems: "start"` to keep
  them as they were.
- **`Stretch` no longer fills a depth that the parent left free.** A row or
  column with `Alignment::Stretch` was as deep as its parent allowed. It is
  now as deep as its deepest child unless the parent sets its depth. Where a
  column should still fill the width it is offered, have the parent set that
  width: stretch the column in a parent `Flex`, or put it in a `Stack` with
  `Alignment::Stretch` or in a `SizedBox`.
- **A minimum or maximum on a `FlexItem` is a limit, not a starting point.**
  An item that grows or shrinks starts from its basis and is then held within
  its `min_*` and `max_*`. Three `FlexItem::flex(1.0)` panes in a row 900
  wide are 300 each when one has `min_width(200.0)`. Before, the minimum gave
  that pane a head start of 200 over the others.
- **Long content shrinks in proportion to its length.** An item sized by its
  content, such as `FlexItem::new()`, takes the size its content asks for
  with no limit as its basis, where before that size was capped at the length
  of the flex. Two labels in a row too narrow for both used to share it
  equally; now a label with three times the text takes three times the room.
  To keep an item from shrinking below what it needs, give it a `min_width`
  or `min_height`; to share a row equally, give the items
  `FlexItem::flex(1.0)`.

Widgets now choose the pointer cursor, which needs two things of Rust code.
Code that builds a `WindowCursorState` as a struct literal needs the new
`icon` field. A widget that hands its `Widget` methods to another widget it
owns directly, rather than through a child pod, forwards `cursor_at` and
`capture_cursor_at` as well, or the inner widget's cursor is not shown.

Baseline alignment adds to the layout types:

- `Alignment` has a new `Baseline` variant. A `match` on `Alignment` without
  a wildcard arm needs an arm for it; containers that do not align by
  baseline treat it as `Start`.
- `FlexLineLayout` has a new `baseline` field, which code that builds one as
  a struct literal must set.
- `flex_layout` and `flex_layout_with_probes` take measure callbacks that
  return any `Into<FlexItemMeasure>`, and `arrange_flex` takes a slice of
  them. Callbacks that return a `Size` and slices of `Size` work unchanged;
  code that names the callback type with a turbofish adds the return type.
- A widget that hands its `Widget` methods to another widget it owns
  directly, rather than through a child pod, forwards `first_baseline` as
  well, or a row aligned by baseline aligns it by its bottom edge.

Notifications and rich documents add to types that Rust code may build or
match by hand:

- `TransientNotification` has two new fields, `tone` and `icon`, which code
  that builds one as a struct literal must set.
- `RichListItem` has two new fields, `depth` and `number`, and
  `RichDocumentRenderContext` has a new `style` field. Code that builds
  either as a struct literal must set them.
- `RichDocumentBlockKind` has a new `Table` variant. A `match` on it without
  a wildcard arm needs an arm for it.

### Layout and state

- Rust `sui::row![]` and `sui::column![]` build flex containers from child
  widgets. Use `use sui::{row, column};` to call them by their short names.
- `TextInput`, `TextArea`, `PasswordInput`, and `DateTimeInput` can bind their
  edit buffers to a `Signal<String>` with `bind_value`.
- TypeScript infers the scalar type of `State` and checks widget writebacks.
  Code that intentionally stores several types can declare a union, such as
  `new State<number | string>(0)`. JavaScript `state.update(fn)` transforms
  the current value in UI queue order on both Node and WebAssembly.
- A `Flex` that does not wrap aligns its children within its whole depth.
  `align_items` and `align_self` with `Center`, `End`, or `Stretch` now place
  a child in a row or column that is deeper than its content. Before, they
  placed it within the depth of the deepest child, which left the children at
  the start of a flex that a parent had made deeper. `align_content` places
  the lines of a wrapping flex and no longer moves the one line of a flex that
  does not wrap.
- A flex line resolves growing and shrinking the way CSS resolves flexible
  lengths. When items shrink and one reaches its minimum, the others shrink
  further to make up for it, so the line fits where it can. Before, the line
  overflowed by what that item could not give.
- A `Flex` whose parent leaves its main size free makes room for the content
  of items that grow from a set basis, such as `FlexItem::flex(1.0)` and
  `FlexItem::fill()`. Before, such an item was given no room there: a label
  with `flex(1.0)` in a row sized by its content was laid out at zero width.
- `Flex` children stretch across their line unless `align_items` says
  otherwise, and the lines of a wrapping `Flex` share its spare depth unless
  `align_content` says otherwise, as in CSS. A stretched child is as deep as
  its line: the deepest child's depth, or the depth of the flex where a
  parent sets it.
- A `FlexItem` flexes from its basis, with `min_*` as a floor and `max_*` as
  a ceiling on the result. An item sized by its content takes that content
  size as its basis even where a limit holds the item to less or more.
- The basis of a `Flex` item sized by its content is its max-content size,
  the size its content asks for with no limit along the main axis, as in CSS.
  Items that are too long for the flex shrink in proportion to that size, so
  two long labels in a row keep the share of it that their texts have. A
  child that takes all the room it is offered has the room the flex may take
  as its basis, and a flex sized by its children is still no longer than its
  parent allows.
- A `Flex` arranged at the size it was measured at places its children where
  that measure put them. Before, it resolved their sizes a second time from
  the sizes the first pass gave, which moved children when an item that
  grows from its content shared a row with one that grows from nothing.
- `Alignment::Baseline` lines up the first baselines of the children of a
  row `Flex`, as CSS `align-items: baseline` does, through `align_items` or
  `FlexItem::align_self`. The line is as deep as its baseline group reaches
  above and below the shared baseline, and a child without a baseline is
  aligned by its bottom edge. Down a column, and in `Stack`, `Align`, and
  `Grid`, it places a child as `Start` does. Python `align_items="baseline"`
  and JavaScript `alignItems: "baseline"` select it for rows, columns, and
  flex items.
- `Widget::first_baseline` reports how far below its top edge a widget's
  first baseline lies at a given size, and `WidgetPod::first_baseline` and
  `SingleChild::first_baseline` ask a child for it after measuring it.
  `Label`, `Link`, `RichText`, `Button`, `TextInput`, and `TextArea` report
  the baseline of their text; `Padding`, `SizedBox`, `Align`, `Background`,
  `SemanticRegion`, `CursorRegion`, `Tooltip`, and `FocusScope` report their
  child's; `Stack` that of its first child with one; and `Flex` that of its
  first line's baseline group or else of its first child, as in CSS. A custom
  widget that paints text gets the baseline to report from
  `Paragraph::first_baseline`, `text_line_baseline`, or
  `ElidedLine::baseline`.
- `FlexItemMeasure` carries an item's size and first baseline into
  `flex_layout`, `flex_layout_with_probes`, and `arrange_flex`, and
  `FlexLineLayout::baseline` reports the baseline a line's baseline group
  shares.
- A widget can provide values to every widget under it. `Provide::new(value,
  child)` provides a value of any type to a subtree, `WindowBuilder::provide`
  provides one to a whole window, and a custom container provides them by
  returning an `InheritedValues` from `Widget::provides`. A widget reads the
  nearest value of a type with `ctx.inherited::<T>()` in measure, arrange,
  paint, semantics, or an event handler. A value provided from a `Signal` can
  change: the widgets that read it are measured or painted again, and no
  others.
- A provided value can be made from the value of the same type provided
  above it. `Provide::map(|above| .., child)` does it for a subtree, and
  `InheritedValues::with_derived` for a custom container. The function gets
  `None` where nothing above provides a value. The value follows the one
  above it: when that changes, the widgets that read the value are measured
  or painted again, and no others.

### Themes

- `ThemeScope` gives a theme to every widget under it, and
  `WindowBuilder::provide(theme)` to every widget in a window. The built-in
  widgets, the node graph's among them, take the theme of the nearest scope,
  then the one their window provides, then `DefaultTheme::default()`. A scope
  inside another themes its part of the interface, such as a dark sidebar in
  a light window. A theme set on a widget with `theme` or `theme_when` still
  wins, for that widget and the parts it builds.
- `ThemeScope::new` and `WindowBuilder::provide_from` take a
  `Signal<DefaultTheme>`. Setting the signal measures and paints again the
  widgets that read the theme, and no others, and leaves the retained tree in
  place. A live theme no longer needs a `theme_when` reader on every widget
  and a window-wide invalidation.
- `ThemeScope::map(|theme| .., child)` gives a subtree a theme made from the
  theme above it: the nearest scope's, or the window's, or the default theme.
  `ThemeScope::map(|theme| theme.with_size(ControlSize::Small), toolbar)`
  shows a toolbar with small controls in whichever theme it is put under. The
  scope follows the theme above it, and the widgets under it stay in place
  when that theme changes, with their focus and the text being edited.
- A custom widget reads the theme it inherits with `ctx.theme()`, from any
  context (`ThemeContext`). `WidgetTheme` gives it what the built-in widgets
  have: a theme or a reader set on the widget, and the inherited theme
  otherwise.
- A style, a fill, or a color can be made from the theme a widget resolves.
  `Label::text_style_with_theme`, `Label::color_with_theme`,
  `Label::text_with_theme`, `Icon::color_with_theme`,
  `Background::brush_with_theme`, `Image::background_with_theme`,
  `SectionLabel::color_with_theme`, `ColorSwatch::color_with_theme`,
  `BrushPreview::spec_with_theme`, and `RichText::document_with_theme` take
  a function of the theme. `Background::from_theme`,
  `ColorSwatch::from_theme`, and `RichText::from_plain_text_with_theme`
  build a widget from one. The function receives the theme set on the
  widget, or else the one the widget inherits, so a caption, a panel fill,
  or a muted icon follows a `ThemeScope` with no theme reader of its own. A
  label or a background keeps what it painted until its theme changes, and
  rich text is laid out again when it does. A swatch and a brush preview
  report the value made from the theme, and a swatch hands it to
  `on_press`. The `_when` setters still read their closure each time the
  widget paints.
- `Background` and `RichText` have `theme` and `theme_when` setters, for the
  theme a brush, a document, or the color of a selection comes from.
- `RichText::plain` takes the body style of the theme the widget resolves,
  where it took the default theme's. A `RichText` draws its selection in the
  theme's selection color, as a `Label` does, where it drew a fixed blue, and
  `RichText::selection_color` still sets another. A `BrushPreview` with no
  spec draws its brush in the accent of its theme.
- `Window::provide` and `Window::provide_from` give a value, such as a
  theme, to every widget of a window built with the facade, as the
  `WindowBuilder` methods do.
- Python `theme_scope(child, theme)` and JavaScript `themeScope(child,
  theme)` give a `Theme` to a widget and everything under it, in place of the
  app's theme. Scopes nest and the nearest one wins. The widgets follow the
  handle: a change to it is posted to the UI queue and lays out and paints
  the whole window again, as a change to the app's theme does. A scope given
  the app's handle follows the app.
- The demo application takes its themes from scopes. One `ThemeScope` at the
  root of the window follows the theme select, the widget book has one for
  its own theme switch, and the theme editor's preview and each HDR theme
  mode card have one for the theme they show. Its widgets set no theme, and
  its own widgets read `ctx.theme()` or keep a `WidgetTheme`. Its pages make
  the text styles, fills, and colors they take from the theme with the
  `_with_theme` setters, so a theme change lays out and paints only what
  follows the scope. A widget book story is built once and keeps what was
  typed or chosen in it when the theme is switched. A specimen shown at a
  control size stands under a `ThemeScope::map` of that size, and a story
  sets a theme on a widget only to show another theme.
- A theme set on a `FloatingWorkspace` reaches the views added before it was
  set, their close buttons and scroll bars included.
- A `VirtualList` measures its rows again when a new theme changes the row
  padding or the estimated row height. Rows that had scrolled out of view
  kept the heights of the old theme, which left the scroll thumb off by a
  little.

### Overlays

- Notifications can show what kind of news they are.
  `TransientNotification::tone` adds a dot in the tone's color ahead of the
  title, and `TransientNotification::icon` replaces the dot with an icon in
  that color. Python's `NotificationCenter.notify` takes `tone` and `icon`, and
  JavaScript takes them in the notify options. Rust code that builds a
  `TransientNotification` as a struct literal needs the two new fields.
- A notification is as tall as its text, with the same space above and below
  at every text size, so a title on its own is centered. At the default size
  a title-only notification is 42 tall instead of 48.
- `NotificationHost::show_inline()` lays notifications out in flow as a
  pinned stack, for galleries and documentation. The widget book uses it, so
  its notification examples scroll with the page instead of floating over it.

### Docking

- A `DockWorkspace` splitter is drawn as a hairline instead of a bar. The strip
  that takes the pointer is as wide as before, and the line is accented while
  the pointer is over it or drags it.

### Text

- `TextParagraphStyle::indent` keeps space clear before every line of a
  paragraph. Lines wrap that much sooner and begin that much further in, from
  the left, or from the right in a right-to-left paragraph. Hit tests,
  selection, and measurement follow.
- The text layout cache drops the layouts that changing text leaves behind.
  A counter, a column that reflows, or a field being typed into makes a new
  layout in every frame that nothing asks for again, and these stayed until
  the cache reached its limit of 32 MiB. Once the cache holds more than
  4 MiB, each new frame now drops the layouts that none of the last sixteen
  frames used. In the web demo the animation page holds 53 MiB of memory
  where it grew to 83 MiB. `TextSystem::begin_frame` counts the frames; the
  runtime and the renderer call it, and a `TextSystem` used on its own keeps
  layouts up to its limits unless it is called.
- A registered font keeps the bytes it is given. `RegisteredFont::from_bytes`
  and `try_from_bytes`, and so `register_font_bytes`, copied them into a new
  allocation, which had a large font in memory twice while it was registered.
  A WebAssembly module never returns that memory: the web demo, which
  registers 26 MiB of fonts, holds 39 MiB once it has started where it held
  51 MiB. `RegisteredFont::shared_bytes` and `ResolvedTextFace::shared_bytes`
  are deprecated, since what they return is now a copy. Borrow the bytes
  with `bytes`, or clone the font or the face, which shares them.

### Widgets

- `IconButton` can change its icon. `set_icon` replaces it in place, so the
  button keeps its focus and its hover and press state, and `icon_when` reads
  it each time the button is drawn. An action can now confirm itself by
  turning its icon into a check mark.
- `ListView::appearance(ListAppearance::Plain)` draws a list without a surface
  of its own: no border or fill, rows flush with the list's edges unless it is
  given padding, and a rounded fill on the selected or hovered row in place of
  the edge-to-edge fill and accent bar. Python `list_view(...,
  appearance="plain")` and JavaScript `listView(..., { appearance: "plain" })`
  select it.
- `Spinner` turns: the bright end of its ring moves round one dot at a time,
  once a second. It stands still when the motion preference rules movement
  out.
- The pointer cursor shows what is under it. Text fields, editors, and text
  that can be selected show the text cursor, links show the pointing hand, and
  `SplitView` dividers, dock splitters, the corner of a floating dock panel,
  and the edges of `VirtualTable` columns that can be resized show resize
  cursors. `CursorRegion::new(CursorIcon::Pointer, child)` gives any widget a
  cursor. A custom widget chooses one by implementing `Widget::cursor_at`,
  or `Widget::capture_cursor_at` for a point it takes before its children do.
  `CursorIcon` names the shapes as CSS does, and a host reads the shape to
  show from `WindowCursorState::icon`. Python and JavaScript widgets show the
  same cursors. `cursor_region(child, cursor)` and `cursorRegion(child,
  cursor)` give a widget one, named by its CSS keyword such as `"pointer"` or
  `"col-resize"`, and an app driven through `App.start()` reads the keyword
  of the cursor to show from `running.cursor()`.
- `VirtualScrollView::estimated_item_heights` makes the view measure only the
  children near its viewport. The closure it takes gives the height of every
  other child from the child's index and its last measured height. Item
  offsets, the scroll range, and the scroll bar then include estimates and
  settle as children are measured. The view keeps its place while they do,
  and `ScrollState::scroll_to_item` still brings an item to the top. Without
  the call the view measures every child, as before. The demo's widget book
  uses it, and builds a story when the page first shows it, so the book opens
  without building and measuring every story.

### Rich documents

- `RichDocumentView` draws list bullets, numbers, and checkboxes in a column
  beside the item text. Lines that an item wraps to start under its first
  line, and the items of a numbered list line up. The markers are no longer
  part of the selectable text: a selection that spans list items still copies
  them, and a selection inside one item copies only the item's text.
- A code block ends on its last line instead of an empty one, and has rounded
  corners with its language and copy labels on the same surface as the code.
  The copy action still copies the code as written.
- Nested lists keep their nesting. A list and the lists inside its items are
  one block; a nested item moves in by a column for each level and shows a
  bullet for its level. Before, nested items were flattened into their parent
  and the items after a nested list became plain paragraphs. `RichListItem`
  has two new fields, `depth` and `number`, which code that builds one as a
  struct literal needs to set.
- A list interrupted by another block, such as code inside an item, continues
  after it as a new list block that keeps the numbering.
- Struck text (`~~like this~~`) is drawn with a line through it. Before, the
  style was parsed and then not shown.
- A code block's copy control answers the pointer: it highlights under it,
  darkens while pressed, copies when the press is let go of over it, and
  reads "Copied" for a moment afterwards. Before, it was a label that copied
  on the press with nothing to show for it.
- Markdown tables are parsed into `RichDocumentBlockKind::Table`, a new
  variant that exhaustive matches on the block kind need to handle. The view
  lays a table out in columns of body text under a heavier header row.
  Columns are as wide as their cells need and follow their alignment, cells
  wrap when the table would not fit, and a table with more columns than fit
  scrolls sideways. A selection copies the cells a tab apart. Before, the
  cells of a table ran together in one paragraph.
- `RichDocumentView::style` sets a document's typography and spacing with a
  `RichDocumentStyle` made from the view's theme: the text of paragraphs,
  headings, quotes, code, and list markers, what strong, emphasized, linked,
  and inline-code text change, the gap between blocks, the space above
  headings, and the spacing of tables. `RichDocumentStyle::article` is the
  look a view has had and still has by default.
  `RichDocumentStyle::compact` keeps headings near body size, for a chat
  message or a note in a side panel. `RichDocumentRenderContext` has a new
  `style` field for block renderers, which code that builds the context by
  hand needs to set.
- Python and JavaScript set a document's style with the `style` option of
  `rich_document_view` / `richDocumentView`: `"article"`, `"compact"`, or a
  style that names a preset and changes part of it. Python builds one with
  `RichDocumentStyle`, `RichTextStyle`, `RichHeadingStyle`, and
  `RichSpanStyle` and their keyword arguments; JavaScript passes a
  `RichDocumentStyle` options object. A style sets the text of the body,
  quotes, code, list markers, and each heading level, the space above
  headings, what strong, emphasized, linked, inline-code, and table-header
  text change, and the gaps between blocks and in tables. A color is a `Color`
  or the name of a theme color, and what the style leaves out is made from the
  view's theme, so the document follows a theme that changes.

### Browser

- A web app started with `App::run()` or `App::run_with_handle()` reports a
  renderer that cannot start, or an error the app stops with, to the page. The
  error is a rejected promise with no handler, which the browser logs and
  reports in an `unhandledrejection` event. It was written to the console only,
  so a page could not tell that the app had not started.
- The web demo's loading screen shows such a failure in place of "Starting…".
  For a browser with no WebGPU adapter it says that the demo draws with WebGPU,
  ahead of the renderer's message.
- A page can ask for the semantic node list less often with
  `window.__suiSnapshotNodeIntervalMs`. While the nodes keep changing, as on
  every frame of a scroll or an animation, the app sends a list at most once
  per interval, and the newest list always follows within that time. A page
  that sets no interval receives every list that differs, as before.
- The web demo's accessibility mirror updates once the content has been still
  for a moment, and at least twice a second while it keeps moving. It was
  updated on every frame in which a node moved, so a scroll or an animation
  rewrote the mirror sixty times a second. A window that is being resized
  moves the mirror on the same schedule, where every frame of the resize
  rewrote it too. Automation and debug modes still follow every frame.
- A web app's memory grows a megabyte at a time. The allocator grows a
  WebAssembly memory by the 64 KiB page it is short of, and a browser takes
  about as long over each growth whatever its size, so a frame that needed a
  megabyte more paid for sixteen of them. Each frame now makes sure of a
  megabyte of free memory before it starts.

### Testing

- Code that hands a `UiHandle` to a worker thread can be tested without a
  window. `UiHandle::from_runtime` returns a handle for a runtime built with
  `App::build`, posting to the same queue a platform host drains, and
  `Runtime::process_commands` delivers what was posted.
  `TestApp::ui_handle` returns one for the app under test, which receives
  what was posted whenever it processes queued work, such as in
  `run_until_idle`. Posts from one thread arrive in the order they were
  made, and a handle that outlives its runtime discards what it posts.
- `UiHandle` is available without the `desktop`, `web`, or `mobile` features,
  and `sui::prelude` exports it with any feature set.

## [0.7.1] - 2026-11-30

Dock tabs can now move between a workspace and other drag-and-drop widgets.
Captured pointer moves share one layout pass per frame, and popovers stay
open while their content has keyboard focus.

### Upgrading from 0.7.0

Rust applications that use the built-in widget icons should add
`sinomo-ui-tabler` and install `sui_tabler::TablerIconSet` on the app.
Replace calls to `IconGlyph::tabler_icon()` with
`sui_tabler::icon_for_toolkit_name(glyph.name())`. The Python, Node.js,
and web bindings install Tabler automatically.

### Docking

- Dragging a dock tab is an ordinary drag whose payload is
  `DockPanelId::drag_payload()`, and a `DockWorkspace` docks any drag with
  that payload dropped on it. `DockWorkspace::drag_scope` shares the scope
  with other widgets: a `Draggable` with the payload drags a panel in, such as
  one that is not shown, and a `DropTarget` receives a tab dragged out.
  `on_tab_drag_start` and `on_tab_drag_end` report the workspace's own tab
  drags, and `drag_preview(false)` leaves the preview to a `DragDropHost`.
- A tab dropped on another widget's drop target leaves the workspace's layout
  as it was. Escape cancels a tab drag.
- `DockWorkspace::lone_tab_header(false)` hides the tab header while the
  workspace shows exactly one docked panel and no floating group.
- `DockWorkspaceState::observe_snapshot` reports each change of the layout.
- Bindings: `dock_workspace` / `dockWorkspace` take `lone_tab_header` /
  `loneTabHeader` and `drag_scope` / `dragScope`, the `DragScope` its tab
  drags run in. In that scope, `draggable` with `dock_panel` / `dockPanel`
  drags a panel into the workspace, and `drop_target` / `dropTarget` with
  `on_dock_panel_drop` / `onDockPanelDrop` receives the id of a tab dragged
  out. A drop target without that callback refuses dock panel drags.

### Drag and drop

- `DropTarget::on_hover_dwell` reports a drag that has rested on the target,
  once per visit, for targets that open while something is held over them.
  Bindings: `drop_target` / `dropTarget` take `dwell_seconds` /
  `dwellSeconds` and `on_dwell` / `onDwell`.
- `BrowserTabBar` takes part in drag and drop: `drag_scope`, `tab_drag` to
  give tabs a payload so they can be dragged, `tab_drop` to let tabs take
  drops, and `on_tab_drop_dwell` for a drag resting on one tab.

### Performance

- A move of a captured pointer no longer lays the window out before it is
  routed. A drag that changes layout on every move, such as a dock or split
  view divider, is laid out once per frame however many pointer events arrive
  in between.

### Icons

- The widget library carries no icon art and no longer depends on
  `sinomo-ui-tabler`. An application installs an icon set, and widgets draw
  each `IconGlyph` from it by name:
  `App::new().icon_set(sui_tabler::TablerIconSet)`, or
  `sui_tabler::install()`. Without a set, widgets draw simple shapes for
  their own chrome, such as chevrons, the check and the close cross, and
  nothing for other icons. The set is per thread, so tests that inspect icons
  install one.
- `IconSet`, `install_icon_set`, `clear_icon_set`, `has_icon_set` and
  `PaintCtx::paint_icon` are the icon set API. `IconGlyph::name()` is the name
  a glyph is looked up by, and `IconGlyph::Named` asks for any icon of the
  installed set by the set's own name.
- `IconGlyph::tabler_icon()` is removed. `sui_tabler::icon_for_toolkit_name`
  maps a glyph's name to its Tabler icon.
- The Python, Node.js and web packages install Tabler themselves.

### Widgets

- `ListItem::leading_painter` leads a row with an icon the caller draws, in
  the row's icon rectangle and leading color, so a list can use an icon set
  from outside the toolkit.
- `ListView::scrolls(false)` makes a list a plain column of rows: it never
  offsets them and leaves the wheel to the container it is laid out in.
- The default `popover_padding` is smaller: 1.5, 2 and 2.5 spacing units for
  the compact, comfortable and touch densities, so a popover that holds a list of
  rows frames them as closely as a menu does.
- A status badge shorter than a line of control text draws its label at the
  largest smaller text size that fits, so a placement badge in a short table
  row no longer clips its label.
- `BrowserTabBar::on_tab_secondary_press` reports which tab a secondary press
  landed on, for a context menu around the bar.

### Overlays

- A press in the margin around an open `Popover`, where its shadow is drawn,
  reaches the control it lands on instead of being taken by the popover.
  `Widget::layer_hit_test` lets any widget with a floating layer say which of
  its painted area takes the pointer.

### Focus

- `Widget::focus_within_changed` reports keyboard focus entering or leaving a
  widget's subtree.
- `Popover` stays open while focus is anywhere in its surface and closes when
  focus leaves it. Escape from its content returns focus to the trigger.

## [0.7.0] - 2026-11-18

This release lets docking workspaces add, close, and reorder panels at
runtime, in Rust, Python, and JavaScript. It also replaces the bundled Lucide
icons with Tabler Icons and fixes table scroll bars and node graph layering.

### Upgrading from 0.6

- Update the SUI crates together to `0.7.0`.
- Replace `sinomo-ui-lucide` (`sui_lucide`) with `sinomo-ui-tabler`
  (`sui_tabler`), which is versioned with the workspace. `LucideIcon` becomes
  `TablerIcon` with Tabler's icon names, and `IconGlyph::lucide_icon()`
  becomes `tabler_icon()`. Built-in `IconGlyph` variants keep their names.
- `DockFloatingGroup::bounds` is relative to the workspace instead of the
  window. A layout saved from a workspace that did not start at its window's
  origin shifts by that offset.

### Docking

- `DockWorkspaceState::add_panel`, `remove_panel`, and `update_panel` change
  the panels of a mounted workspace. `DockPlacement` chooses where a new panel
  appears, and `DockWorkspace::panel_builder` creates its widget.
- `DockPanelOptions` gives a tab an icon, a close button, an unsaved-changes
  marker, and a minimum content size that splits and floating groups respect.
  `with_panel` and `push_panel` accept either a title or options.
- `DockWorkspace::on_close_request` decides whether a closed tab is hidden,
  removed, or kept open.
- Dragging a tab along a group's header reorders it, and
  `DockWorkspaceState::dock_tab` does the same from code. A tab dropped on
  another group's header lands at the pointer instead of splitting the group.
- `DockWorkspaceSnapshot::retain_panels` drops panels that no longer exist
  from a saved layout. The new `serde` feature of `sinomo-ui` and
  `sinomo-ui-widgets` serializes snapshots.
- Python and JavaScript expose the same API: `DockPanelOptions`,
  `DockPlacement`, the new `DockState` methods, `DockLayout.retainPanels`, and
  the `panelBuilder` and `onCloseRequest` options of `dockWorkspace` (snake
  case in Python).
- A workspace inside a scrolling ancestor, or away from its window's origin,
  keeps its tab headers, splitters, and floating groups with its panels.

### Icons

- The bundled icons are Tabler Icons 3.50.0 outline icons, under MIT, instead
  of Lucide.

### JavaScript

- The JavaScript package is published to npm as `sinomo-ui`, replacing the
  unpublished name `@sui/ui`. `npm install sinomo-ui` installs a prebuilt
  addon for Linux (x64 and arm64, glibc 2.28 or newer), macOS (Apple silicon
  and Intel), or Windows x64, so Node apps no longer build from source.

### Fixed

- `Table` and `VirtualTable` scroll bars respond to the pointer: drag the
  thumb, or press the track to move it there.
- A node graph paints each node's connection handles, labels, selection ring,
  and resize handles with that node, so a node stacked above covers them and
  takes their pointer hits.

### Performance

- Text measurement, painting, and rendering repeat less work in each frame.

## [0.6.1] - 2026-11-01

This release lets event handlers open URLs, adds file and folder dialogs on
Android, scrolls text that overflows text fields and code blocks, makes touch
taps more reliable, and can elide labels that don't fit.

### Upgrading from 0.6.0

- Update the SUI crates together to `0.6.1`. `sinomo-ui-lucide` stays at
  `1.47.3`.
- Struct literals of `FileDialogSelection` need `folders` (or
  `..Default::default()`), and those of `ActionTilePaint` need
  `text_overflow`.
- Building the browser package needs `wasm-bindgen-cli` 0.2.130.

### Rust

- Added `EventCtx::open_url`, which opens a URL in the default browser or the
  app registered for its scheme on desktop, Android, and the web. Call it from
  any handler, such as a `Link`'s `on_open_with_ctx`; links still open nothing
  on their own. `LocalUrlOpenerBackend` records the URLs a test opens.
- A `UrlPolicy` decides which URLs open. The default allows only absolute
  `http`, `https`, and `mailto` URLs, so untrusted Markdown cannot launch
  local files or other protocol handlers. Install another with
  `App::url_policy`, extend the default with `UrlPolicy::allows_by_default`,
  or allow everything with `UrlPolicy::allow_all`.
- `NativeFileDialogs` works on Android 8.0 and later through the system
  document picker. Files chosen there have no `path` and are read and written
  through their document providers.
- Folder dialogs return `PlatformFolder` handles in
  `FileDialogSelection::folders`, which list, find, and create entries without
  a filesystem path, on desktop, Android, and in browsers with
  `showDirectoryPicker`.
- `TextInput`, `PasswordInput`, and `DateTimeInput` scroll text wider than the
  field to keep the caret in view, instead of pinning the caret over hidden
  text. Editable semantics report the offset as `scroll_x`, and read-only text
  keeps the field's `text_style`.
- Sideways touch drags on a wide `RichDocumentView` code block pan the code
  instead of selecting text, and clicks in a code block scrolled by the wheel
  now land under the pointer.
- A tap that moves focus off an editor keeps the soft keyboard up until the
  finger lifts, so the relayout no longer moves the tapped button away. Touch
  presses on `Button` and `IconButton` are judged by where the button was when
  the finger went down.
- Added `ElidedLine` and `paint_text_line_elided`, which end text too wide for
  its line in "…". `SegmentedControl`, `BrowserTabBar`, and `ActionTilePaint`
  take a `text_overflow` option: `TextOverflow::Ellipsis` elides labels
  instead of clipping them, and `SegmentedControl` then widens the segments
  that need it.
- Added `ActionTileGeometry`, which `paint_action_tile` now returns, with
  `ActionTileGeometry::height` for the height a tile needs.
- Updated dependencies, including PyO3 0.30, napi 3.16, resvg 0.49, and
  wasm-bindgen 0.2.130.

### Python and JavaScript

- Added `open_url(url)` (`openUrl`), which can serve as a link's `on_open`
  (`onOpen`), with `set_url_policy` (`setUrlPolicy`) and
  `url_allowed_by_default` (`urlAllowedByDefault`) to choose which URLs open.

## [0.6.0] - 2026-10-30

This release makes the JavaScript package async and runs it in browsers on a
WebAssembly build, removes the APIs deprecated in 0.4, and makes small-change
frames much cheaper, down to redrawing only what changed on every platform.

### Upgrading from 0.5

- Update the SUI crates together from `0.5` to `0.6`, and `sinomo-ui-lucide` to
  `1.47.3`, which bundles the same Lucide 1.47.0 icons for the `0.6` family.
- Clear 0.5's deprecation warnings before updating: each names its
  replacement, and 0.6 removes the deprecated APIs.

### Breaking changes

- Removed the APIs deprecated in 0.4. Code without deprecation warnings is
  unaffected; the replacements are:
  - Types: `Modal` → `Dialog`, `Drawer` → `SideSheet`, `BusyIndicator` →
    `Spinner`, `ComboBox` → `Select`, `SpinBox` → `NumberInput`,
    `MultilineTextInput` → `TextArea`, `Divider` → `Separator`, `DataGrid` →
    `Table`, `PathBar` → `Breadcrumb`, `ResizablePane` → `SplitView`, and the
    `CanvasAppearance`, `CanvasRulerAppearance`, `PixelCanvasAppearance`, and
    `ColorPickerAppearance` aliases → their `*Colors` types. The unused
    `Style` struct is gone.
  - Builder methods: `spacing` → `gap`, `line_spacing` → `cross_gap`,
    `radius` → `corner_radius`, `disabled()` → `enabled(false)`,
    `appearance` → `colors`, `shown` → `open`, `collapsed()` →
    `expanded(false)`, `without_border()` → `show_border(false)`,
    `content`/`with_content`/`with_child` → `child` or `item`,
    `activate_with_content` → `activate_with_child`, `subtitle` → `detail`,
    `TreeItem::children` → `items`, `Select::expanded` → `open`,
    `Icon::label` and `Image::label` → `semantic_name`, and the checked-state
    names `on`, `on_when`, `selected`, `on_toggle`, and
    `on_select` → `checked`, `checked_when`, and `on_change` (and
    `on_select_with_ctx` → `on_change_with_ctx`). `FloatingStack::theme`,
    which had no effect, is gone.
  - Accessors and setters: `child()` → `child_pod()`, `items`/`items_mut`/
    `item`/`set_item` on `Flex` → their `flex_*` names, `is_on`/`is_selected`
    → `is_checked`, `set_on`/`set_selected` → `set_checked`, `is_shown`/
    `set_shown` → `is_open`/`set_open`, `label()` → `current_label()`,
    `color()` → `current_color()`, `TextInput::name()` → `accessible_name()`,
    and `state()` on workspaces → `shared_state()`.
  - `dynamic(fallback, reader)` constructors → `new(fallback)` with
    `text_when`, `label_when`, or `document_when`; `Label::style` and
    `style_when` → `text_style` and `text_style_when`;
    `RebuildOnChange::new` and `new_observable` → `key_when` and `key_from`.
  - `register_builtin_icon_resources` is gone; built-in icons need no
    registration.
  - `RadioButton::on_select`, which fired on every activation, has no
    replacement; `on_change` reports only actual changes.
- The JavaScript package `@sui/ui` is now ESM and async-first, and needs
  Node.js 20.19 or newer (CommonJS code can still `require` it):
  - `App.run()` returns a promise and runs on Node's event loop instead of
    blocking; pass `{ onReady(ui) { … } }` instead of calling
    `App.runWithHandle`.
  - `UiHandle.post`, `callLater`, `callEvery`, `Timer`, and `UiTaskQueue` are
    gone; Node's own timers and promises work while the app runs.
  - `UiHandle.showFileDialog(options)` returns a promise instead of taking a
    callback.
  - Widget factories are `lowerCamelCase` only; `PascalCase` functions such
    as `Button` are no longer exported.
  - `RunningApp.windowId(index)` is now `windowHandle(index)`.

### JavaScript

- Added a WebAssembly build of the same API for browsers, built with
  `cargo xtask web build` and loaded through the package's `browser` export
  condition. `App.run({ canvas })` draws on a canvas sized to its container.
- Callbacks may be `async`, and their errors and rejected promises go to
  `setErrorHandler` (by default `console.error`) without stopping the app.
- Added `app.once(name)`, `state.changed()`, `state.changes()`, and
  `running.idle()`, and `App.run` and listeners take an `AbortSignal`.
  Subscriptions are disposable with `using`.
- Builders chain; `Point`, `Size`, `Rect`, and `Color` have `equals` and
  `toString`; added `Color.rgba`, `Color.black`, `Color.white`, `version`,
  and `RunningApp.saveScreenshot`.
- Added `app.fontUrl(url)` and `FontHandle.family` (also in Python). Invalid
  font data now fails at registration.
- Fixed `rebuildOnChange`, which rendered nothing, and custom widget `event`
  callbacks that return nothing, whose context requests were dropped. A
  virtual table's string `selected` state now receives string keys.
- Added a `node:test` suite that runs on both the addon and the WebAssembly
  build.

### Python

- The sdist places the license file at its root, as its metadata declares,
  and the release workflow checks each sdist before uploading it.
- The examples open interactive windows with `App.run()` instead of printing
  snapshots.

### Rust

- Added `DesktopPlatform::start_pumped`, `PumpedDesktop`, and
  `App::start_pumped_with_handle` to drive the desktop event loop from another
  framework's loop, and `DesktopPlatform::start_web`, `with_web_canvas`, and
  `App::start_web_with_handle` to run on a chosen browser canvas.
- Fonts can be WOFF or WOFF2. Added `RegisteredFont::try_from_bytes` and
  `RegisteredFont::family_name`; `font_bytes` and `register_font_bytes` now
  fail for data that is not a font.
- Fixed LCD text drawn in grayscale after a renderer without dual-source
  blending shared its text pipeline.
- On Windows, closing the last window no longer leaves it on screen until the
  process exits.
- Fixed `ContextMenu` panels misplaced after a parent measured them again, and
  `VirtualTable` viewport observers alternating between sizes forever.
- Touch input no longer opens tooltips.

### Performance

- Windows redraw only the regions that changed, and nothing when none did:
  browsers, HDR, and wide-gamut outputs through their persistent target, and
  native SDR windows through a persistent frame copied to the swapchain. The
  frame costs one window-sized texture, which `trim_memory` frees while the
  window has no surface.
- Scrolling and translating a retained layer is compositor-only, including
  content far from the origin, and text scrolling over a uniform background
  keeps its rasterized glyphs.
- Rectangular clips are applied in the scene shaders, and draws are reordered
  and merged across packets into cached groups, so the 1,200-widget controls
  grid goes from 1,201 to 22 draw calls per frame. Vertex and instance formats
  grow by 16 bytes each.
- Small-change frames skip most whole-tree and whole-scene work, and layout
  change detection is no longer quadratic in the number of widgets.
- On Android and in browsers, an unchanged window no longer presents every
  display frame. Desktop windows keep presenting so that variable refresh rate
  does not lower the monitor's refresh rate.
- Suspending a window, such as by backgrounding an Android app, keeps its
  retained scene, so resuming at the same size shows the existing frame. Added
  `WgpuRenderer::trim_memory` and `MemoryTrimLevel`, which hosts call on
  suspend and on the system's memory warning.
- Path clips use a `Stencil8` attachment discarded after each pass, saving
  tile-based mobile GPUs a write per clipped pass.
- The image texture cache expires textures unused for 2 seconds rather than
  120 frames, within a budget of 64 MB on mobile and 256 MB elsewhere.
- Release web builds use WebAssembly SIMD and run `wasm-opt -Os` (for the
  JavaScript package, when `wasm-opt` is installed or `WASM_OPT` is set). The
  demo module drops from 16.6 MB to 11.7 MB.
- Bundled and app fonts are shared with the text system instead of copied,
  per-widget phases read the clock only when `SUI_PROFILE_WIDGET_TIMINGS` is
  set, and JavaScript callbacks cross the WebAssembly boundary less often.
- Added `scroll-flat` and `scroll-retained` fixtures to `sui-bench`.

## [0.5.0] - 2026-10-08

This release publishes the Python binding on PyPI as `sinomo-ui`, brings its
API close to the Rust widgets and services, and makes callback errors,
Ctrl+C, and state-bound widgets behave correctly in Python and JavaScript.

### Upgrading from 0.4

- Update the SUI crates together from `0.4` to `0.5`, and `sinomo-ui-lucide` to
  `1.47.2`, which bundles the same Lucide 1.47.0 icons for the `0.5` family.

### Breaking changes

- The Python distribution is now `sinomo-ui` and the import package
  `sinomo_ui` (previously `sui-ui` and `sui`); use `import sinomo_ui as sui`.
- Python widget factories are `snake_case` only; the `PascalCase` aliases
  such as `sui.Button` are gone.
- Layout in the pass right after a window resize now uses the new viewport
  size instead of the previous one.

### Python

- Published on PyPI as `sinomo-ui`: abi3 wheels for CPython 3.10 and newer on
  Windows x64, macOS arm64 and x64 (macOS 11+), and Linux x64 and aarch64
  (glibc 2.28+), plus an sdist.
- Added `sinomo_ui.aio` with `AsyncRunner`, `run_on_ui`, and `file_dialog` to
  run asyncio coroutines beside the UI loop.
- Exceptions raised in callbacks are reported with their traceback through
  `sys.excepthook` or `set_exception_handler`; most used to be discarded.
- Ctrl+C stops `App.run()` with `KeyboardInterrupt`, and a callback raising
  `KeyboardInterrupt` or `SystemExit` stops the app and re-raises from
  `run()`. Added `UiHandle.request_exit()`.
- Value types such as `Point` and `Color`, and resource and window handles,
  compare and hash by value; common objects have readable reprs;
  `StateSubscription` is a context manager; and the package has
  `__version__`.
- `State` keeps `int` values as `int`, and `EventContext.request_paint()`
  works without a rectangle.

### Python and JavaScript

- Added `UiHandle.call_later` and `call_every`, `UiHandle.show_file_dialog`,
  app-level `clipboard_text` and `set_clipboard_text`, and `FocusController`
  with `focus_scope`. JavaScript gains `UiHandle.requestExit`.
- Added host-driven test helpers: `RunningApp.advance_time`,
  `settle_animations`, `frame_time`, `screenshot_png`, `save_screenshot`,
  `set_motion_preference`, and `within=` on semantic queries.
  `RunningApp.drain_ready_events()` now dispatches due timers and animation
  frames instead of discarding them.
- State-bound `dialog`, `popover`, and `tabs` follow later changes and write
  the user's changes back, and state-bound labels of buttons, checkboxes,
  switches, and radio buttons update in place.
- Widgets gained most of their Rust options: `enabled` on every control;
  `justify`, `align_items`, `wrap`, `flex_item`, and `spacer` for rows and
  columns; grid tracks and `grid_cell`; `tabs` panels; more `button`,
  `label`, and `dialog` options; `ListItem`; and `read_only`, `on_submit`,
  and `on_focus_change` on text fields.
- Added `ScrollController`, `rebuild_on_change(states, build)`, and
  `semantic_name` on labels and toggles.
- Bound `VirtualTable` as `virtual_table`, which realizes only the visible
  rows of a thread-safe, keyed `TableModel` and selects by row key.

### Rust

- Added `UiHandle::request_exit` and `CommandSender::request_exit` to end the
  event loop from any thread.
- Added `Tabs::selected_when`, and `label_when` to `Button`, `Checkbox`,
  `Switch`, and `RadioButton`.
- Added `FocusScopeState::request_focus` and re-exported
  `OsClipboardBackend`.

## [0.4.1] - 2026-10-04

This release adds observable background tasks, makes reactive updates and text
rendering cheaper, improves platform font rendering, and adds touch scroll
inertia.

### Highlights

- Added `Task`, `TaskState`, and `TaskHandle` for background work with
  progress, results, errors, cancellation, and stale-worker protection.
  `refresh` keeps the previous result visible while loading, and
  `TaskHandle::run` completes a task from a future.
- Added `batch` to coalesce notifications, `combine` and `combine_named` to
  derive values from two to four observables, and `changed().await` to wait
  for an observable to change.
- Added borrowed signal reads and in-place updates (`with`, `modify`,
  `mark_changed`) and `Arc` updates (`set_arc`, `modify_arc`). Selector clones
  share one source subscription and cached result.
- Clipped glyphs are skipped before rasterization, and grayscale glyphs get
  their own atlas pages, which use 4 MiB of GPU memory instead of 16 MiB on
  both the CPU and GPU.
- Text follows Windows ClearType and Linux fontconfig/Xft smoothing
  preferences, Linux and Android hinting is improved, and Android loads
  system fonts with bundled fallbacks.
- `ScrollView` and `VirtualScrollView` coast after touch flings and report
  every move through `on_offset_change`.

### Other changes

- Fixed open contours rendering as fans under Chrome's Vulkan WebGPU backend
  on some mobile GPUs, and made tooltip borders continuous around their tails.
- Menu keyboard shortcuts stay on one line.
- The web demo shows download progress and startup errors while it loads.
- Fixed concurrent selector updates losing changes.
- Updated accessibility, Python, Node, Wasm, and Linux dependencies.

### Compatibility and release notes

- Update the SUI crates together to `0.4.1`. `sinomo-ui-lucide` remains at
  `1.47.1`.
- Selector closures read signal values while the source is locked and must
  not write to that signal; debug builds panic with a message instead of
  deadlocking. Observers still run synchronously on the writing thread, or
  when a `batch` ends.

## [0.4.0] - 2026-10-01

This release refreshes the default theme, gives the built-in widgets one API
vocabulary, moves animation into the runtime with reduced-motion support, and
follows HDR and wide-gamut outputs.

### Highlights

- Refreshed the default themes: every palette role is derived in OKLCH from a
  few source colors, built-in controls are restyled, and shadows are exact
  Gaussian blurs that can sit behind, outside, or inside their box.
- Gave the built-in widgets one API vocabulary, documented in
  `docs/api/conventions.md`: every callback has a `_with_ctx` twin, state is
  set with `p`, `p_when`, or `p_from`, and layout, colors, children, and
  on/off flags use the same names everywhere.
- Moved animation into the runtime: `ctx.animate` drives `Motion` and
  `Progress` values with tweens or springs that keep their momentum when
  retargeted, retained layers animate without repainting, and
  `MotionPreference` follows the system's reduced-motion setting.
- Added `Presence`, `KeyedStack` with staggered changes, delayed transitions,
  and timeline ping-pong loops, delays, and markers.
- Tone mapping keeps hue and leaves SDR content alone, Display P3 colors reach
  wide-gamut outputs, HDR themes fall back to what the output can show, and
  apps can capture their own windows.
- `TextSurface` edits large wrapped documents and lays out right-to-left text,
  `paint_text` places wrapped text as a block, and `Paragraph` lays text out
  once to measure and paint.
- Drag and drop follows modifier keys, scrolls near edges, draws custom
  previews, and cancels on Escape; `ReorderableList` reorders from the
  keyboard.
- Node graphs gain labeled, colored ports with connection rules, undo and
  redo, copy and paste, and context menus.
- `TestApp` runs headless and in parallel by default and can simulate SDR,
  wide-gamut, and HDR displays.
- The widget book shows all 60 component stories on one page, and most demos
  are redesigned.

### Other changes

- `interaction_preview` pins hover, press, or focus visuals, and `show_inline`
  lays overlays out open in place, for documentation and screenshots.
- `Button::focus_on_press(false)` leaves focus where it is, and
  `window_command_dispatches_signal` reports a window's recent commands.
- Added `Surface::shadow`, `Surface::glow`, `ShadowBox`, `Color::oklch`,
  `Color::mix_oklab`, `Color::contrast_ratio`, and an OKLCH color picker mode.
- Added `FloatingWorkspace::transparent`, `FloatingViewConfig::closable`, and
  `Widget::hit_test_self`, which lets a container pass points through.
- Python and JavaScript widget parameters use the same names as Rust.
- Fixed linear gradients, focus rings around context menus and popovers,
  adaptive layouts taking focus on their first layout, and `Select`'s
  accessibility actions.

### Upgrading from 0.3

- Update the SUI crates together from `0.3` to `0.4`, and `sinomo-ui-lucide` to
  `1.47.1`, which bundles the same Lucide 1.47.0 icons for the `0.4` family.
- Renamed APIs keep their old names as deprecated aliases that name the
  replacement. The aliases will be removed in 0.5.
- These changes need code edits:
  - `ThemeColors` is a source model; the `base_*`, `*_content`, `accent`, and
    `neutral` fields are gone, and `error` is now `danger`.
  - Diagnostics moved to `sui::diagnostics`, the prelude is smaller,
    `sui::Padding` is the padding widget and insets are `sui::Insets`, and the
    `testing` feature is gone.
  - Every `_with_ctx` callback receives the `EventCtx` first.
  - `TabBar`, `Tabs`, and `SegmentedControl` return `Option<usize>` from
    `selected_index()`, and `read_only` takes a `bool`.
  - Single on/off builders take a `bool`: pass `true` to `fill_width`,
    `fill_height`, `fill_child_width`, `fill_child_height`, `single_line`,
    `destructive`, `separator_before`, `activate_with_child`, `appear`,
    `fit_on_first_layout`, and `TextCellPaint::numeric`.
  - `SizedBox::child(widget)` sets the child, and containers read theirs with
    `child_pod()`. `Link::url(url)` sets the URL; `Link::from_url` builds a
    link labeled with its URL.
  - `PaintCtx` can no longer request invalidations, and `paint_aligned_text`
    and `paint_single_line_aligned_text` became `paint_text` and
    `paint_text_line`.
  - Struct literals of `ShadowParams`, `FloatingViewSnapshot`,
    `WindowOutputDiagnostics`, `DragEvent`, `DragPreview`, and node-graph
    `Handle` need their new fields, and those of `LayerProperties`,
    `PlaybackState`, `FloatingViewConfig`, and `NodeGraphConfig` can end with
    `..Default::default()`. Exhaustive matches on `NodeGraphEvent` need the
    new variants.
  - Drag sources allow several `DropEffects`, and `allowed_effect` is the
    effect a drop takes when no key asks for another.
  - `CommandSender` and `UiHandle` sends return a sequence number, so a send
    used as a `()` expression needs a semicolon.
- These changes compile but behave differently:
  - Built-in controls are restyled, and a shadow's `blur` is now the CSS blur
    radius, so theme shadows match their CSS tokens and look different.
  - `Clamp` and `Reinhard` tone mapping keep hue and pass SDR content through
    unchanged.
  - `TestApp` runs headless unless a test asks for `live(true)` or
    `visible(true)`.

## [0.3.0] - 2026-09-26

This release adds application and editor surfaces, improves text quality and
retained rendering, and expands the source-built language bindings.

### Highlights

- Added the `sinomo-ui-nodes` graph-editor library: typed nodes, edges, and
  handles, controlled or uncontrolled state, custom node widgets, subflows,
  resizing, reconnection, per-element semantics, animated viewports,
  controls, and a minimap. The demo gains a node-editor workspace behind the
  default `nodes` feature.
- Added the optional `sinomo-ui-webview` crate for WRY-backed native child
  webviews with typed page, title, and IPC events and application-owned
  browser policy.
- Added retained docking workspaces, editor cursor grabbing and raw mouse
  motion, safe initial window placement, and GPU interoperability contracts.
- Added affine-transformed widget subtrees and widgets hosted in a `Canvas`,
  which scales their paint, input, semantics, and layout, with screen-space
  or custom zoom and touch pinch.
- Added provider-neutral image icons, bounded browser tabs, compact dialogs,
  and reserved scroll bar gutters.
- Text reuses shaping across layout widths, renders hinted, transformed, and
  LCD text more accurately, bundles Noto Sans Arabic and Hebrew fallbacks for
  the web and Android, and places the caret correctly across right-to-left
  runs.
- Rendering retains widget output, scene fragments, packets, and GPU buffers
  instead of preparing them again each frame, and GPU setup overlaps CPU
  startup.
- On Windows, SUI prefers compatible Direct3D 12 hardware. Native windows keep
  presenting and animating during move and resize loops, and focused VSync
  windows keep presenting so an idle UI doesn't lower a variable-refresh
  monitor's refresh rate.
- Fixed selector write-back deadlocks, bounded the text-layout and path
  caches, and made node-graph culling follow edge curvature.
- Added widget, frame, and text-flow benchmarks; the demo's FPS counter
  measures host frame cadence, and idle mouse motion no longer inflates
  frame-time readings.
- Expanded the source-built Python and JavaScript bindings for the newer
  widget and editor surfaces.
- Updated dependencies and bundled Lucide icons to 1.47.0, and restored Rust
  1.90 compatibility.

### Compatibility and release notes

- Update SUI crate dependencies together from `0.2` to `0.3`. Lucide keeps its
  independent `1.47.0` version and now depends on the `0.3` SUI family.
- Exhaustive event matches need `Event::RawMouseMotion` and
  `WindowEvent::Moved`, and struct literals of widget appearance and
  configuration structs, such as `ControlPalette`, need their new fields.
- Linux webview builds require the system WebKitGTK 4.1 development
  libraries.

## [0.2.1]

This release refines interaction behavior and rendering consistency across
widgets, overlays, demos, and accessibility surfaces.

### Highlights

- Added configurable clipboard ownership and a shared editable-text controller
  for consistent text editing, selection, and copy behavior.
- Added recursive context-menu submenus with collision-aware cascade placement
  and corrected activation lifecycle handling.
- Improved list and tree row padding, typography, drop-target feedback,
  slider updates, status badges, and pixel-canvas brush defaults.
- Stabilized accessibility roots, empty-state actions, focus behavior, and
  synchronous event processing in the test harness.
- Kept nested retained layers synchronized with dialog and popover opacity and
  translation animations.
- Expanded the theme editor and motion demo while preserving scroll state and
  preventing focus-ring clipping.

## [0.2.0]

This release expands SUI from a retained widget and rendering foundation into
a fuller application toolkit while keeping the facade renderer-neutral.

### Highlights

- Added dependency-tracked `Signal<T>` bindings, observable selectors,
  keyed subtree reconciliation, automatic pass invalidation, retained local
  state, and rebuild diagnostics.
- Added the `VirtualCollection` foundation and keyed `VirtualList`, windowed
  collection models, variable-height extents, anchoring, follow-end behavior,
  selection, keyboard navigation, row retention, and virtual table state.
- Added `RichDocumentModel` and `RichDocumentView` with incremental streaming
  Markdown, selection across blocks, code actions and highlighting, links,
  images, attachments, extensible structured blocks, cached layouts, and rich
  accessibility semantics.
- Added typed widget, window, and application command routing, lifecycle-owned
  controllers and subscriptions, scheduler-only wakes, application multicast,
  and command/invalidation traces.
- Added window-managed overlay policy for dialogs, popovers, menus, tooltips,
  command palettes, notifications, drawers, and bottom sheets, including
  collision-aware placement, nesting, modality, dismissal, and focus restore.
- Added resizable split state, responsive sidebars, master-detail navigation,
  adaptive views, container queries, grid, intrinsic content extents, wrapping
  toolbars, aspect ratio, safe areas, and retained layout transitions.
- Added a live application inspector covering semantics and accessibility,
  stable widget IDs and bounds, event routes, rebuild and invalidation reasons,
  scheduler work, virtual collection statistics, and paint damage.
- Reduced widget-construction and retained text-layout overhead, refreshed
  dependencies, and made overlay scroll bars compact until pointer hover.
- Corrected Android window and `wgpu::Surface` creation to follow
  `Resumed`/`Suspended`, retaining the runtime while native surfaces are absent.

## [0.1.0]

Initial public alpha release of the Rust workspace.

### Highlights

- Added a retained-mode application runtime with explicit measure, arrange,
  event, paint, and accessibility passes.
- Added a renderer-neutral scene model and a retained `wgpu` renderer with
  text, image, vector path, clipping, compositing, and color-management
  support.
- Added the built-in widget library, responsive layout primitives, editable
  text controls, data views, overlays, drag and drop, canvas surfaces, and
  Mesh light, dark, high-contrast, OLED, and touch themes.
- Added desktop integration for Linux, macOS, and Windows, plus alpha browser
  support and experimental Android support behind explicit facade features.
- Added deterministic headless testing, semantic locators, screenshot and HDR
  artifact support, AccessKit integration, and an accessibility-tree generated
  terminal UI.
- Added runnable facade examples, the widget-book demo, bundled Lucide icon
  resources, AVIF/HDR helpers, and architecture and API guides.
- Added a language-neutral binding core and source-built native Python and
  Node/Electron bindings with a generated, coverage-checked widget surface.

### Release boundaries

- The Rust API is pre-release and may change before `1.0.0`.
- Browser support is alpha, Android support is experimental, and native HDR
  output is currently strongest on Windows.
- The Python and Node/Electron packages are not part of this registry release;
  their source remains available in the repository for local builds.
- Browser JavaScript bindings, prebuilt Python wheels, prebuilt Node/Electron
  addons, custom WGSL, and zero-copy external-surface composition are not yet
  published or supported release surfaces.

[0.1.0]: https://github.com/sinomo-lab/sui/releases/tag/v0.1.0
[0.2.0]: https://github.com/sinomo-lab/sui/compare/v0.1.0...v0.2.0
[0.2.1]: https://github.com/sinomo-lab/sui/compare/v0.2.0...v0.2.1
[0.3.0]: https://github.com/sinomo-lab/sui/compare/v0.2.1...v0.3.0
[0.4.0]: https://github.com/sinomo-lab/sui/compare/v0.3.0...v0.4.0
[0.4.1]: https://github.com/sinomo-lab/sui/compare/v0.4.0...v0.4.1
[0.5.0]: https://github.com/sinomo-lab/sui/compare/v0.4.1...v0.5.0
[0.6.0]: https://github.com/sinomo-lab/sui/compare/v0.5.0...v0.6.0
[0.6.1]: https://github.com/sinomo-lab/sui/compare/v0.6.0...v0.6.1
[0.7.0]: https://github.com/sinomo-lab/sui/compare/v0.6.1...v0.7.0
[0.7.1]: https://github.com/sinomo-lab/sui/compare/v0.7.0...v0.7.1
[0.8.0]: https://github.com/sinomo-lab/sui/compare/v0.7.1...v0.8.0
[0.8.1]: https://github.com/sinomo-lab/sui/compare/v0.8.0...v0.8.1
[0.8.2]: https://github.com/sinomo-lab/sui/compare/v0.8.1...v0.8.2
[0.9.0]: https://github.com/sinomo-lab/sui/compare/v0.8.2...v0.9.0
