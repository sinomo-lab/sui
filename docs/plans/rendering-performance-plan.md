# Smooth scrolling and animation at 120 Hz

The target is a new frame every 8.33 ms during continuous motion. The
initial investigation used `cba3fd82` on 2026-12-20. All measurements are
from one machine.

## Implementation and retest on 2026-12-21

The native probe repeated the development-profile routes with the grid
visible, default validation, VSync and AccessKit active. Zoom and pan exclude
the first 200 ms. Book measurements cover the first descent only, using
one input per sample from frame five and excluding time at the scroll limit.

| Windows route | Metric | Original | Updated |
| --- | --- | ---: | ---: |
| Book, 96 px, normal window | Longest active interval | 80.60 ms | 14.76 ms |
| Book, 96 px, maximized | Longest active interval | 120.02 ms | 29.31 ms |
| Book, 96 px, maximized | Largest text total in a frame | 20.05 ms | 2.73 ms |
| Graph zoom, maximized | p95 work | 10.70 ms | 4.84 ms |
| Graph pan, maximized | p95 work | 9.90 ms | 4.37 ms |
| Graph pan, maximized | Median commands / packet builds | 4,418 / 269 | 323 / 13 |
| Graph pan, maximized | Median uploaded vertex bytes | 482,052 | 30,236 |

The graph returned 119.7 host FPS during zoom and 120.0 during pan. Three
of 816 zoom frames and one of 697 pan frames still exceeded 8.33 ms of
work. An independent build ran during part of the retest. Interpret small
differences and individual maxima cautiously.

- The [native surface](../../crates/sui-render-wgpu/src/surface.rs) starts
  preparing the two expensive pipelines on a worker after the first present.
  The renderer shares one initialization per device and pipeline key. First
  use can still block if the pipeline is needed immediately. Neither heavy
  variant was created inline during the measured book scroll.
- The demo hints that it will need emphasized text. A
  [background font matcher](../../crates/sui-text/src/font.rs) primes
  regular, semibold and bold spans and their fallback faces. Mixed paragraphs
  need the warm matcher even if the first span is regular. This adds a
  second matcher for the hinted font context. Initial body text and new
  families can still incur first-use costs.
- [Opaque swatches](../../crates/sui-widgets/src/media.rs) skip the
  checkerboard underneath. This cut the maximum pass count from 53 to 10
  on the maximized route. Translucent swatches keep their rounded clip.
- The grid uses one shader rectangle with interpolated lattice coordinates.
  A GPU readback test compares clipped dots against the old circle geometry
  at three scale factors.
- Moved rows append directly into the parent scene. Immutable paths share
  control points, retained spans copy traversal stacks only when saved,
  and inherited themes share a snapshot per observable revision. On Windows
  a stable tree updates changed nodes and text runs. Focus, structural,
  action, visibility, scale or title changes can require full synchronization.
- Pixel canvases keep immutable revisions with shared rows. Each changed
  frame packs one bounding rectangle. Skipped revisions, a new texture or
  a changed compositing source use the complete image. Export still returns
  a full bitmap.

The 96-pixel maximized route still had long frames away from the color picker.
Its largest interval occurred near the selection controls, without pipeline
creation. Continue measuring host scheduling, the cost of newly visible
rows, and queue submission. An average near 120 FPS can hide these gaps.

### Web retest

The original and updated deployment builds ran in headed Chrome in the same
session with the same viewport, DPR 1.5 and display clock. The clock was
faster than on December 20, so use the newly measured baseline below for
comparison. The three workloads are the standard web benchmark scenarios.

| Web scenario | Callback p95 before / after | Callbacks per second before / after | WASM memory at end before / after |
| --- | ---: | ---: | ---: |
| Widget book scroll | 4.95 / 4.41 ms | 116.0 / 116.8 | 51.6 / 46.2 MiB |
| Animation | 4.15 / 4.42 ms | 120.0 / 120.0 | 53.4 / 52.3 MiB |
| Paint brush | 16.83 / 2.46 ms | 55.5 / 120.1 | 85.3 / 72.1 MiB |

