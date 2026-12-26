# SUI JavaScript bindings

`sinomo-ui` brings SUI to JavaScript in two forms with one API:

- **Node.js and Electron**: a native addon (napi-rs) that opens desktop
  windows;
- **browsers**: a WebAssembly build that draws on a `<canvas>`.

Both run the app on the host's event loop, so `await`, timers, `fetch`, and
other I/O keep working while windows are open, and callbacks may be `async`.
The package is ESM with TypeScript declarations in `index.d.ts`. Node loads the
addon, and bundlers and browsers load the WebAssembly build, through the
`node` and `browser` export conditions.

The binding supports retained widget trees, host-driven rendering for tests,
JavaScript-owned custom widgets, accessibility semantics, renderer-neutral
paint commands, image and font resources, live theme handles, renderer/HDR
policy, and external-surface descriptors. The package is an alpha.

## Install

```bash
npm install sinomo-ui
```

The package needs Node.js 20.19 or newer. It holds the JavaScript, the
declarations, and the WebAssembly build; npm also installs the prebuilt addon
for the host from one of its optional dependencies:

| Platform | Package |
| --- | --- |
| Linux x64, glibc 2.28 or newer | `sinomo-ui-linux-x64-gnu` |
| Linux arm64, glibc 2.28 or newer | `sinomo-ui-linux-arm64-gnu` |
| macOS 11 or newer, Apple silicon | `sinomo-ui-darwin-arm64` |
| macOS 11 or newer, Intel | `sinomo-ui-darwin-x64` |
| Windows x64 | `sinomo-ui-windows-x64` |

On other platforms, such as musl-based Linux, build the addon from source.
Installing with `--omit=optional` leaves the addon out; the browser entry
point does not need it.

## Build from source

Building needs:

- Rust 1.92 or newer and Cargo;
- Node.js 20.19 or newer;
- for the addon: napi-rs CLI 3.x (`npm install --global @napi-rs/cli@3`), and
  for opening windows a desktop supported by SUI's `winit` and `wgpu` backends;
- for the browser build: the `wasm32-unknown-unknown` Rust target
  (`rustup target add wasm32-unknown-unknown`) and the `wasm-bindgen` CLI
  matching the workspace's `wasm-bindgen` crate
  (`cargo install wasm-bindgen-cli --version 0.2.131`).

From `crates/sui-js`, build the Node addon:

```bash
npm run build
```

It runs `napi build --platform --release`; the generated `.node` file stays
next to `index.js`, where the loader looks for it. From the workspace root,
build the browser module into `crates/sui-js/web/`:

```bash
cargo xtask web build --release
```

Both outputs are local build artifacts and are not committed.

## Open a window

```javascript
import * as sui from "sinomo-ui";

const count = new sui.State(0);

const app = new sui.App().window(
  new sui.Window("Hello from JavaScript").root(
    sui.column(
      [
        sui.label(count),
        sui.button("Increment", { onPress: () => count.update(n => n + 1) }),
      ],
      { gap: 8 },
    ),
  ),
);

await app.run();
```

`app.run()` opens the app's windows and returns a promise that resolves when
the app exits and rejects if it fails. Builders such as `Window.root()` and
`App.window()` return their object, so they chain. `run` takes options:

- `onReady(ui)` runs once the windows exist and receives the `UiHandle`. If it
  throws or rejects, the app exits and `run()` rejects with that error.
- `signal` exits the app when an `AbortSignal` aborts.
- `canvas` (browser only) is the canvas, or its element id, for the first
  window. It defaults to the element with id `sui-main-canvas`, or a new canvas
  filling the page. SUI keeps the canvas the size of its container: the
  closest ancestor with a `data-sui-resize-container` attribute, else its
  parent, else the viewport.

`ui.requestExit()` ends the app, `ui.emit(name, payload)` sends a message to
`app.on(name, listener)` listeners, and `await ui.showFileDialog(options)`
resolves with the chosen paths, or `null` when the user cancels. Browsers have
no native file dialogs, so there it rejects. One app runs at a time per
process or page.

On Windows, SUI raises the system timer resolution while an app runs, as
browsers do, so Node's timers can schedule frames at full rate.

## Callbacks, async work, and errors

Callbacks such as `onPress`, `onChange`, `state.watch`, and `app.on`
listeners may be `async`:

```javascript
sui.button("Load", {
  async onPress() {
    status.set("Loading…");
    const response = await fetch(url);
    status.set(response.ok ? "Loaded" : "Failed");
  },
});
```

