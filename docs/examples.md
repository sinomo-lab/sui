# Examples

The repository includes small programs for learning the public Rust facade,
exploring the full widget set, testing without a desktop window, and trying the
native Python and JavaScript bindings. Commands in this catalog run from the
workspace root unless a section says otherwise.

Rust examples require Rust 1.92 or newer. The desktop examples also need a
working window system and graphics backend supported by `winit` and `wgpu`.

## Rust facade examples

The Cargo package is named `sinomo-ui`, while programs import its library as
`sui`.

### Hello

[`hello.rs`](../crates/sui/examples/hello.rs) is the smallest complete desktop
application: one window containing one label.

```bash
cargo run -p sinomo-ui --example hello
```

### Quickstart

[`quickstart.rs`](../crates/sui/examples/quickstart.rs) introduces themes,
vertical layout, surfaces, and a button callback. It is the finished program
from the [quickstart tutorial](tutorials/quickstart.md).

```bash
cargo run -p sinomo-ui --example quickstart
```

### Stateful form

[`stateful_form.rs`](../crates/sui/examples/stateful_form.rs) demonstrates
retained application state, dynamic labels, conditional button enablement,
invalidation, and editable text, password, and date/time fields. The
[stateful form tutorial](tutorials/stateful-form.md) builds it step by step.

```bash
cargo run -p sinomo-ui --example stateful_form
```

### CRT monitor