Paint went from 220 of 222 callbacks over budget to zero of 480. A separate
WebGPU counter run measured 2,496 texture bytes per submitted frame, down
from 8,294,400 in the original profile. The animation cards reuse their
curve geometry and use analytic circles for their trails. The animation
callback p95 was slightly higher in this comparison. The book still had
12 compositor drops in six seconds. Neither workload has demonstrated a
consistent improvement in cadence. The measured WASM memory is the size
of linear memory, which includes free space.

## Original Windows measurements

The probe used the normal Cargo development profile, VSync, DX12, the
composited FP16 HDR surface, 150% scaling, a Ryzen 9 7950X and an RTX 3090.
The monitor reported 120 Hz to winit. The window was 1920 × 1080 physical
pixels or 3840 × 2054 maximized. The probe ran the demo shell through
`DesktopPlatform` in an isolated copy of the source. It drove the widgets
with pointer events and recorded frame returns, renderer counters and
post-present work. The performance overlay was closed.

**Interval** measures time between host presentation returns. **Work**
is SUI's recorded time less surface acquisition and presentation. It includes
CPU-side driver calls. Additional host work after presentation is reported
separately. PresentMon produced no rows and DXGI returned zero display
counters, so these runs cannot establish physical scanout or GPU execution
time. Stage timers can overlap. In particular, pipeline creation is part of
encoding, packet building is part of retained-state updates, and text work
can occur in both redraw and paint.

### Widget book

A short scroll near the top can miss the problem entirely. On the
maximized window, reversing every 280 steps of 48 logical pixels gave
119.9 host FPS over 937 measured intervals. Work was 5.69 ms at p95 and
7.44 ms at p99. The last category, **Text, color, and media**, is where
the worst spikes appeared on a fresh launch.

| First trip down the book | Host interval | What happened in that frame |
| --- | ---: | --- |
| Rich document near the viewport | 37.65 ms | 23.36 ms in text requests. Two layout misses took 17.06 ms for the document heading and 4.69 ms for the disclosure glyph. |
| Color picker entering view | 87.07 ms | 73.89 ms creating the `WidgetShader` pipeline. Surface acquire plus present took 0.22 ms. |
| First `GradientRect` use | 25.12 ms | 14.90 ms creating this pipeline. |
| A nearby frame with no new pipeline | 27.31 ms | 21.39 ms finishing commands and submitting them. The driver and GPU contributions still need separating. |

These four samples come from one 48-pixel run. At 96 pixels per step,
the color-picker interval reached **120.02 ms**, including 103.52 ms in
`WidgetShader` creation. The normal-size window also hit 80.60 ms, including
70.30 ms in that pipeline. On the maximized return trip and next descent,
pipeline creation totaled zero and the longest active intervals were 15.28
and 18.82 ms. Repeated inputs held against the scroll limit were excluded.
With lightweight diagnostics a separate first descent still reached 112.34 ms.

In two experiments, preparing just `WidgetShader` and `GradientRect`
synchronously before the first present removed both creation spikes during
scrolling. The calls occupied **80.37 and 83.17 ms at startup**. The largest
scroll intervals were then 40.70 and 41.37 ms, both at rich text. This is
evidence for preparing the pipelines ahead of use, with a separate startup
budget.

The [book builds nearby stories lazily](../../crates/sui-demo/src/widget_book/page.rs).
[VirtualScrollView](../../crates/sui-widgets/src/containers.rs) requests
arrangement, transforms and semantics on offset changes and measures newly
exposed rows. [Layout can run during dispatch](../../crates/sui-runtime/src/lib.rs)
in `ensure_graph_for_event`. A small measure phase in the frame overlay can
therefore hide a large layout cost inside redraw.

The [Windows host](../../crates/sui-platform/src/desktop.rs) also clones
semantics and, with AccessKit active here, builds and sends a
[full tree update](../../crates/sui-platform/src/windows_accessibility.rs).
The block from the semantics clone through accessibility and IME updates
cost another 1.21 ms median and 2.02 ms p95 in the short maximized scroll.
This time falls outside the reported work. The rest of the interval can
include waiting for input and scheduling.