A callback that throws, or whose promise rejects, does not stop the app: the
error goes to the handler set with `sui.setErrorHandler(handler)`, which logs
with `console.error` by default. Callbacks whose result SUI uses, such as a
`rebuildOnChange` builder, a `state.select` selector, or custom-widget
`measure` and `paint`, must be synchronous.

State changes made anywhere, whether in a timer, after an `await`, or in a
callback, update the windows that show the state.

## Run the examples

After building the addon, run these from `crates/sui-js`:

```bash
node examples/counter.js
node examples/custom-widget.js
node examples/external-surface.js
node examples/window.js
```

The first three render without a platform through `App.start()` and print
snapshot or event information; `window.js` opens a desktop window.

- [`counter.js`](examples/counter.js) covers `State`, built-in controls, an
  async callback, and rerendering.
- [`custom-widget.js`](examples/custom-widget.js) supplies JavaScript
  measurement, event, semantics, and paint callbacks.
- [`external-surface.js`](examples/external-surface.js) renders a CPU-RGBA
  texture through `ExternalSurface`.
- [`window.js`](examples/window.js) runs a window next to Node timers and an
  async callback.
- [`web/index.html`](examples/web/index.html) runs in a browser: after
  `cargo xtask web build`, serve `crates/sui-js` over HTTP (for example with
  `python -m http.server --directory crates/sui-js`) and open
  `/examples/web/index.html`.

## Widgets

JavaScript factories use `lowerCamelCase` and collect optional values in an
options object.

Interactive controls accept `enabled`, a boolean or a `State`. `column(...)`
and `row(...)` take `justify`, `alignItems`, and `wrap`. Children stretch
across a row or column unless `alignItems` says otherwise, as in CSS;
`alignItems: "baseline"` lines up the first baselines of the children of a
row. Wrap a direct child in
`flexItem(child, { grow: 1 })` to size it along the main axis, and use
`spacer()` to fill the remaining space. `rebuildOnChange(states, build)`
rebuilds a subtree whenever one of `states` changes. Host-driven tests can
call `runningApp.advanceTime(seconds)`,
`settleAnimations()`, and `screenshotPng()`, set `setMotionPreference(...)`,
and scope `find`/`getOne` queries with `within: node.id`.
`FocusController` and `focusScope(child, { controller })` move keyboard focus
from code. `clipboardText()` and `setClipboardText()` reach the clipboard.
`openUrl(url)` opens a URL in the default browser or the app registered for
its scheme, so `link("Docs", url, { onOpen: openUrl })` opens the link when
activated. By default only `http`, `https`, and `mailto` URLs open;
`setUrlPolicy((url) => boolean)` replaces that check (call
`urlAllowedByDefault(url)` from it to extend the default), and
`setUrlPolicy(null)` restores it. Pass a
`ScrollController` as `controller` to `scrollView` or `virtualScrollView` to
scroll from code with `scrollTo` and `scrollToItem`. Labels take typography
options, `listView` accepts `ListItem` objects beside strings, and `grid`
accepts explicit column and row tracks with `gridCell` placement.
`listView(name, items, { appearance: "plain" })` draws a list with no surface
of its own, for a sidebar or a panel that already has one: no border or fill,
and a rounded fill on the selected or hovered row.

The built-in widgets choose the pointer cursor: the text cursor over text
fields, the pointing hand over links, and resize cursors over dividers.
`cursorRegion(child, cursor)` gives any widget a cursor, named as the CSS
`cursor` keywords are:

```javascript
const project = sui.cursorRegion(sui.label("Open project"), "pointer");
```

The region's cursor shows wherever its child and the widgets under it choose
none of their own, so a text field inside the region still shows the text
cursor. A custom widget takes a cursor the same way. `app.run()` shows the
cursor; a host that drives a `RunningApp` itself reads the keyword of the
cursor to show from `running.cursor()`.

