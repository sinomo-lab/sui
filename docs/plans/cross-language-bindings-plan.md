# Cross-language bindings roadmap

**Status:** Active. The native Python and Node/Electron alpha foundations, the
browser WebAssembly build of the JavaScript package, generated API coverage,
and the packages on PyPI and npm are implemented. Platform smoke coverage,
exact editor-surface parity, a browser support matrix, and
zero-copy binding composition remain open.

This document tracks unfinished binding work. Current setup and examples live
in the [Python guide](../../crates/sui-python/README.md), the
[JavaScript guide](../../crates/sui-js/README.md), and the
[examples catalog](../examples.md).

## Implementation status

This status reflects the implementation reviewed at `c1a60f8`. Generation and
manifest coverage checks pass; platform and package acceptance remain separate
release gates.

| Area | Status | Remaining work |
| --- | --- | --- |
| Native Python and Node/Electron API | Implemented alpha | Preserve lifecycle, state, resource, paint, semantics, animation, and rich-document contracts during release work. |
| Generated APIs and widget classification | Implemented | Keep generation and coverage checks passing as public Rust APIs evolve. |
| Exact portable widget parity | Partial | `VirtualTable` is bound directly over a thread-safe keyed `TableModel` with conformance tests. `TextSurface` uses `TextArea`; editor-surface behavior still needs dedicated contracts and tests. |
| Native packages | Published alpha | Python: abi3 wheels for Windows x64, macOS arm64/x64, and Linux x64/aarch64 (`manylinux_2_28`) plus an sdist are built, tested from clean installs, and published by `.github/workflows/python.yml`. JavaScript: `sinomo-ui` and a prebuilt addon package for each of the same five platforms are built, tested from clean installs, and published by `.github/workflows/javascript.yml`. Supported Electron versions and signed or checksummed addons remain open. |
| Desktop smoke coverage | Partial | Host-driven tests and examples exist; supported-platform real-window lifecycle/input/render coverage remains open. |
| Browser JavaScript/WASM bindings | Implemented alpha | The JavaScript package's browser entry runs the same API on a WebAssembly build (`crates/sui-web`); a browser matrix, device-loss handling, browser accessibility, a bundler example, and a packed-package smoke test remain open. |
| User shader registration | Implemented | Trusted WGSL, numeric uniforms, image handles and subtree effects use the same renderer and validation contract across bindings. |
| Zero-copy binding surfaces | Partial | Descriptors and synchronization types exist; only CPU RGBA composition is rendered through the bindings today. |
| Stable compatibility policy | Partial | Guides and generated declarations exist; deprecation policy, package/platform support policy, and release gates remain open. |

## Implemented foundation

The workspace currently includes:

- `sinomo-ui-bindings-core`, a language-neutral retained widget, resource, event,
  paint, semantics, and host-driven runtime bridge;
- a PyO3/maturin package in `sinomo-ui-python`;
- a napi-rs package with TypeScript declarations in `sinomo-ui-js`;
- normal desktop `run`/`run_with_handle` entry points and host-driven
  `start`, `render`, event, callback-posting, and drain APIs;
- binding-safe custom widget callbacks, paths, clips, transforms, text, image
  quads, built-in shaders, custom WGSL, subtree effects, and semantic nodes;
- RGBA, PNG, SVG, and font resource registration;
- explicit external-texture, synchronization, backend-handle, and capability
  descriptors, with a CPU RGBA fallback for `ExternalSurface`;
- generated widget manifests, a complete Rust-widget classification, and
  cross-language compatibility tests;
- generated Python registration, `snake_case` factories, `_native.pyi`, and
  `py.typed` metadata, plus generated JavaScript options-object factories and
  matching TypeScript interfaces;
- live shared themes, selector/watch state APIs, named UI-thread messages,
  custom composite children/layout, event contexts, inspector summaries,
  renderer/HDR configuration, and window geometry/icon policy;
- thread-safe streaming rich documents with attachments and extension blocks,
  plus portable docking state and editor workspace composition;
- first-class portable animation values, transitions, springs, retained values,
  tracks, clips, timelines, players, serialized documents, and undoable editor
  operations;
- complete semantic-node snapshots with host-language queries and actionable
  hover/click/press/fill helpers for deterministic binding tests.

The checked manifest currently has complete core, Python, JavaScript,
TypeScript, documentation, and required compatibility coverage:

```bash
cargo xtask bindings generate --check
cargo xtask bindings coverage
```