### Node graphs

The Color lab has just ten nodes and ten edges. At the tested zoom levels
the maximized canvas reached the **4,096 mark limit** in
[`paint_canvas_grid`](../../crates/sui-widgets/src/canvas.rs). Each dot is
already an analytic rounded rectangle. It still generates a command. The
[graph paints the grid](../../crates/sui-nodes/src/widget.rs) on viewport
changes and the [retained renderer](../../crates/sui-render-wgpu/src/retained.rs)
replays the changed spans. During pan the median was 4,418 commands replayed,
269 packets built and 482,052 vertex bytes uploaded per frame.

| Maximized, after 200 ms | Host FPS | Work p50 / p95 | Work above 8.33 ms |
| --- | ---: | ---: | ---: |
| Zoom, 43–77% | 108.9 | 7.61 / 10.70 ms | 232 / 742 |
| Same zoom, dots omitted | 120.0 | 2.36 / 3.61 ms | 0 / 817 |
| Repeat with dots restored | 105.5 | 7.83 / 11.05 ms | 273 / 719 |
| Middle-button pan | 114.5 | 7.25 / 9.90 ms | 108 / 666 |
| Same pan, dots omitted | 120.0 | 2.08 / 3.20 ms | 0 / 697 |

Omitting only the grid marks left 322 commands, 13 packet builds and 29,908
vertex bytes at median during pan. Zoom around 79–111% also improved from
9.71 to 3.19 ms p95. These are diagnostic comparisons. The replacement
needs to preserve the grid. Lightweight diagnostics with dots still averaged
113.4 host FPS in the first zoom range. Disabling wgpu debug and validation
for a detailed comparison left zoom at 9.13 ms p95 with dots.

## Original web measurements

The deployment build ran locally in headed Chrome 159 with WebGPU on
NVIDIA Ampere, 1280 × 800 CSS pixels, DPR 1.5. The browser's own clock
delivered **102.7–102.8 callbacks/s** on two warmed blank-page controls and
102.7 on a trivial canvas. Chrome's trace measures time inside the app's
frame callback, including WASM and WebGPU calls. Its compositor counters
and callback cadence are separate measurements.

| Scenario | Callback p95 | Callbacks over 8.33 ms | Callbacks/s |
| --- | ---: | ---: | ---: |
| Widget book scroll, two runs | 4.08 / 4.53 ms | 0/611 and 3/600 | 102.0 / 100.1 |
| Animation, two runs | 4.58 / 3.91 ms | 0/412 and 0/414 | 102.8 / 103.3 |
| Text editor scroll | 1.59 ms | 0/411 | 102.6 |
| Shrinkwrap | 1.90 ms | 0/409 | 102.4 |
| Editorial | 8.86 ms | 31/411 | 102.4 |
| Paint brush | 14.00 ms | 320/322 | 80.3 |

The book still had 6 and 15 compositor drops. A cold, deeper gallery sweep
reached 14.19 ms maximum. Native compilation overlapped parts of the
browser testing, so small differences between runs are inconclusive.
The separate paced 120 Hz harness delivered
59–62 callbacks/s for scrolling and 85–87 for Animation here. Its synthetic
timer and wheel events make those rates unsuitable for display acceptance.
Repeat on a browser whose blank control sustains 120 Hz. The reason for
the local browser cadence remains open.

Separate V8 sampling runs attributed about 27% of active samples to renderer
preparation including callees and 22% to virtual scroll painting including
callees. Allocator work, cloning path vectors and copying inherited themes
are candidates across scenarios. By contrast, Paint had a single dominant
function. [`PixelCanvas::paint_image_for_source`](../../crates/sui-widgets/src/canvas.rs)
accounted for 63% of active samples in its own code. A changed revision
repacked the image and the [upload path](../../crates/sui-render-wgpu/src/resources.rs)
wrote **8,294,400 bytes per submitted frame**, exactly 1920 × 1080 × 4.
The standard web build enables `web` only, so Node graphs was tested natively.