The portable media surface includes both `colorPicker(...)` and the compact,
mode-selectable `simpleColorPicker(...)` (`hsl`, `hsv`, `rgb`, or `oklch`).
Editor shells can use `DockState`, serializable `DockLayout`/`DockNode` values,
stable `DockPanelSpec` descriptors, and `dockWorkspace(...)` without exposing
Rust-local widget ownership. A `DockPanelSpec` or `DockPanelOptions` gives a
tab an icon, a close button, an unsaved-changes marker, and a minimum content
size. `DockState` changes a mounted workspace: `addPanel(id, options,
DockPlacement.beside(...))` registers a panel whose widget the workspace's
`panelBuilder(id)` creates, `updatePanel` replaces a tab's options,
`removePanel` drops a panel, and `dockTab` reorders tabs. `onCloseRequest(id)`
returns `"hide"` (the default), `"remove"`, or `"keep"`; it runs
synchronously, so return `"keep"` before asking about unsaved changes and
call `removePanel` once the answer is in. `DockLayout.retainPanels(ids)`
prunes a saved layout to the panels that still exist. The `loneTabHeader:
false` option of `dockWorkspace` draws no tab header while the workspace
shows exactly one docked panel and no floating group. Dragging a tab is an
ordinary drag that carries the panel, in the `DragScope` given as the
`dragScope` option of `dockWorkspace`. Widgets sharing that scope exchange
panels with the workspace: `draggable(scope, child, payload, { dockPanel: id
})` drags a panel in, for example a hidden one from a list, and the workspace
docks it where it is dropped; `dropTarget(scope, child, { onDockPanelDrop })`
receives the id of a tab dragged out. Without `dragScope`, the workspace
keeps its tab drags to itself.
Responsive composition includes idiomatic `grid(...)`, `aspectRatio(...)`,
`safeArea(...)`, and `layoutTransition(...)` factories without exposing Rust
track or animation implementation types.
`adaptiveView(...)`, `constraintView(...)`, `responsiveSidebar(...)`, and
`masterDetail(...)` retain each branch or pane while exposing ordinary
JavaScript state objects and options callbacks.
`bottomSheet(...)` uses height-oriented options and the same retained shown
state and dismissal callbacks as `sideSheet(...)`.
Thread-safe `NotificationCenter` producers feed `notificationHost(...)`, and
`overlayHost(...)` creates an independent stacking root for embedded regions.
`commandPalette(...)` exposes retained shown state and an options-object
dismissal callback; querying, ranking, and execution remain JavaScript policy.
`VirtualListModel` provides stable keyed, thread-safe incremental text rows;
`virtualList(...)` realizes only visible rows and exposes options-object
selection and near-edge callbacks.
`virtualTable(name, columns, model, options)` does the same for a table: a
thread-safe `TableModel` holds keyed `VirtualTableRow` values, each
`VirtualTableColumn` sets widths, alignment, and resizing, and selection,
row activation, header activation, and column resizing report string keys.
Sorting stays application policy: reorder the model in `onHeaderActivate` and
show the direction with `model.setSort(columnKey, "ascending")`.
`CanvasViewport`, `CanvasStroke`, and `CanvasShape` are value descriptors used
by retained `canvas(...)` and `canvasRuler(...)` factories.
Portable `DragScope`, `dragDropHost(...)`, `draggable(...)`, and
`dropTarget(...)` use text payloads and JavaScript callbacks. A draggable
given `dockPanel` carries that dock panel instead of its text, while `onStart`
and `onEnd` still receive the text. `onDrop` receives text payloads.
A dragged dock panel goes to `onDockPanelDrop(panel)` and is refused
by a target without that callback. `onDwell` runs once per visit after an
accepted drag has rested on the target for `dwellSeconds` (0.5 by default),
without ending the drag.

In a native desktop window on Windows, macOS or Linux, register
`onFileDrop` to import a selection of paths from the file manager. With the
default `"copy"` effect the target accepts files. Any other effect refuses
them. Coordinates are logical units relative to the target's top left.

```javascript
const scope = new sui.DragScope();
const target = sui.dropTarget(scope, sui.label("Drop files here"), {
  highlight: true,
  onFileOver(paths, x, y) { console.log("Over", x, y); },
  onFileDrop(paths, x, y) { console.log("Import", paths, x, y); },
});
const root = sui.dragDropHost(scope, target, { externalFilePreview: true });
```

The target receives the whole selection once on drop. The optional host
can show a preview and use `onExternalDrop(path)` as a fallback. The app
decides how to open each path. These native file callbacks do not receive
browser file objects.

`FloatingWorkspaceState`, `FloatingView`, and `floatingWorkspace(...)` expose
stable same-window editor panes with move, resize, visibility, z-order, and
maximize controls.
`PixelCanvasState`, `PixelCanvasExport`, and `pixelCanvas(...)` expose editable
pixel documents, brush/tool controls, undo/redo requests, viewport commands,
and `Uint8Array` RGBA exports.

Streaming Markdown uses a thread-safe `RichDocument` model and a retained
`richDocumentView(...)`. `appendMarkdown(...)` preserves the native incremental
tail-reparse behavior; attachment and extension blocks take JavaScript options
objects rather than positional Rust-style argument lists.