Open **CRT monitor** in the [demo app](#demo-and-widget-book) or use
`?demo=crt` in the browser. The [monitor widget](../crates/sui/examples/crt_monitor/mod.rs)
draws a procedural grille with `PaintCtx::draw_custom_shader` and applies
curvature, glow and scanlines to an editable `TextArea` with
[`ShaderEffect`](api/shaders.md). A matching coordinate map keeps clicks,
selection and the IME caret aligned with the curved text. A rounded input
region excludes the glass corners. **SCAN** toggles the effect, **CLEAR**
empties the editor and **RESET** restores the sample text.

To run the [standalone example](../crates/sui/examples/crt.rs), use

```bash
cargo run -p sinomo-ui --example crt --release
```

### Rich document

[`rich_document.rs`](../crates/sui/examples/rich_document.rs) renders selectable
Markdown, syntax-highlighted code, links, and an expandable structured
operation block through `RichDocumentModel` and `RichDocumentView`.

```bash
cargo run -p sinomo-ui --example rich_document
```

### Typed commands

[`commands.rs`](../crates/sui/examples/commands.rs) demonstrates typed
application commands from both a widget callback and a worker thread,
application-wide multicast, lifecycle-owned window/application subscriptions,
and signal-driven presentation updates.

```bash
cargo run -p sinomo-ui --example commands
```

Check every Rust facade example without opening a window:

```bash
cargo check -p sinomo-ui --examples
```

### Embedded webview

[`embedded.rs`](../crates/sui-webview/examples/embedded.rs) uses the optional
`sinomo-ui-webview` package to host native web content, send control operations,
and receive opt-in IPC through the SUI widget event API.

```bash
cargo run -p sinomo-ui-webview --example embedded
```

See the [embedded webview guide](api/webviews.md) for native-child composition,
security ownership, runtime prerequisites, and Linux X11 limitations.

## Demo and widget book

The `sinomo-ui-demo` application is the workspace's interactive development
host. It contains the widget book, incremental rich-document editor, adaptive
layout and overlay stories, virtual collections, a typed command-routing lab,
theme and text-rendering surfaces, renderer controls, and focused performance
views. Open the `Commands` card to exercise directed window/application
delivery, multicast, worker delivery, and scheduler-only controller wakes.

Open the native demo:

```bash
cargo run -p sinomo-ui-demo
```

Open the `Shrinkwrap` card for a single animated-width conversation with tightly
fitted text bubbles, pause/play controls, and a manual width slider. See the
[shrinkwrap benchmark guide](shrinkwrap-benchmark.md) for the deterministic
layout/text/animation profile and per-frame CSV captures.

Open the `Editorial engine` card for responsive newspaper columns with text
flowing around moving, draggable circles, a drop cap, and a pull quote. See the
[editorial benchmark guide](editorial-benchmark.md) for controls, the demo-local
line-width adapter, correctness checks, screenshots, and CPU frame profiling.

The default demo build includes the comprehensive node-graph workspace. Open
the `Node graphs` card after running:

```bash
cargo run -p sinomo-ui-demo
```

The default-enabled `nodes` feature adds the `sinomo-ui-nodes` dependency and
can still be disabled for a smaller demo build. The workspace demonstrates
controlled and uncontrolled graphs, retained custom node widgets, dynamic
measurement, subflows, resizing and reconnection, incremental spatial-index
telemetry, per-element accessibility, every edge family, animated edges,
minimap navigation, and advanced viewport controls.

Generate review artifacts without navigating the desktop UI:

```bash
cargo run -p sinomo-ui-demo --bin sui-demo-artifacts
```

Artifacts are written under `target/ui-artifacts/sui-demo/widget-book`. The
generator includes slower HDR and AVIF outputs, so it can take substantially
longer than an ordinary build.

### Terminal UI

The same retained application can be projected from its accessibility tree
into an interactive terminal UI:

```bash
cargo run -p sinomo-ui-demo -- --tui
```

For a non-interactive accessibility snapshot, run:

```bash
cargo run -p sinomo-ui-demo -- --tui-dump-accessibility
```

See the [TUI guide](tui.md) for structured versus spatial layouts, keyboard
controls, mouse behavior, and validation.

### Browser demo

Install [Trunk](https://trunkrs.dev/) and serve the browser build:

```bash
trunk serve --config crates/sui-demo/web/Trunk.toml
```

Then open `http://127.0.0.1:8080/`. A production build uses:

```bash
trunk build --config crates/sui-demo/web/Trunk.toml --release
```

The output is written to `crates/sui-demo/web/dist`.

## Deterministic testing example

[`sui-testing/examples/basic.rs`](../crates/sui-testing/examples/basic.rs)
builds an application in process, locates widgets through accessibility
semantics, fills a text field, clicks a button, advances the scheduled work,
and checks the resulting status. It never shows a window; `TestApp::new` may
use a hidden live backend when a display is available and otherwise uses the
headless backend.

```bash
cargo run -p sinomo-ui-testing --example basic
```

For test APIs and artifact capture, continue with the
[testing guide](testing.md).

## Python examples

The Python package is published as `sinomo-ui` and needs Python 3.10 or
newer. With it installed, run the examples from the workspace root:

```bash
python -m pip install sinomo-ui
python crates/sui-python/examples/counter.py
python crates/sui-python/examples/custom_widget.py
python crates/sui-python/examples/external_surface.py
```

To run them against the checkout instead, build the extension with `uv sync`
in `crates/sui-python`, as the [Python guide](../crates/sui-python/README.md)
describes, and prefix each command with `uv run --project crates/sui-python`.

Each example calls `App.run()` and opens a desktop window. Close the window
to exit:

- [`counter.py`](../crates/sui-python/examples/counter.py) uses binding state,
  built-in controls, and a live light/dark theme switch;
- [`custom_widget.py`](../crates/sui-python/examples/custom_widget.py) defines
  measurement, painting, semantics, and click handling for a meter in Python;
- [`external_surface.py`](../crates/sui-python/examples/external_surface.py)
  renders the portable CPU-RGBA external-surface path.

See the [Python binding guide](../crates/sui-python/README.md) for wheel builds,
normal desktop execution, and current limitations.

## JavaScript examples

The JavaScript package runs on Node.js and Electron through a napi-rs addon,
and in browsers through a WebAssembly build. It is published on npm as
`sinomo-ui`, with a prebuilt addon for each supported platform, so an
application only needs `npm install sinomo-ui`.

The examples in the checkout import the package from `crates/sui-js` itself,
so they run against an addon built there. Building it needs Rust 1.92 or
newer, Node.js 20.19 or newer with npm, and the napi-rs CLI. Install the
compatible CLI once, then build and run every example from the workspace
root:

```bash
npm install --global @napi-rs/cli@3
npm --prefix crates/sui-js run build
node crates/sui-js/examples/counter.js
node crates/sui-js/examples/custom-widget.js
node crates/sui-js/examples/external-surface.js
node crates/sui-js/examples/window.js
```

The build places a native `.node` artifact next to
`crates/sui-js/index.js`. It is a generated local artifact and should not be
committed. Like the Python samples, the first three programs use `App.start()`
and print host-driven render information rather than opening windows:

- [`counter.js`](../crates/sui-js/examples/counter.js) uses binding state,
  built-in controls, and an async callback;
- [`custom-widget.js`](../crates/sui-js/examples/custom-widget.js) implements a
  custom painted and accessible widget;
- [`external-surface.js`](../crates/sui-js/examples/external-surface.js)
  exercises the CPU-RGBA external-surface fallback;
- [`window.js`](../crates/sui-js/examples/window.js) opens a desktop window
  with `await app.run()` beside Node timers.

[`examples/web`](../crates/sui-js/examples/web/index.html) runs the same API
in a browser. Build the WebAssembly module, serve the package directory, and
open `http://localhost:8000/examples/web/index.html`:

```bash
cargo xtask web build
python -m http.server --directory crates/sui-js
```

See the [JavaScript binding guide](../crates/sui-js/README.md) for package-local
commands, TypeScript declarations, desktop execution, and current limitations.