Generation and coverage are required release gates. Widget classification
includes documented equivalents; exact feature parity is tracked separately
below. The current high-level manifest contains these public names, grouped
here so documentation coverage remains auditable:

- Descriptors: `TextSpan`, `StatusBarSegment`, `SegmentedControlItem`,
  `TableColumn`, `TableRow`, `ListItem`, `TreeItem`, `LayerListItem`, `MenuItem`,
  `ToolPaletteItem`, `ColorPaletteSwatch`, `BrushPreviewSpec`, and
  `FloatingStackWindow`, `RichDocument`, `RichDocumentUpdate`, `ConstraintCase`,
  `ResponsiveSidebarState`, `MasterDetailState`, `ScrollController`, `FocusController`, `NotificationCenter`,
  `VirtualListItem`, `VirtualListModel`, `VirtualTableColumn`,
  `VirtualTableRow`, `TableModel`, `CanvasViewport`, `CanvasStroke`,
  `CanvasShape`, `PixelCanvasState`, `PixelCanvasExport`, `DragScope`,
  `FloatingView`, `FloatingViewSnapshot`, and `FloatingWorkspaceState`, plus the
  `DockNode`, `DockFloatingGroup`, `DockLayout`, `DockState`,
  `DockPanelSpec`, `DockPanelOptions`, and `DockPlacement` docking model.
- Basic controls: `Label`, `Button`, `Icon`, `IconButton`, `Link`, `Checkbox`,
  `Switch`, `RadioButton`, `RadioGroup`, `SegmentedControl`, `Slider`,
  `NumberInput`, `Select`, `ProgressBar`, `BusyIndicator`, `TextInput`,
  `PasswordInput`, `DateTimeInput`, and `TextArea`.
- Content and data: `Breadcrumb`, `PathBar`, `ListView`, `Table`, `DataGrid`,
  `TreeView`, `LayerList`, `RichText`, `RichDocumentView`, `Image`, `Canvas`,
  `CanvasRuler`, `PixelCanvas`, `ColorSwatch`, `ColorPalette`,
  `ColorPicker`, `SimpleColorPicker`, `SignalMeter`, `StatusBadge`, `StatusBar`, and `DetailRow`.
- Containers and application widgets: `Separator`, `EmptyState`, `Surface`,
  `Toolbar`, `ToolPalette`, `PresetStrip`, `BrowserTabBar`, `ScrollView`, `OverlayHost`,
  `Menu`, `ContextMenu`, `TabBar`, `Tabs`, `Dialog`, `CommandPalette`, `StatusBarHost`,
  `Tooltip`, `Popover`, `DockPanel`, `ActionCard`, `BrushPreview`,
  `CommandGroup`, `CoverageDots`, `FramedField`, `PlacementBadge`,
  `PropertyRow`, `SectionLabel`, `SideSheet`, `BottomSheet`, `NotificationHost`,
  `DragDropHost`, `Draggable`, `DropTarget`,
  `DockWorkspace`, `FloatingWorkspace`, `FloatingStack`, and
  `ReorderableList`.
- Layout and forms: `Column`, `Row`, `FlexItem`, `Spacer`, `GridCell`, `FocusScope`, `Padding`, `Align`, `Background`, `ThemeScope`, `CursorRegion`,
  `Grid`, `AspectRatio`, `SafeArea`, `LayoutTransition`, `Presence`, `AdaptiveView`,
  `ConstraintView`, `ResponsiveSidebar`, `MasterDetail`, `SizedBox`, `Stack`,
  `SemanticRegion`, `FormRow`, `FieldGroup`,
  `FormSection`, `PanelSection`, `Dock`, `FixedPaneSplit`,
  `MeasuredBottomDock`, `SplitView`, `SwitchView`, `RebuildOnChange`, `TrailingSlotRow`,
  `VirtualScrollView`, `VirtualList`, and `VirtualTable`.
- Interop: `ExternalSurface`.

The manifest also classifies every public Rust `Widget` implementation. Most
portable widgets map directly to generated binding items. `ActionCard`,
`BrushPreview`, `DateTimeInput`, `PasswordInput`, `SideSheet`, and `SplitView`
use manual wrappers because they need callback, secrecy, descriptor, or
state-synchronization policy; `ReorderableList` also uses a manual wrapper to
translate its reorder event. `Spinner` is represented by `BusyIndicator`, and
`Flex` by `Column` and `Row`.