The `style` option sets the document's typography and spacing: `"article"`
(the default), `"compact"` for a chat message or a side-panel note, or a
`RichDocumentStyle` object that names a preset and changes part of it. Colors
are a `Color` or a theme color name, and what the style leaves out follows the
theme:

```javascript
const view = sui.richDocumentView(document, {
  style: {
    preset: "compact",
    blockGap: 10,
    body: { fontSize: 15 },
    headings: [{ fontSize: 20, spaceAbove: 8 }],
    link: { color: "accent" },
  },
});
```

```javascript
const theme = sui.Theme.dark();
const app = new sui.App();
app.setTheme(theme);
app.configureRendering({
  outputColorPrimaries: "display-p3",
  colorManagement: "prefer-wide-gamut",
});

theme.setAccent(new sui.Color(0.2, 0.55, 1, 1));
```

Text defaults to raw glyph coverage and linear-light blending, like canvas
shapes. To align an embedded SUI canvas with surrounding HTML text, choose
the browser mask and sRGB compositing before calling `app.run()`.

```javascript
app.configureRendering({
  feathering: false,
  textCoverage: "perceptual",
  textCompositing: "srgb",
  useSystemTextSmoothing: false,
});
```

`textCoverage` accepts `"linear"` and `"perceptual"`. `textCompositing` accepts
`"linear"` and `"srgb"`. They can be combined independently. The smoothing
switch defaults to true and allows system LCD subpixel rendering. The sRGB
choice applies to text on opaque SDR backgrounds. Non-text graphics keep
their normal blend space.

Use `theme.color(...)`/`setColor(...)` for source colors and
`theme.number(...)`/`setNumber(...)` for spacing, radii, breakpoints, and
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

`themeScope(child, theme)` gives `child`, and every widget under it, a theme
in place of the app's: a dark sidebar in a light app, or a panel of compact
controls. Scopes nest, and a widget takes the theme of the nearest one:

```javascript
const sidebarTheme = sui.Theme.dark();
const sidebar = sui.column([sui.button("Inbox"), sui.button("Sent")]);
const root = sui.row([
  sui.themeScope(sidebar, sidebarTheme),
  sui.label("No message selected"),
]);
const app = new sui.App().setTheme(sui.Theme.light());
app.window(new sui.Window("Mail").root(root));
const running = app.start();

sidebarTheme.setPreset("high-contrast");
running.drain();
```

A scope follows its `Theme` handle as an app follows its own. A handle that
is never changed is a fixed theme. A scope given the app's handle follows the
app, which returns part of the interface inside another scope to the app's
theme. Widgets take no theme of their own; to theme one widget, put a scope
around it. A change to a scope's theme is posted to the UI queue like a
change to the app's, and lays out and paints the whole window again, not only
the widgets under the scope.

When running directly from this checkout, import `./index.js` from
`crates/sui-js` (or `./crates/sui-js/index.js` from the workspace root)
instead of `sinomo-ui`.

Use `App.start()` for embedding, deterministic tests, or host-driven rendering:

```javascript
const running = app.start();
const snapshot = running.render();
console.log(snapshot.commandCount, snapshot.semanticsCount);
```

The returned `RunningApp` can render windows, dispatch binding event
descriptors, drain queued work, request redraws, and expose window handles. It
does not create or present a native surface by itself. After driving it,
`await running.idle()` waits for async callbacks to settle and applies their
updates. On Node, `await running.saveScreenshot(path)` writes a PNG.

`running.setInspectorTracing()` and `running.inspect()` expose a
renderer-neutral diagnostic snapshot: the accessibility nodes, focus and
pending phases, frame/widget timings, plus structured reactive, command,
invalidation, rebuild, and privacy-safe event-route histories.

## Animation and semantic testing

Animations use ordinary JavaScript objects and options bags. `AnimationValue`
supports scalar, point/vector, size, rectangle, color, and transform values;
`Transition`, `Spring`, and `AnimatedValue` cover local motion. Reusable motion
uses `Keyframe`, `AnimationTrack`, `AnimationClip`, and `AnimationTimeline`,
with `AnimationPlayer`, serializable `AnimationDocument`, and undoable
`AnimationEditor` APIs for tools. Timelines carry named markers that players
report as the playhead passes them, players loop once, repeat, or ping-pong
with optional start and loop delays, and `Stagger` computes delays for
`AnimatedValue.setTargetAfter` so a group can cascade. `Presence` shows and
hides a widget with an enter and exit animation.

