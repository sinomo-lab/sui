# Node graph editor

`sinomo-ui-nodes` is SUI's retained node-graph editor library. It provides an
observable graph document, an interactive `NodeGraph` widget, viewport
controls, and an optional minimap. Applications can use the default visuals or
paint node and edge bodies from their own typed data.

Add the separate package alongside the SUI facade:

```toml
[dependencies]
sui = { package = "sinomo-ui", version = "0.9" }
sui-nodes = { package = "sinomo-ui-nodes", version = "0.9" }
```

## Build a graph

Nodes and edges carry generic application data. Their identifiers and handle
identifiers are strings wrapped in dedicated types, preventing accidental
node/edge ID mixing.

```rust,no_run
use sui::prelude::*;
use sui_nodes::prelude::*;

let nodes = vec![
    Node::new("load", Point::new(40.0, 80.0), ())
        .label("Load image"),
    Node::new("preview", Point::new(340.0, 180.0), ())
        .label("Preview"),
];
let edges = vec![
    Edge::new("load-preview", "load", "preview", ())
        .handles("source", "target"),
];
let state = NodeGraphState::new(nodes, edges)?;

let graph = NodeGraph::new("Pipeline", state.clone())
    .config(NodeGraphConfig {
        fit_view_on_init: true,
        background_variant: BackgroundVariant::Dots,
        snap_to_grid: Some(Size::new(16.0, 16.0)),
        ..NodeGraphConfig::default()
    })
    .on_change(|change| println!("{change:?}"));

# let _ = graph;
# Ok::<(), sui_nodes::GraphError>(())
```

`NodeGraphState` is cloneable shared state backed by a SUI observable. A graph,
`NodeControls`, and `NodeMiniMap` built from clones of the same handle remain in
sync without rebuilding their widget instances:

```rust,no_run
# use sui_nodes::prelude::*;
# let state = NodeGraphState::<(), ()>::default();
let controls = NodeControls::new("Graph controls", state.clone());
let minimap = NodeMiniMap::new("Graph overview", state.clone())
    .pannable(true)
    .zoomable(true);
# let _ = (controls, minimap);
```

Place the companions beside the graph or in an application-owned overlay/dock
surface. Their appearance types are intentionally graph-specific rather than
adding specialized roles to SUI's global theme.

## Retained custom node widgets

Set `Node::kind` and register the corresponding factory with
`NodeGraph::node_type`. The factory receives a stable `NodeId` and a
`NodeSignal<N>`. SUI retains the resulting `WidgetPod` while the node remains
present, so editable fields, menus, focus, semantics, and other widget-local
state survive graph updates. Pointer events handled by a child do not start a
node drag; unhandled node-body events bubble back to the graph.

Node customization stays in the normal SUI widget system. A retained node can
compose `Image`, `Label`, vector/icon widgets, buttons, inputs, layouts, or an
application-defined widget exactly as it would outside a graph.

Nodes are fixed-size by default. `Node::content_sized(min, max)` measures the
retained widget with those constraints and publishes the resolved size back to
the graph state. `Node::resizable(true)` instead exposes eight selection resize
handles with optional size limits.

## Canvas-compatible surface and optional events

The graph background and world transform use SUI's paint-only `CanvasSurface`.
`Viewport::to_canvas` and `Viewport::from_canvas` preserve coordinates between
the xyflow-style graph transform and an unrotated `CanvasViewport`. Rotation is
intentionally rejected by the graph model, while Canvas itself supports affine
widget transforms.

Retained node widgets use true Canvas-style uniform scaling by default. Their
layout is measured once in stable flow units; zoom transforms the complete
subtree, including text, images, icons, controls, hit testing, and semantics.
`NodeGraph::node_zoom_behavior` and `NodeWidgetRegistry::with_zoom_behavior`
allow a node kind to remain screen-space or supply a custom Canvas transform.
With `CanvasZoomBehavior::ScreenSpace`, the top-left anchor follows the viewport
and the size stays in logical screen points. The graph places the node body,
selection outline, resize grips, ports, connected edges and accessibility
bounds using the same transform.

`NodeGraph` combines this surface with SUI's built-in graph interaction model.
Use `NodeGraphSurface` when rendering should be independent of those events.
It paints the same background, edges, overlays, semantics, and retained node
widgets, but does not interpret pointer, keyboard, or semantic actions. Child
widgets continue handling their own events normally.

Applications with a different event model can wrap `NodeGraphSurface`, call
`NodeGraphSurface::hit_test`, and mutate the shared `NodeGraphState` through
its public operations. `into_surface` and
`into_interactive` convert between the convenience editor and paint-only forms.