## Original priorities and acceptance checks

1. **Capture the failing routes before optimizing.** Extend the native
   benchmark with full-book down/up/down, graph pan and zoom, and inexpensive
   per-frame records. Surface pipeline kind and creation time, command finish,
   queue submission, text misses and post-present time. Preserve the existing
   surface-wait split. Record cold and warm distributions separately, including
   p99, maximum, and intervals above 12.5 and 16.67 ms. Save traces even if a
   later action fails. The current `frame_bench` rejects its final live theme
   action and can present multiple frames per input.
2. **Remove first-use stalls.** Prepare the observed pipeline variants on
   the actual device once format and rendering options are known. Use the
   [existing pipeline key](../../crates/sui-render-wgpu/src/gpu.rs), deduplicate
   in-flight work and publish completed pipelines to the renderer. Measure
   driver serialization and first-submit cost before widening the set. Keep
   a correct fallback for an unready pipeline. Profile font resolution,
   fallback and shaping on the two slow strings, then prepare upcoming text
   using bounded lookahead keyed by font, style and width. Require zero new
   heavy pipelines on the measured route, no startup regression and no
   first-pass stalls over 16.67 ms. Recheck device loss, HDR and SDR.
3. **Represent a dotted grid with one draw description.** Carry origin,
   spacing, radius, clip and color through the scene. Evaluate the repeating
   dots in a shader or instance one shared quad using grid indices. Keep
   spacing transitions, physical pixel alignment and antialiasing. Compare
   screenshots at 100%, 150% and 200% scaling, negative pan offsets and zoom
   thresholds. Target p95 work under 5 ms and p99 under 8.33 ms with the grid
   visible. Recheck node selection, hit testing and minimap alignment.
4. **Cut scrolling and browser overhead.** Track reuse misses by reason.
   Keep stable visible rows in local coordinates and translate unchanged
   content under a clip. Preserve the [whole-pixel safeguards](../../crates/sui-runtime/src/output_cache.rs)
   for text. Update changed accessibility nodes and bounds incrementally,
   retaining full sync on activation. Verify screen-reader focus, IME,
   keyboard navigation, row recycling and fractional scroll. Use named WASM
   profiles to prioritize shared scene storage and borrowed theme reads.
   For [Editorial](../../crates/sui-demo/src/editorial_demo.rs), reuse
   unaffected line runs and stop reflow when text and geometry converge.
5. **Make pixel edits proportional to the stroke.** Keep stable texture
   storage and upload dirty tiles or rectangles, including antialiased
   edges. Fall back to full updates for incompatible changes. Compare
   brush, eraser, fill, compositing, undo and exported pixels with the full
   path. Require p95 brush work below 8.33 ms and track bytes per stroke.

Run each change against its baseline in alternating order. Keep VSync,
DirectComposition, HDR, validation defaults and accessibility enabled.
Check both device and browser cadence with presentation telemetry before
claiming sustained 120 FPS.

## Reproduction

Use `cargo run --locked -p sinomo-ui-demo` on Windows. In a fresh window,
scroll Widget book to the color pickers, return to the top and repeat.
The probe used 48 or 96 logical pixels per step at an 8 ms requested
interval. For Node graphs, open the demo, maximize, then zoom at the canvas
center with alternating runs of 60 wheel events of ±5 pixels, or pan using
the middle button. Compare matched runs with and without diagnostics.
The built-in four-second scroll automation can end before the color picker.

Use the [web benchmark build and preparation commands](../../tools/web-bench/README.md).
The following runs use the display clock. For attribution, follow the same
guide's named-module procedure and add `--counts --profile` in a separate run.

```powershell
node tools/web-bench/run.mjs --headed --frame-clock display --dpr 1.5 --repeat 1 --scenario widget-book-scroll,animation,editorial,shrinkwrap,text-editor-scroll,paint-draw --output target/web-bench/display
```