```javascript
const zero = sui.AnimationValue.scalar(0);
const one = sui.AnimationValue.scalar(1);
const track = new sui.AnimationTrack("card", "layer.opacity");
track.addKeyframe(new sui.Keyframe(0, zero));
track.addKeyframe(new sui.Keyframe(1, one, { easing: "ease-out" }));
const clip = new sui.AnimationClip("fade", 0, 1);
clip.addTrack(track);
const timeline = new sui.AnimationTimeline(1);
timeline.addClip(clip);
```

`RenderSnapshot.find(...)` and `getOne(...)` query complete semantic nodes by
role, name, text, description, focus, and visibility. Nodes retain hierarchy,
bounds, actions, values, and interaction state; pass one to `running.hover`,
`click`, `press`, or `fill` for locator-style deterministic tests.

## State and messages

TypeScript infers `new sui.State(0)` as `State<number>`. A writable widget
binding checks the value it writes back, so a text field accepts a string
state and a checkbox accepts a boolean state. For an explicit union, use
`new sui.State<"draft" | "saved">("draft")`.

`count.update(n => n + 1)` reads the current value when its write runs.
Consecutive updates to mounted state run in UI queue order. Return a scalar
synchronously from the updater.

`state.select(fn)` creates a retained derived state, and
`state.watch(fn, { signal })` calls `fn` with each new value until its
`StateSubscription` unsubscribes or is disposed (`using sub = state.watch(…)`),
or until the signal aborts. Selectors suppress unchanged values.
`await state.changed()` resolves with the next value, and
`for await (const value of state.changes())` iterates over changes.

For application services, register a listener with `app.on(name, listener)`,
which returns a disposable `Subscription`, or wait for one message with
`await app.once(name)`; publish with `uiHandle.emit(name, payload)`.

Custom-widget and paint callbacks run synchronously during a frame. Keep them
short; do slow work in async callbacks and publish the result through `State`.

## Custom widgets and resources

An object wrapped with `new sui.Widget(object)` may implement:

- `measure(constraints)` to return a `Size`;
- `event(event)` to process binding-safe event descriptors;
- `semantics(semantics)` to expose roles, names, values, ranges, and actions;
- `paint(paint)` to emit validated scene commands.

The `event` callback receives `(event, context)`. `EventContext` exposes focus,
handled state, targeted paint/layout/semantics requests, animation-frame
requests, pointer capture, clipboard access, stable IDs, bounds, routing phase,
and frame time. JavaScript callbacks that only declare one parameter continue
to work because extra arguments are ignored by the language.

`new sui.Widget(callbacks, children)` creates a retained foreign composite.
Use `measureWithChildren(constraints, childSizes)` and
`arrange(bounds, childSizes)` for custom layout; return one `Rect` per child.
Children are painted after the custom paint commands and are automatically
included in semantics unless the callback explicitly includes them.

The paint surface supports styled text, paths and path clips, rounded
rectangles, shadows, transforms, image quads and shaders.
Applications can register RGBA, PNG, or SVG images and TrueType, OpenType,
WOFF, or WOFF2 fonts from bytes, and on Node also from files.
`await app.fontUrl(url)` fetches and registers a font, such as a web font the
page also uses; a `FontHandle`'s `family` reads the font's family name. See [`examples/custom-widget.js`](examples/custom-widget.js) for a
complete custom control.

### Custom WGSL and ShaderEffect

`Shader.wgsl(source, uniforms, textures)` validates a trusted fragment
program at construction. Create it once and reuse it. Both input maps are
optional. Uniforms accept a finite number or an array of one to four finite
numbers. A texture named `tile` accepts an `ImageHandle` and exposes
`sample_tile(uv)`. A subtree effect also receives `sample_child(uv)`.

```js
const filter = sui.Shader.wgsl(
  "fn shade(uv: vec2f) -> vec4f { return sample_child(uv) * uniforms.tint; }",
  { tint: [0.4, 1, 0.6, 1] },
);
const screen = sui.shaderEffect(sui.textArea("Console"), filter);
```

In a custom paint callback, use `paint.drawShaderRect(paint.bounds, shader)`
to draw a procedural rectangle. A direct draw can use images from
`paint.rgbaImage`. For `shaderEffect`, use app-registered handles.

A color filter keeps the child's input geometry by default. If the shader
moves pixels, pair its sampling function with a reverse mapping. For
example, a horizontal mirror is its own inverse.