## Picking custom shapes

An arranged node widget can implement [`Widget::hit_test_region`](custom-widgets.md#hit-testing-and-coordinate-spaces).
The graph respects that shape when an event reaches the node body. To mask
the entire retained subtree, or define a region for a custom painter, use
`node_hit_region` on the graph or surface. A registry also accepts
`set_hit_region` and `with_hit_region`.

```rust
use sui::prelude::*;
use sui_nodes::prelude::*;

let dot = Node::new("dot", Point::new(20., 20.), ())
    .kind("round")
    .size(Size::new(100., 100.));
let state = NodeGraphState::<(), ()>::new(vec![dot], vec![])?;
let graph = NodeGraph::new("Diagram", state)
    .node_painter(|ctx, _, view| {
        let b = view.bounds;
        ctx.fill_rrect(b, [b.width() * 0.5; 4], Color::WHITE);
    })
    .node_hit_region("round", |_, bounds| HitRegion::ellipse(bounds));

let bounds = Rect::new(0., 0., 500., 300.);
assert_eq!(graph.hit_test(bounds, Point::new(24., 24.)), NodeGraphHit::Pane);
assert_eq!(graph.hit_test(bounds, Point::new(70., 70.)), NodeGraphHit::Node("dot".into()));
# Ok::<(), sui_nodes::GraphError>(())
```

The region resolver receives the node and its absolute flow rectangle,
including any parent offset. Keep the resolver pure. Each view can reuse
its result across queries. A registered region takes precedence for the
graph body and gates child input. It leaves drawing unchanged. Misses can
reach lower nodes and edges. Ports and resize grips keep separate targets.
Marquee selection uses the displayed bounding rectangle.

Use the graph or surface method with the bounds and pointer position from
the same event space. The standalone `node_graph_hit_test` function has
only a model snapshot and uses ordinary flow rectangles. It cannot see
widget factories, per-view transforms or custom hit regions.

## Controlled state and snapshots

`NodeGraphState::new` creates an uncontrolled state: interactions commit
directly. `NodeGraphState::controlled` creates a controlled state: interactions
send a complete proposed `GraphSnapshot` to the installed change handler, and
the owner accepts or replaces it with `replace_snapshot`.

The state API includes bulk node/edge replacement and addition, typed data
updates, deletion, incoming/outgoing and handle-connection queries,
intersection queries, subset bounds, coordinate conversion, center/zoom/fit
operations, and animated viewport transitions. `GraphDocument` is the
persistence-facing form without runtime caches or in-flight transitions.

Snapshots use a copy-on-write `Arc<GraphModel>` with separate node, edge,
viewport, and document revisions. `GraphSpatialIndex::query_indices(area)`
returns both node and edge indices in model order from one traversal of the
flow-space grid. The graph uses the same search for the viewport, pointer
targets and marquee candidates, then applies paint order for picking.
Changing a label, selection, or application data advances the document
revision and keeps the grid shared when the geometry stays the same.

The first precise edge query prepares an outline. Pan, zoom, selection and
reordering reuse that geometry. Changes to a route, either endpoint or an
ancestor's position invalidate affected outlines. Each view keeps separate
outlines for edges attached to independently transformed nodes. The
standalone [canvas picking APIs](widgets-and-layout.md#picking-objects-on-a-canvas)
are also available to custom editors. `ResizeDirection` re-exports
`CanvasResizeHandle`.

Step offsets and smooth-step corner radii use flow units. The route now
scales consistently when a selected edge switches between direct painting
and the retained layer. Stroke picking follows the rounded corners. Partial
marquee selection detects crossings between outline samples, and full
selection checks both endpoints.

Large imports can build the grid incrementally on the UI thread. Creation
resolves graph geometry once, and each `advance` call limits grid insertion to
the supplied item budget:

```rust,no_run
# use sui_nodes::prelude::*;
# let graph = GraphModel::<(), ()>::empty();
let mut builder = GraphSpatialIndex::builder(&graph, 0);
while !builder.advance(2_048).is_complete() {
    // Yield to the host event loop and continue on a later turn.
}
let snapshot = GraphSnapshot::with_spatial_index(graph, builder.finish());
let state = NodeGraphState::from_snapshot(snapshot);
# let _ = state;
```

Viewport culling is enabled by default. `NodeGraphConfig::culling_margin`
retains a screen-space overscan around the viewport. Culled widgets keep
their identity and state, but become inert and release focus and pointer
capture. They rejoin input routing when they enter that range. Set
`cull_offscreen` to `false` only when an application deliberately needs every
element mounted into those phases.

Large edge sets use a shared retained world layer by default. Eligible
unselected, unhovered, unlabeled edges cache their static paths and
markers in flow coordinates, then reuse the renderer packet while the viewport
changes. `retain_edge_world`, `retained_edge_world_min`, and
`retained_edge_world_max` control the policy; the default range is 256 through
4,096 edges. Smaller graphs avoid the fixed layer boundary, while larger graphs
fall back to viewport culling instead of retaining one oversized packet. Custom
edge painters always use the direct path. Edges attached to fixed-size or
custom-transformed nodes follow their displayed ports on the direct path.
Retained markers scale uniformly with the Canvas viewport.

Built-in animated edge particles use a separate repaint layer. Animation ticks
reuse the grid, nodes, labels, and static edge strokes; distance samples are
cached until geometry, viewport, or edge appearance changes. Particles use
analytic rounded rectangles instead of rebuilding curve paths as they move.
Fully offscreen animations stop requesting frames and resume when visible.
Custom edge painters retain their per-frame repaint behavior for animated edges.

Uniform custom-node groups are also emitted as shared flow-space layers once at
least 128 visible nodes participate. `retain_node_world` and
`retained_node_world_min` control that threshold. The widgets still paint through
the normal SUI lifecycle on every requested repaint, so external reactive state
remains correct; identical layer scenes reuse renderer packets across zoom and
pan. Screen-space and custom zoom behaviors stay on the direct path.

## Hierarchy and editing

`parent_id` makes a node position relative to a parent. Parent chains are
validated against missing parents and cycles. `NodeExtent::Parent` constrains
child movement to the parent, while `expand_parent(true)` grows and repositions
the parent as needed. Moving a parent automatically updates descendant absolute
bounds in the spatial index; deleting it cascades through descendants.
Negative `Node::z_index` values place container nodes below the edge layer;
non-negative nodes remain above edges. Node bodies and retained child widgets
are composited together in z/depth order, so selecting a parent does not paint
it over its descendants.

Selected resizable nodes expose constrained resize handles. Selected edges can
reconnect either endpoint according to `EdgeReconnectMode`. Every node and edge
also receives a stable generated semantic identity with focus, activate, and
delete actions, and keyboard Tab/Shift+Tab cycles graph elements.

## Interaction model

The default editor supports:

- pointer-wheel zoom anchored beneath the pointer, plus two-touch pinch zoom
  anchored beneath the gesture centroid;
- primary-button pane panning and middle/secondary-button panning;
- node selection and dragging, including optional grid snapping;
- auto-pan offsets captured node drags outside the canvas and clamps the full
  dragged group to the visible flow rectangle, so the cursor re-enters over it;
  reversing toward the canvas pauses auto-pan on that axis;
- Control/Command click multi-selection;
- Shift-drag marquee selection, with full or partial containment modes;
- source-to-target handle dragging that snaps to the nearest handle and
  shows, while dragging, which handles would take the connection;
- Backspace/Delete removal, Control/Command+A selection, arrow-key nudging,
  plus/minus zoom, Escape clearing, and Home fit-to-view;
- Control/Command+Z undo and Control/Command+Shift+Z or +Y redo, when the
  state keeps history;
- Control/Command+C, +X, +V, and +D copy, cut, paste, and duplicate;
- a context menu from a right-click that does not drag, or from the Menu key
  or Shift+F10;
- straight, step, and cubic Bézier edges with optional labels and end markers;
- smooth-step and simple-Bézier paths, configurable curvature and corner
  radius, start/end marker shapes, animated edge particles, explicit z-order,
  and draggable endpoint reconnection. Backward step and smooth-step edges
  prefer a free corridor between their source and target node bounds, then use
  a deterministic exterior side when the bounds overlap;
- pan-on-scroll, double-click zoom, edge-proximity auto-pan, and animated
  viewport transitions;
- shared fit-view, zoom, and interaction-lock controls;
- a viewport-aware, optionally pannable and zoomable minimap.

Every graph mutation is applied to `NodeGraphState`. The widget's `on_change`
callback additionally emits `NodeChange`, `EdgeChange`, connection, selection,
viewport, hover, click, drag, resize, and reconnect lifecycle events for
application controllers that need an editing journal or persistence boundary.

## Validation and customization

`GraphModel::new`, `add_node`, and `add_edge` reject duplicate identifiers,
dangling endpoints, missing typed handles, and disabled handles. Removing a
node cascades its incident edges.

Use `NodeGraph::connection_rule` for application rules such as typed ports,
preventing cycles, or one edge per input. The rule returns why it refuses a
connection:

```rust,ignore
let graph = NodeGraph::new("Pipeline", state).connection_rule(|connection, graph| {
    if creates_cycle(graph, connection) {
        return Err("That would make a loop".to_string());
    }
    Ok(())
});
```

While a connection is dragged, it snaps to the nearest handle within
`NodeGraphConfig::connection_radius`. Handles that would take it are ringed
and the rest dim; over one that refuses it, the line turns the danger color
and the reason shows beside the pointer. Dropping it there emits
`NodeGraphEvent::ConnectionRefused` with the reason. A reconnected edge is
checked against the graph without it, so a rule that allows one edge per input
lets an edge drop back where it was. `is_valid_connection` is the same with a
yes or no. Use `edge_factory` to construct application-specific edge data when
a user completes a connection.

## Typed connection points

`Handle::label` names a handle: the graph draws the name inside the node beside
the handle, and screen readers announce it with its node and connections.
`Handle::color` colors a handle in place of the graph's source and target
colors, and edges leaving a colored source handle take its color. Together they
show what type of value a port carries:

```rust,ignore
Node::new("mix", Point::new(340.0, 96.0), data).handles([
    Handle::target("a", HandlePosition::Left).offset(0.4).label("a").color(COLOR_PORT),
    Handle::target("t", HandlePosition::Left).offset(0.8).label("t").color(NUMBER_PORT),
    Handle::source("out", HandlePosition::Right).label("color").color(COLOR_PORT),
])
```

Set `NodeGraphConfig::handle_labels` to `false` for a node widget that draws
its own port names; the labels still name the handles for screen readers.

## Undo and redo

`NodeGraphState::with_history(limit)` keeps up to `limit` steps. Every edit is a
step: adding, removing, moving, resizing, connecting, and changing data,
labels, or styles. Selecting and panning are not, and neither are sizes the
graph measures for content-sized nodes. A drag or a resize is one step.
`undo` and `redo` restore the graph and keep the viewport; `history_observable`
follows how many steps each can take, for toolbar buttons.

Group several edits into one step with `undo_group`, or with
`begin_undo_group` and `end_undo_group` around an interaction. For edits that
arrive one at a time, such as typing a name or dragging a slider inside a node,
`merge_undo(key, ...)` merges each into the last step while the key stays the
same and nothing else is recorded:

```rust,ignore
slider.on_change(move |value| {
    state.merge_undo(format!("{id} opacity"), || {
        state.update_node_data(&id, |data| data.opacity = value as f32)
    });
});
```

In a controlled state, the proposals the owner accepts are the steps; undo and
redo replace the graph directly, returning to graphs the owner accepted.

## Copy and paste

`copy_selection` takes the selected nodes, their descendants, and the edges
between them; `paste_clipboard` adds them back at an offset with fresh ids, as
one undo step, selected as they were. A copied child whose parent was not
copied pastes into the same parent, or where it was if the parent is gone. The
state also keeps a clipboard of its own for `copy`, `cut`, `paste`, and
`duplicate`, which the keyboard shortcuts use; each paste lands a step further
from the last.

## Context menus

A right-click that does not drag, or the Menu key or Shift+F10, asks for a
context menu: the graph selects what it is for, if that is not selected, emits
`NodeGraphEvent::ContextMenu`, and calls `NodeGraph::on_context_menu` with the
target and where to open. A right-drag still pans. Open a SUI `ContextMenu`
around the graph from there with a `ContextMenuHandle`, listing what applies to
the target; when the menu closes, the graph has focus again for its shortcuts:

```rust,ignore
let menu = ContextMenuHandle::new();
let target = Rc::new(RefCell::new(NodeGraphHit::Pane));
let graph = NodeGraph::new("Pipeline", state).on_context_menu({
    let (menu, target) = (menu.clone(), Rc::clone(&target));
    move |ctx, hit, position| {
        *target.borrow_mut() = hit;
        menu.open_at(ctx, position);
    }
});
let editor = ContextMenu::new("Pipeline menu", graph)
    .handle(menu)
    .items_when(move || items_for(&target.borrow()));
```

`NodeGraphAppearance`, `NodeControlsAppearance`, and `NodeMiniMapAppearance`
own optional color overrides. Unset fields resolve from semantic `DefaultTheme`
roles on every paint. Nodes keep their normal fill on hover by default; set
`NodeGraphAppearance::node_hovered` to opt into a highlight. For data-dependent
visuals, `node_painter` and
`edge_painter` receive the typed model value plus screen-space geometry while
the editor retains hit testing and interaction behavior.

## Coordinate conversion and imperative state

`Viewport` uses the same three-part representation common to flow editors:
`x`, `y`, and `zoom`. It provides flow-to-screen and screen-to-flow conversion,
pointer-anchored zoom, visible-flow bounds, centering, and fit-view calculation.

The shared state exposes common imperative operations such as `set_viewport`,
`fit_view`, `zoom_by`, `set_node_position`, `add_node`, `add_edge`, and
interaction locking. State writes are equality-deduplicated and notify every
mounted SUI consumer.

## Comprehensive demo

The default development workspace includes a comprehensive example:

```bash
cargo run -p sinomo-ui-demo
```

Open `Node graphs`: a color lab. Color and number nodes feed Mix, Lighten, and
Contrast nodes, and Preview and Gradient nodes show the results, recomputed as
you drag a slider inside a node or rewire the graph. Ports are typed and
colored by type; the lab's rule refuses a number for a color, a loop, or a
second edge into an input, and says which. A toolbar adds nodes and undoes,
redoes, copies, pastes, duplicates, deletes, and restyles edges; right-clicking
a node, an edge, or the canvas opens a menu for it; an inspector renames the
selected node and shows what reaches each input, or restyles and animates the
selected edge; a minimap gives an overview; and a log follows what happened.
The demo keeps `nodes` as a distinct feature even though it is enabled by
default, so specialized builds can disable the dependency.

## Performance diagnostics

The ignored benchmarks are optimized diagnostic workloads, not
publication-comparable results. Run them serially on an otherwise idle system:

```bash
cargo test -p sinomo-ui-runtime transformed_widget_subtree_current_status_benchmark -- --ignored --nocapture
cargo test -p sinomo-ui-nodes node_graph_current_status_benchmark -- --ignored --nocapture
cargo test -p sinomo-ui-demo retained_node_graph_gpu_zoom_current_status_benchmark -- --ignored --nocapture
cargo test -p sinomo-ui-demo retained_edge_world_gpu_zoom_benchmark -- --ignored --nocapture
```

They cover 384 flat, independently transformed, and shared-transform widgets;
a 10,000-node/19,800-edge model with budgeted spatial-index construction;
384-node retained and painted zoom frames; and the complete runtime plus WGPU
renderer path. Each zoom workload asserts that viewport-only changes do not
remeasure retained widgets.

The edge-world diagnostic compares direct and retained rendering for 1,024
edges and reports runtime, renderer, packet-build, and path-command costs.

To profile the actual color lab, including its custom widgets and demo shell,
run this PowerShell command:

```powershell
$env:SUI_PROFILE_WIDGET_TIMINGS = '1'
cargo test -p sinomo-ui-demo --features sui-runtime/layout-diagnostics --lib small_node_demo_paint_profile -- --ignored --nocapture
```

This diagnostic uses a 1440 x 900 viewport and compares scheduled animation,
explicit graph invalidation, full-window repaint, and alternating wheel zoom.
It checks that animation wakes are delivered and that explicit invalidation
actually paints the graph. Reported widget timings include descendants; do not
sum ancestor and child times. Renderer timings measure offscreen CPU work and
submission, not GPU execution time or native presentation cadence. Grid dots
use analytic circle primitives to avoid constructing and processing a separate
curve path for every background mark.

The probe prints the GPU/backend and separates command finalization from total
submission time (`command_finish_us` is included in `submit_us`). Retained-state
updates and composition are also reported separately, so renderer overhead can
be distinguished from widget paint time. Keep backend and validation settings
the same when comparing revisions.

The GPU diagnostic also reports retained packet construction, analytic-path,
batching, upload, encoding, and queue timings. Set `SUI_NODE_BENCH_PROFILE=1`
and `SUI_PROFILE_WIDGET_TIMINGS=1` to include detailed runtime phase and widget
timings. Analytic geometry is cached on both CPU and GPU using
translation-normalized identity, so repeated edges and zoom levels avoid
re-flattening and buffer uploads.

The WGPU submission stage compacts transient geometry by pipeline before
upload: solid meshes use position/color vertices, images and custom shaders use
the shared compact format, and analytic or rounded/gradient quads use one
instance plus a static unit quad. Text instances retain full-precision position
and HDR color while packing normalized atlas UVs and discrete coverage flags.
`vertex_upload_avg_bytes` and `text_vertex_avg_bytes` in the GPU diagnostic
track the resulting bandwidth.

Visible-node ordering precomputes hierarchy depth and z/selection keys once per
node before sorting. Root nodes bypass ID lookup entirely, keeping flat graphs
from turning ordering comparisons into repeated model scans.