Every current public Rust `Widget` implementation now has a cross-language
binding, a manual portable wrapper, or a documented host-language equivalent.
`TextSurface` is represented by `TextArea`. `VirtualTable` is bound directly:
a thread-safe `TableModel` of keyed text-cell rows feeds a table that realizes
only visible rows, selects by row key, and leaves sorting to the application
through header activation and `TableModel.set_sort`.
`RebuildOnChange` is bound directly and rebuilds a subtree from a host-language
callback when watched states change. `RebuildOnConstraints` maps to
`ConstraintView`, and standalone `ScrollBar` behavior is owned by `ScrollView`
in the host-language APIs.

## Stable design constraints

Future work should preserve these boundaries:

1. **The retained tree stays on the UI thread.** Foreign workers publish work
   through queues and wake handles; they do not mutate widgets directly.
2. **Bind public concepts, not every Rust implementation type.** The supported
   model is apps, windows, widgets, state, handles, resources, events,
   semantics, and validated paint commands.
3. **Handles may cross threads; widget objects may not.** Resource, window,
   UI, external-surface, and synchronization handles have explicit ownership
   contracts.
4. **Custom painting remains renderer-safe.** Normal callbacks build validated
   scene commands and never receive a raw `wgpu::Device`, queue, or render
   pass.
5. **GPU interop is capability-driven.** Zero-copy composition is conditional
   on backend, host, format, ownership, and synchronization support. CPU copy
   is the portable fallback.
6. **Python and JavaScript should behave alike.** Naming may follow language
   conventions, but lifecycle, state, semantics, errors, and widget behavior
   should remain compatible and be tested from the same manifest.

## Release milestones

### 1. Publish reproducible native packages

**Status: published.** Both packages publish from `v*` tags.
`.github/workflows/python.yml` builds abi3 wheels (CPython 3.10 and newer) for
Windows x64, macOS arm64 and x64, and Linux x64 and aarch64 (`manylinux_2_28`)
plus an sdist, installs each wheel in a clean environment on Python 3.10 and
3.14 to run the test suite and stubtest, and publishes with PyPI trusted
publishing, with a TestPyPI rehearsal by manual dispatch.
`.github/workflows/javascript.yml` builds the addon for the same five
platforms, packs `sinomo-ui` and one addon package per platform with the
TypeScript declarations and the license, installs the packed tarballs in a
clean directory on Node 20 and 24 to run the test suite, and publishes with npm
trusted publishing, with a rehearsal by manual dispatch.

Still open for Node/Electron:

- select the supported Electron versions;
- sign or checksum the prebuilt `.node` artifacts.

Shared exit criteria:

- a version is traceable to one Git commit and one Rust workspace version;
- CI tests the exact artifacts users install;
- failures report unsupported platforms instead of silently selecting an
  incompatible binary;
- package release can be rehearsed without publishing.

### 2. Add real desktop smoke coverage

**Status: partial.** Desktop entry points, deterministic host-driven tests, and
language examples exist. A supported-platform real-window acceptance matrix
remains open.

Host-driven render tests already validate the model, but release builds also
need supported-platform smoke tests that open a window and exercise:

- initial layout, paint, and semantics;
- pointer and keyboard activation;
- text/IME input and clipboard operations;
- background callback posting through `UiHandle`;
- clean shutdown and repeated app construction where the platform permits it.

Keep deterministic host-driven tests as the primary compatibility suite; use
desktop smoke tests to catch packaging, event-loop, graphics, and dynamic
library failures.

### 3. Close the editor-surface parity gap

**Status: partial.** Every public Rust widget has a classification, including
documented equivalents, and `VirtualTable` is now bound directly with
Python conformance tests. Keep the remaining equivalent explicit while
extending the portable API:

- define the supported editor-surface behavior beyond the current `TextArea`
  equivalent, including styled content and large-document viewport behavior;
- add matching Python/JavaScript conformance tests for the newly supported
  behavior before changing an equivalent into a direct binding or wrapper.

This is a capability follow-up. The first native alpha may retain documented
equivalents; complete classification alone must not be advertised as exact
editor parity.

### 4. Finish the browser JavaScript/WASM bindings

**Status: alpha implemented.** `sinomo-ui` has one async API with two native
modules: the napi-rs addon for Node/Electron and a wasm-bindgen build
(`crates/sui-web`, built with `cargo xtask web build`) for browsers. The shared
JavaScript layer (`crates/sui-js/runtime.js`) and the generated widget glue
keep them identical, and the `node:test` suite runs on both. Implemented:

- ES module initialization with top-level `await`, and asynchronous WebGPU
  startup behind `await app.run({ canvas })`;
- canvas ownership and resizing to the canvas's container;
- callback error boundaries through `setErrorHandler`, including async
  callbacks;
- byte-based resource loading (`pngImage`, `svgImage`, `fontBytes`);
- release modules shrunk with `wasm-opt -Os` and built with WebAssembly SIMD
  (`cargo xtask web build --release`);
- a framework-free example (`crates/sui-js/examples/web`).

Remaining before the alpha exit criteria are met:

- a documented browser matrix and device-loss behavior;
- browser accessibility (DOM mirror or AccessKit) for the canvas;
- a common-bundler example and a packed-package smoke test;
- a module-size budget for the release module;
- semantic/render compatibility checks for the portable widget tier in a real
  browser, beyond the Node-hosted test run.

### 5. Extend safe shader support

The [shader interface](../api/shaders.md) supports validated application WGSL
through `Shader.wgsl`, custom paint and `ShaderEffect`. The binding core orders
the uniform and image names and checks component counts. The renderer
validates WGSL and resource limits, caches pipeline variants per device,
and releases window-owned inputs on close. A binding host without a WGPU
renderer rejects custom shader creation. Existing built-in descriptors
remain available.

Applications must trust the shader source. Raw render passes, arbitrary GPU
resources and device-loss recovery beyond renderer reinitialization remain
outside this interface.

### 6. Integrate zero-copy external surfaces

**Status: partial.** Backend handles, synchronization descriptors, and
capability tiers exist. `BindingExternalSurfaceWidget` currently paints only
the `CpuRgba8` descriptor. Native Rust external-texture APIs exist separately;
the Python/JavaScript bridge still needs shared-texture and shared-target
composition. Each backend integration must define:

- compatible formats, dimensions, color encoding, and alpha conventions;
- import/export handle ownership and lifetime;
- producer/consumer synchronization and frame reuse;
- device identity and adapter mismatch behavior;
- resize, device loss, and process failure handling;
- a safe CPU-copy fallback and diagnostics explaining why it was selected.

Land one backend at a time behind capability checks and conformance tests. Do
not describe a descriptor-only path as zero-copy support.

### 7. Stabilize documentation and compatibility policy

**Status: partial.** Language guides, examples, generated declarations, and
manifest coverage exist. Stable support and deprecation policies and the full
artifact/platform release gate remain open.

- Version the portable API tier and document deprecation expectations.
- Generate reference material from the binding specification where practical.
- Keep one end-to-end tutorial per language synchronized with real examples.
- Publish a platform/package matrix and troubleshooting guide.
- Add a changelog section for binding-specific breaking changes.
- Require `cargo xtask bindings generate --check`, coverage, language tests,
  packed artifact tests, and relevant desktop smoke tests before release.

## Deferred work

These are not required for the first native alpha release:

- browser JavaScript/WASM parity with every native interop capability;
- arbitrary raw GPU device, queue, command encoder, or render-pass access;
- automatic conversion between third-party tensor/graphics objects and every
  native backend handle;
- making foreign widget objects freely thread-safe;
- exact parity with every internal Rust-only debug or editor widget.

## Implementation references

- Native lifecycle and host-driven runtime:
  `crates/sui-bindings-core/src/application.rs`.
- Python packaging and current limitations:
  [Python guide](../../crates/sui-python/README.md) and
  `crates/sui-python/pyproject.toml`.
- Node/Electron packaging and current limitations:
  [Node/Electron guide](../../crates/sui-js/README.md) and
  `crates/sui-js/package.json`.
- Generation and coverage gates: `crates/xtask/src/main.rs`.
- Shader descriptors and binding validation: `crates/sui-bindings-core/src/shader.rs`.
- External-surface descriptors and binding composition:
  `crates/sui-bindings-core/src/interop.rs` and
  `crates/sui-bindings-core/src/widget_adapters.rs`.
- Native Rust external-texture support: `crates/sui-render-wgpu/src/interop.rs`.

## Definition of done

The cross-language effort is complete only when supported native packages are
installable from their registries, their published artifacts pass clean-host
tests, the portable API and compatibility policy are documented, and all
claimed platforms have real lifecycle/input/render smoke coverage. Browser,
custom shader, and zero-copy work may graduate independently, but each must be
reported as unsupported until its own exit criteria pass.