```js
const flip = sui.Shader.wgsl(
  "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(1.0 - uv.x, uv.y)); }",
);
const mirror = (bounds, point) => [2 * bounds.x + bounds.width - point.x, point.y];
const editor = sui.textArea("Console").withCoordinateMap(mirror, mirror);
const mirrored = sui.shaderEffect(editor, flip);
```

`withCoordinateMap(toInput, toOutput)` uses logical points in the same
space as the bounds. Return a finite `[x, y]` pair, even outside the
rectangle during capture. The first function maps events to the source.
The second places accessibility nodes and the IME caret on screen.

Use `widget.withHitTest((bounds, point) => ...)` to mask a whole subtree.
A false result lets widgets behind it receive the hit. Place the mask
outside the effect to test the displayed shape. Keep callbacks synchronous
and free of side effects. For a simple offset,
`widget.transformed(sui.Transform.translation(12, 0))` moves pixels and
input together without a callback. Transforms use the top left as origin.

See the [WGSL
interface](https://github.com/sinomo-lab/sui/blob/main/docs/api/shaders.md) for color conventions,
resource limits and caching. Only use application-controlled shader source.

### External surfaces

`ExternalSurface` accepts CPU-upload, shared-texture, and shared-render-target
descriptors. The CPU-RGBA path renders today. Shared descriptors are validated
and retained for host integration, but zero-copy renderer composition is not
implemented yet.

## TypeScript

`index.d.ts` declares the package for both entry points. A local project can
depend on the package directory while developing:

```json
{
  "dependencies": {
    "sinomo-ui": "file:../path/to/sui/crates/sui-js"
  }
}
```

Build the addon or the browser module before importing it.

## Current limitations

- Prebuilt addons cover the platforms listed under Install; elsewhere, build
  from source.
- On Node, the app's event loop runs between Node's own tasks and checks for
  input at least every 8 ms; creating the first window blocks Node briefly.
- In the browser, apps cannot read files (`pngFile`, `svgFile`, `fontFile`),
  show file dialogs, or take screenshots; pass bytes instead.
- Every public Rust widget is classified as directly bound, manually wrapped,
  or represented by a documented JavaScript-level equivalent. Some equivalents
  intentionally expose portable value models instead of Rust closure or `Any`
  implementation details.
- Shared textures and shared render targets are descriptor-level APIs today;
  only the portable CPU-upload external surface is rendered end to end.
- The API is pre-release and may change before the first stable release.

## Validate binding changes

From `crates/sui-js`, build the addon and run the test suite:

```bash
npm test
```

Run the same suite on the browser build, in Node:

```bash
npm run test:web
```

Set `SUI_DESKTOP_TESTS=1` to include the tests that open desktop windows.

## Release to npm

Pushing a `v*` tag to GitHub runs `.github/workflows/javascript.yml`, which
builds a release addon for each platform and the release WebAssembly module,
stages the npm packages with `scripts/npm-stage.mjs`, tests them installed in
a clean directory, and publishes them with npm trusted publishing. A manual run
leaves the tarballs in the `npm-packages` artifact for inspection. To retry a release,
run the workflow from `main` and enter the existing tag in `publish_tag`.
This builds and tests that tag and publishes any missing packages.

`scripts/npm-stage.mjs platform <rust-target> <library> <out-dir>` stages one
addon package, and `scripts/npm-stage.mjs main <out-dir>` stages `sinomo-ui`
with its optional dependencies. To test staged packages locally, `npm pack`
them, install the tarballs in an empty directory, and run the suite with
`SUI_JS_PACKAGE` set to the installed `node_modules/sinomo-ui` directory.

npm accepts a trusted publisher only for a package that already exists, so a
new package's first release publishes with the `NPM_TOKEN` secret in the `npm`
GitHub environment. Afterwards, set each package's trusted publisher on npmjs.com to this
repository, the workflow `javascript.yml`, and the environment `npm`, and
delete the secret.

## More documentation

- [Examples catalog](https://github.com/sinomo-lab/sui/blob/main/docs/examples.md)
- [Rust API guide](https://github.com/sinomo-lab/sui/blob/main/docs/api/README.md)
- [Testing guide](https://github.com/sinomo-lab/sui/blob/main/docs/testing.md)
- [Cross-language binding roadmap](https://github.com/sinomo-lab/sui/blob/main/docs/plans/cross-language-bindings-plan.md)
- [Documentation index](https://github.com/sinomo-lab/sui/blob/main/docs/README.md)
