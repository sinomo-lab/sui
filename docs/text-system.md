# Text System

SUI has one text pipeline for ordinary labels, attributed documents, editable
controls, and large editor surfaces. `sinomo-ui-text` owns shaping and layout;
widgets retain the resulting layouts; scene commands refer to those layouts by
handle and version; and `sinomo-ui-render-wgpu` turns the selected glyphs into atlas
instances.

For application examples, see [Input and text editing](api/input-and-editing.md).
For the performance and image-quality procedure, see
[Text rendering benchmarks](text-rendering-benchmarks.md).

## Choosing a font

Set `TextStyle::font` to a registered handle when the exact font matters.
SUI selects that file and collection face even if another installed or
registered face has the same family name. A variable font uses the requested
weight within its supported range. A static face stays selected when the
requested weight differs. Use `TextStyle::font_families` without a handle
to select siblings by weight, slant and stretch.

Shaping can still fall back for missing glyphs. Where the platform supplies
no common fallback list, SUI tries the UI text families before the shaper's
last-resort search. This keeps plain digits in a text face when a script font
lacks them. Emoji sequences, including keycaps, can still use an emoji font.

Android font discovery reads `/system/fonts` and `/product/fonts` once when
the text system initializes. Generic sans-serif prefers installed Roboto,
and monospace prefers Droid Sans Mono. Bundled Noto fonts remain available
for missing device fonts and script fallback. Platform font collections can
differ. For consistent typography across devices, register the same fonts
and supply coverage for the scripts the application uses.

## Architecture at a Glance

```text
TextDocument / plain text
          |
          v
TextSystem through LayoutContext
          |
          +-- TextLayout (document, lines, runs, clusters, glyphs)
          |
          `-- PersistentTextLayout (stable handle + layout version)
                         |
                         v
       DrawShapedText / DrawShapedTextWindow
                         |
                         v
         WGPU glyph atlas + text instances
```

Application code normally enters this pipeline through `Label`, `RichText`,
`RichDocumentView`, `TextInput`, `TextArea`, or `TextSurface`. A custom widget
can use the same pipeline through `MeasureCtx::layout()` and `PaintCtx`.

## Documents and Styles

`TextDocument` is the source model for attributed text. It contains
`TextParagraph` values, and each paragraph contains one or more `TextSpan`
values:

- `TextStyle` describes the font handle or family stack, font size, line
  height, color, weight, slant, stretch, and OpenType features for a span.
- `TextParagraphStyle` describes alignment, wrapping, direction, indent, and
  writing mode for a paragraph.
- `TextSpan` owns a string and its `TextStyle`.
- `TextDocument::from_plain_text` is the convenience path for one style. It
  turns newline-delimited text into separate paragraphs.
- `TextDocument::plain_text` reconstructs the paragraphs with newline
  separators.

For ordinary attributed display, construct a document and give it to
`RichText`:

```rust
use sui::prelude::*;

fn build_status() -> impl Widget {
    let body = TextStyle::new(Color::WHITE);
    let mut strong = body.clone();
    strong.weight = FontWeight::BOLD;

    let paragraph = TextParagraph::from_spans(vec![
        TextSpan::new("Build: ", body),
        TextSpan::new("ready", strong),
    ]);

    RichText::new(TextDocument {
        paragraphs: vec![paragraph],
    })
}
```

`RichText` retains a persistent layout, supports pointer selection, and can
publish selection through a `SelectionScope`. Its optional
`RichTextSourceMap` maps copied display ranges back to original source text,
which is useful for rendered Markdown.

For complete Markdown and mixed structured content, use
`RichDocumentModel` and `RichDocumentView` rather than manually flattening a
document into one `RichText`. The rich-document layer performs streaming tail
parsing, retains one persistent layout per stable block, and coordinates
selection across those layouts. See the [rich-document API
guide](api/rich-documents.md).

## Layout Results

`TextSystem` is the lower-level `sinomo-ui-text` entry point. The runtime exposes it
to widgets as `LayoutContext`, with these current operations:

- `measure_text` and `measure_document` return a `TextMeasurement`.
- `measure_text_size` and `measure_document_size` return only advance width and
  natural line-box height (`Size`). The document form accepts a
  `TextLayoutRequest`, including the width and paragraph wrapping policy.
- `shape_text` lays out plain text in a box and returns a `TextLayout`.
- `layout_document` lays out a `TextLayoutRequest`.
- `shape_text_persistent` and `layout_document_persistent` additionally pin
  the result under a stable `TextLayoutHandle`.

`TextLayoutRequest::with_box_size` supplies the layout box. Its width controls
wrapping; the final layout retains both the requested box and its natural text
measurement.

A `TextLayout` is an immutable, cloneable view over shared layout storage. It
keeps the normalized `TextDocument` and exposes:

- paragraph, visual-line, run, cluster, glyph, and resolved-face slices;
- aggregate measurement and bounds;
- `caret` / `caret_rect` and `hit_test_point`;
- `selection_geometry`, `selection_rects`, and `selection_bounds`;
- `line_window`, which creates a view over only the runs, clusters, and glyphs
  belonging to a line range.

Cursor and selection offsets are UTF-8 byte offsets. Editable widgets clamp
movement and mutations to grapheme boundaries before asking the layout for
geometry.

The layout cache is owned by `TextSystem`. Its key includes the document's
text, layout-affecting span and paragraph styles, resolved faces, and optional
box size. Paint-only color changes can reuse the same geometry. Cache counters
are available through `TextSystem::layout_cache_snapshot`. When a registry
changes, a family query or fallback can resolve differently. Subsequent
requests recheck those layouts, including shapes still held by previous
frames. A plain label fully covered by its explicit face can continue to use
its geometry after unrelated registrations. Registering a font on a running
`Runtime` schedules fresh layout, paint and accessibility output for windows
that have already completed layout.

`TextLayoutCacheLimits` holds the cache's limits: `max_entries` and
`max_bytes` for the layouts it keeps alive on its own, 4,096 and 32 MiB by
default, and `max_held_key_bytes`, 4 MiB by default and on top of
`max_bytes`, for the keys of layouts it gave up while a widget or a frame
still held them. When those keys take more than their limit, the cache
forgets keys: first those of layouts that their holders have dropped, then the
least recently used ones. A layout whose key was forgotten is shaped again
when it is asked for. The cache looks through all of its keys for dropped
layouts only when at least one key in sixteen is new since it last did, so
that taking a layout in never costs a pass over every key; in between, the
least recently used keys go, held or not.

An application sets the limits on its builder, with
`App::text_layout_cache_limits` or the same method of `Application`. Its
runtime is built with them, so they hold from the first frame on, also when
the builder runs the event loop itself. `Runtime::text_layout_cache_limits`
reads the limits of the text system that the widgets of a runtime measure and
paint with, and `Runtime::set_text_layout_cache_limits` changes them later.
`TextSystem::layout_cache_limits` and `TextSystem::set_layout_cache_limits`
do the same for a text system used on its own. New limits take effect at the
next layout the cache takes in; lower ones evict then. Each text system has
its own limits, and a renderer's text system keeps the defaults.

```rust
let mut limits = TextLayoutCacheLimits::default();
limits.max_held_key_bytes = 16 * 1024 * 1024;
App::new()
    .text_layout_cache_limits(limits)
    .main_window("Reader", reader)
    .run()?;
```

The cache keeps what recent frames used and a few megabytes of older layouts.
A `TextSystem` used outside the runtime has no frames of its own and keeps
layouts up to its entry and byte limits; call `TextSystem::begin_frame` once
for each frame of each window to have it drop the layouts that changing text
leaves behind.

A layout that a widget or a frame still holds when the cache gives it up for
those limits stays findable for as long as it is held, whatever the number of
such layouts and of frames in which nothing asks for them, while the keys of
these layouts fit in `max_held_key_bytes`. The cache keeps the layout's key
and no reference of its own, so the memory of the layout is its holders'
alone and is freed with the last of them. A request for the same text then
gets the held layout without shaping. A layout whose key did not fit is
shaped again when it is asked for. The keys of a long document take several
times its text, more when it has highlighted code, so an application that
shows such documents may need a higher limit than the default.

Shaping is retained separately from final layout. Each font context owns an LRU
of prepared paragraphs with exact typed text/style keys, plus an LRU of intrinsic
glyph metrics keyed by resolved font ID and glyph ID. A changed width reuses the
paragraph's Cosmic Text shape and reruns its line breaker. Paragraph span metadata
is local and remapped when materializing a document, so inserting earlier
paragraphs does not discard unchanged suffix preparation. Font-registry changes
rebuild the context and discard both caches.

Prepared paragraphs are limited to 512 entries and 16 MiB of conservatively
charged storage; glyph metrics are limited to 32,768 entries and 4 MiB. Accounting
includes actual vector capacities, text/style allocations and per-entry overhead.
Oversized entries bypass retention without flushing smaller entries. Temporary
line-breaking scratch is released after reflow; shared font-system storage and
final layouts pinned by widgets are separate from these budgets. Evicting
preparation cannot invalidate published layout handles or geometry.

Size-only measurement and materialization use the same prepared shape and Cosmic
line breaker. The prepared paragraph retains its latest line layout, so requesting
the full layout after measuring at the same width reuses that work. Size-only
measurement does not build SUI glyph/cluster/run arrays, caret/selection geometry,
ink bounds or a final-layout version. Use `TextMeasurement` when ink bounds or
font ascent/descent/cap height are required; the size-only API is not a substitute
for those metrics. Box height does not clip the returned natural size.

`Label` uses size-only measurement for natural and constrained sizing, then builds
one persistent layout at the final box height. The final box height remains part
of the full-layout key because it affects vertical placement.

`TextSystem::preparation_cache_snapshot` reports hits, misses, evictions, entries
and charged bytes for both preparation caches. Size-only calls remain visible in
the optional runtime text profiler through `size_only_request_count` and
`size_only_time_us`; full-layout cache hit/miss counters retain their meaning.
See [Prepared text layout performance](text-layout-performance.md) for the
benchmark design, reproduction instructions and validation procedure.

## Persistent Layouts and Scene Handoff

`PersistentTextLayout` pairs a `TextLayout` with a stable
`TextLayoutHandle`. The layout itself also has a `TextLayoutVersion`. Reusing a
handle when text, style, or constraints change gives scene and renderer code a
stable identity, while the version keeps a draw recorded for the earlier layout
from passing for the new one. The version covers how the text was shaped and
the colors it is drawn in: layouts that differ only in color share what was
shaped, and have the same `TextLayoutId` and different versions.

Built-in widgets follow this pattern during measurement:

```rust,ignore
let handle = self.layout.as_ref().map(|layout| layout.handle());
self.layout = ctx
    .layout()
    .layout_document_persistent(handle, request)
    .ok();
```

During paint, use one of the current `PaintCtx` methods:

- `draw_persistent_text_layout` for the complete layout;
- `draw_persistent_text_layout_with_color` for a paint-time color override;
- `draw_persistent_text_layout_window` for a visible line range;
- `draw_persistent_text_layout_window_with_color` for both a range and color
  override.

These calls refresh the layout in the runtime registry and add either
`SceneCommand::DrawShapedText` or
`SceneCommand::DrawShapedTextWindow`. The command carries the handle and
version rather than a copy of every glyph. At frame preparation time, the
renderer resolves the command against the registry. A window command iterates
only the glyphs in its clamped line range.

`PaintCtx::draw_text` remains a convenience path. It creates a stable handle
from the text run, shapes it persistently, and falls back to a raw `DrawText`
command only if shaping fails.

## TextSurface

`TextSurface` is the document-oriented editable widget. Use it for code,
logs, previews, and other multiline content that needs scrolling plus styled
ranges. Its public configuration includes:

- `value`, `current_value`, `set_value`, `set_selection`, and `on_change`;
- `placeholder`, `read_only`, padding, and minimum size;
- `wrap` and `direction`, and `set_wrap` and `set_direction` to change them
  in place;
- `status`, a `Signal<TextSurfaceStatus>` kept up to date with the caret's
  line and column, the selection, the text an input method is composing, the
  lines on screen, and the text's size, for an inspector or a status bar;
- `style_spans` for durable attributed ranges;
- `style_overlays` for syntax, diagnostics, search matches, current-line
  styling, preview styling, or an application-defined overlay kind;
- `selection_scope` for coordinated selection with other widgets.

The surface maintains an indexed line table and indexed style ranges. A
document of more than one line keeps a persistent layout per line, wrapped or
not: edits invalidate only the lines they touch, and measuring shapes only the
lines on screen, a few around them, and the caret's line. Scrolling, typing,
and resizing therefore cost the lines on screen, not the document. A
single-line document keeps one layout and submits a `DrawShapedTextWindow`
for its visible rows.

Wrapped lines take as many rows as they need. A line not shaped yet counts as
one row until it is; when lines above the view turn out taller, the first
line on screen stays in place instead of the view jumping. Up and Down move
by rows on screen, Home and End go to the ends of a row, and clicks land on
the row under the pointer. Selections are drawn only on the lines on screen,
as a rectangle per piece: text in mixed directions can make one selection
several pieces on a row.

Wrapped lines start at the start edge of the surface's direction; unwrapped
lines have no right edge to align to, so they start at the left in either
direction, as in code editors, and the direction orders their runs. The
surface clips to the viewport. Selection rectangles, current-line fill,
caret, and IME composition position are painted separately from the text
instances, so caret and selection changes do not rewrite the document text.

Overlapping style ranges are resolved in source order: later style spans
override earlier spans, and style overlays are applied after ordinary spans.

## Shared Editing Behavior

`EditorState` and `EditorDocument` are private `sinomo-ui-widgets` implementation
types, not application-facing state containers. They are shared by
`TextInput`, `TextArea`, and `TextSurface` so the controls agree on:

- insertion, deletion, and selection replacement;
- grapheme-aware horizontal movement and word/line navigation;
- pointer selection and shift-extended keyboard selection;
- select all, copy, cut, and paste;
- IME composition start, update, commit, and cancellation;
- selection, preferred vertical-navigation position, and scroll offsets;
- text revision, line starts, and dirty-line coverage used by `TextSurface`.

The widgets translate platform events into internal editor commands, then use
the command result to request layout, paint, or semantics invalidation at the
smallest relevant level. Applications should keep domain state in their own
model and consume `on_change`; they do not need to mirror caret or composition
state.

The application-facing controls are:

- `TextInput`: single-line text. Initial, pasted, and programmatic newlines
  are removed. Text wider than the field scrolls sideways inside it: a
  focused field keeps its caret in view, and pointer hits, selection, and the
  IME candidate window follow the scrolled text.
- `TextArea`: multiline text, with an optional `on_submit` policy for plain
  Enter.
- `PasswordInput`: a `TextInput` wrapper that masks graphemes visually and
  marks editable semantics as password content. Its Rust value is still
  plaintext.
- `DateTimeInput`: a `TextInput` wrapper with a default
  `YYYY-MM-DD HH:MM` placeholder. Parsing, validation, locale, and timezone
  policy remain application responsibilities.

All four concrete field types expose current/programmatic value methods and
change callbacks. The editable controls also expose selection and clipboard
methods for composite widgets with an `EventCtx`. Menus can route
`TextCommand::{SelectAll, Copy, Cut, Paste}` to a retained input or
`TextSurface` instead of reaching into its private editor state.

Editable semantics include the current text, selection, read-only/password
flags, and supported actions. Native IME candidate windows receive the current
caret rectangle through `PaintCtx`.

## WGPU Rendering Policies

The WGPU renderer consumes resolved glyphs as `TextAtlasInstance` values. The
glyph cache distinguishes the face, glyph, scale, fractional X phase, atlas
color mode, subpixel order, hinting, stem darkening, and variable weight.
Color and coverage remapping are instance/shader data, so changing them does
not duplicate glyph raster entries.

There are two render modes:

- `TextRenderMode::Grayscale` is the default and is safe under arbitrary
  transforms.
- `TextRenderMode::LcdSubpixel` uses RGB or BGR coverage when the output path
  is known to match a physical LCD subpixel layout.

LCD rendering requires an LCD render mode and `TextSubpixelOrder::Rgb` or
`Bgr`, GPU dual-source blending, an SDR sRGB output, opaque text/layer opacity,
a known opaque solid backdrop covering the glyph footprint, and positive uniform
axis-aligned scale. Unsupported devices, effect layers, HDR/gamut conversion,
unknown backdrops, translucency, nonuniform scaling, rotation, or mirroring fall
back to a grayscale raster. Positive uniform scales use quarter-pixel X-phase
atlas variants while their quads are snapped to the physical pixel grid.
Nonuniform or mirrored transforms use whole-pixel origins; rotated text remains
unsnapped.

LCD bitmap bounds include the channel offsets before rasterization, preserving
fringe coverage outside the outline's ordinary bounds. LCD outlines use six
horizontal samples per pixel and a pixel-wide filter displaced for each RGB
channel. Non-symmetric font targets use one vertical sample; symmetric targets
use five. The sample grid is applied after hinting, independently of glyph
advances and baseline layout. Temporary sample storage is limited to 4 MiB;
oversized masks and glyphs missed entirely by the grid use analytic coverage.

Glyphs live in two atlases, each a texture array of 2048×2048 pages that grows
to four pages and then recycles the least recently used one. Grayscale coverage,
the common case, is stored at one byte per pixel; color glyphs and LCD masks use
a separate RGBA atlas, which allocates no page until one of them is drawn. Pixels
are kept only on the GPU: the CPU holds just the glyphs placed since the last
upload, written as one strip per atlas shelf.

Glyphs whose ink lies wholly outside the current clip are skipped before
rasterization, so text scrolled out of view costs neither atlas space nor
instances. Culling pads ink by two physical pixels for antialiasing and LCD
fringes, and judges a glyph without outline bounds (such as a bitmap emoji) by
its line box. Whole layouts and line windows are culled on the union of their
ink and line boxes.

Atlas coordinates are stored compactly as UNORM16 values; the shaders recover
integer texel bounds before interpolation. Bilinear filtering supports transforms
while a half-texel inset prevents sampling neighbouring glyphs. Cache keys
use physical pixels per em in 1/64 px units, so a 20 px request stays 20 px
even for a 1000-unit font. Lightly hinted grayscale outlines use a
[quarter-pixel vertical grid](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkAnalyticEdge.h#L51-L58)
and [adaptive curve subdivision](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkAnalyticEdge.cpp#L438-L498)
before Zeno integrates coverage. The rasterizer, hinting engine and
variable font settings can still produce different pixels from Chrome.

Horizontal lines follow Blink's ordinary
[rounded font metrics](https://github.com/chromium/chromium/blob/153.0.8010.12/third_party/blink/renderer/platform/fonts/font_metrics.cc#L103-L118)
and [leading split](https://github.com/chromium/chromium/blob/153.0.8010.12/third_party/blink/renderer/core/layout/inline/line_utils.cc#L36-L45).
Ascent and descent round independently. The space above the text is half
the remaining line height, rounded down in logical units. Tiny metrics
stay fractional. Axis-aligned zoom recomputes the baseline at the zoomed
size while display density only affects rasterization. If rounding the
framebuffer extent adds or removes a fraction of a pixel, the text shader
corrects the projection after retained translation. This keeps glyph texels
aligned from the top to the bottom of the viewport.

Glyph raster resolution includes display DPI and the scene transform, including
inherited retained-layer transforms. Uniformly zoomed text uses the same physical
font size as directly sized text. Nonuniform transforms and shear use the largest
singular value to provide sufficient resolution along either axis. Raster size
is capped at half the atlas page height (1024 ppem with the current atlas) to
bound allocation during extreme zoom; that case falls back to grayscale.

Windows default to slight hinting through 96 physical pixels per em, no
stem darkening, raw coverage and linear-light compositing. System text
smoothing is enabled with no explicit subpixel order.

Following the system (`WindowRenderOptions::use_system_text_smoothing`, on by
default) uses Windows ClearType's RGB/BGR orientation and Linux's configured
fontconfig `rgba` order. X11 windows give `Xft.rgba` and `Xft.antialias`
resources precedence over fontconfig. Fontconfig is loaded dynamically and is
optional at runtime. Disabled smoothing, missing preferences, and unsupported
vertical subpixel orders retain grayscale. Android, macOS, and headless
rendering stay grayscale by default. An explicit RGB/BGR
`text_subpixel_order` still chooses the channel order; on its own, without the
system preference or an LCD render mode, an order does not select LCD. Each
glyph still falls back to grayscale wherever LCD is unsafe, so a window can
show both: text on a solid panel in LCD, text over an image in grayscale.
Hosts report the preference in `DisplayCapabilities::text_subpixel_order`, so
it is read again whenever a window's display capabilities are refreshed.

### Coverage and compositing

By default SUI multiplies the raw glyph mask by ink opacity, then blends
the premultiplied ink in the same linear working space as canvas shapes.
A half-opaque white glyph interior and a half-opaque white shape over
black both produce 0.5 linear intensity (about 188 in an 8-bit sRGB PNG).
Text in HDR and Display P3 scenes retains the same precision and gamut
as the surrounding paint before the output transform.

Coverage and compositing are independent. Changing either is a paint
operation. The same raw glyph atlas and text layout can be reused.

| Coverage | Compositing | Effect |
| --- | --- | --- |
| `Linear` | `Linear` | Default. Raw glyph coverage and linear-light blending. |
| `Perceptual` | `Linear` | Browser-style edge weights with linear-light blending. |
| `Linear` | `Srgb` | Raw glyph coverage with encoded sRGB blending. |
| `Perceptual` | `Srgb` | Browser-style grayscale text on opaque SDR backgrounds. |

For an application embedded in an HTML page, opt into both settings with
the window preset. It also turns off the system LCD preference for that
window. For just the mask correction, leave compositing at its default.

```rust
use sui::{Application, WindowRenderOptions, WindowTextCoveragePolicy};

let options = WindowRenderOptions::new(false, 0.0);
let embedded = Application::new().with_window_render_settings(options.with_browser_text());
let corrected = options.with_text_coverage_policy(WindowTextCoveragePolicy::Perceptual);
```

In a custom widget's paint method use a scope to apply browser matching
only to a caption. Unspecified settings inherit from the enclosing scope,
then the window. A pop restores all the previous settings.

```rust
use sui::{TextCompositing, TextRenderPolicy};

ctx.push_text_render_settings(TextRenderPolicy::browser());
ctx.draw_text(rect, "Browser caption", style);
ctx.pop_text_render_policy();

let mask_only = TextRenderPolicy::browser().with_compositing(TextCompositing::Linear);
```

Direct WGPU renderers expose `with_browser_text()`, `set_text_coverage_policy`
and `set_text_compositing`. When migrating code that previously used
`Perceptual` for both steps, select the preset or set `Srgb` explicitly.

`WindowRenderOptions` and `TextRenderPolicy` still accept their original
struct literals. Use `App::render_options` or `set_window_render_options` for
linear blending. To choose another space, call `with_text_compositing` on the
options and pass the resulting `WindowRenderSettings` to
`App::render_settings` or `set_window_render_settings`. Read the entire
configuration with `window_render_settings` when changing a running window.
`window_render_options` returns just the base options. Both `App::build`
and `Application::build` apply the initial settings to their windows, so
an embedded host can use them before the first frame. To keep grayscale
rendering on an LCD display, disable system text smoothing on the window.

`PaintCtx::push_text_render_policy` inherits the current blending space.
`TextRenderPolicy::with_compositing` returns `TextRenderSettings` for
`PaintCtx::push_text_render_settings`. Both use the same pop. Scene producers
can use `Scene::push_text_render_settings` directly. When reading a
`PushTextRenderPolicy` command at index `i`, use
`scene.text_render_settings(i)` to include its blending override. Append
whole scenes with `Scene::append_ref` to preserve those overrides when
composing scenes.

### Shared grayscale defaults

Grayscale rendering uses the same light hinting on every platform, including
when a requested LCD mask falls back to grayscale. Skrifa fits ordinary
TrueType outlines vertically while preserving horizontal metrics. CFF and
fonts requiring native instructions keep their interpreter. Font script and
style analysis is shared across sizes in a 16-font LRU. Hint instances use a
separate 16-entry LRU.

### Browser compatibility

The optional browser preset uses [Chrome 153.0.8010.12 on Linux](https://github.com/chromium/chromium/blob/153.0.8010.12/DEPS#L340)
as the reference for **grayscale SDR** text on every platform. Local
browser defaults can vary.
The links below refer to the Skia revision pinned by that Chromium build.

- The [Chromium build](https://github.com/chromium/chromium/blob/153.0.8010.12/skia/BUILD.gn#L112-L118)
  sets gamma to 1.2 and contrast to 0.2.
  [Skia's scaler](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkScalerContext.h#L81-L101)
  truncates gamma to six fractional bits and rounds contrast to a byte.
  The effective values are **76/64 (1.1875)** and **51/255 (0.2)**.
- [Foreground quantization](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkMaskGamma.h#L126-L144)
  reduces each encoded sRGB channel to its top three bits and expands it
  back to eight. The [grayscale scaler](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkScalerContext.cpp#L65-L86)
  uses the top three bits of [integer luminance](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkColorData.h#L124-L131)
  to choose one of eight 256-byte ramps. Quantization order matters for colors
  such as `#004b90`, which selects row 1. Computing luminance first gives row 2.
- The [mask correction](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkMaskGamma.cpp#L74-L129)
  uses a complementary gray to estimate contrast from the ink alone.
  SUI builds the ramps once. The CPU and both atlas shaders use the same
  2 KiB table. Changing ink, opacity or paper can reuse the raw glyph.
- The actual background enters during compositing. SUI follows the
  [A8 software blitter](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/opts/SkBlitMask_opts.h#L357-L415)
  and its [byte scaling](https://github.com/google/skia/blob/9d07e5bad9e3e21da2426946e589daa647218271/src/core/SkVx.h#L823-L833)
  for premultiplied source-over in encoded sRGB. Each channel gets its own
  result, including when the ink is translucent. The shader converts the
  resulting RGB back to linear light and supplies a premultiplied source
  that produces that color with SUI's regular blend state.

`TextCoveragePolicy::Perceptual` selects the foreground mask. Its
`resolved_for_text_color(color).apply(coverage)` evaluates the same mask
on the CPU. `PerceptualLuminance` retains explicit scalar compensation
between two gray endpoints. `Gamma`, `CoverageBoost` and
`TwoCoverageMinusCoverageSq` also remap only the mask.

Only encoded compositing needs the SDR destination for grayscale text.
Opaque solid interiors use paint metadata, including rectangular clips and
inherited panels. The shader can reconstruct a two-stop opaque gradient
under an eligible glyph. Images, ambiguous overlaps and other unresolved
paint can require a GPU copy of the affected region in an extra pass.
Adjacent text draws can share one copy. Linear blending needs no copy.

If the destination is transparent or outside SDR, SUI keeps the selected
coverage and blends in linear light. The same fallback applies to unknown
backgrounds on targets without copy support. Extended-range ink skips
the browser correction. Color glyphs keep their own paint. The
[comparison workflow](text-rendering-benchmarks.md#grayscale-color-comparison)
measures the four combinations separately.

Swash handles embedded color bitmaps and COLR v0 outlines. For COLR v1,
Skrifa resolves the paint graph and tiny-skia draws the layers into the
same color atlas. This includes glyphs whose base outline is empty. A
cached color glyph keeps its palette colors when text opacity changes.

### LCD rendering

Eligible LCD glyphs use the font's version-1 OpenType `gasp` table to
select symmetric or non-symmetric smoothing at the requested physical
size. The non-symmetric path uses Skrifa with preserved horizontal metrics.
The table cache holds up to 32 fonts. For both LCD and grayscale, the
hinting setting and ppem limit are applied before raster-size bucketing,
and the resolved hinting target is part of the glyph cache identity.

Eligible LCD text blends its sampled R/G/B coverages in linear light by
default. `Perceptual` optionally applies channel corrections modeled on
[Skia's sRGB mask curve](https://github.com/google/skia/blob/main/src/core/SkMaskGamma.cpp)
with contrast 1.0. `Srgb` independently adjusts the blend against the known
opaque backdrop. The LCD masks sample
physical R/G/B positions in the correct direction (outline offsets have the
opposite sign to sample positions). BGR swaps the physical channel order.
Dual-source blending attenuates each destination channel independently. The
single-source shader uses grayscale coverage.

## Diagnostics and Benchmark Workflow

Set `SUI_PROFILE_TEXT_TIMINGS=1` before starting a native process to enable
per-thread request, hit/miss, and layout-time collection in `sinomo-ui-text`. Runtime
performance snapshots also report layout and renderer text-cache deltas,
glyph instances, and upload bytes.

Run the focused correctness checks from the repository root:

```bash
cargo test -p sinomo-ui-text
cargo test -p sinomo-ui-widgets text_surface
cargo test -p sinomo-ui-demo --lib text_rendering:: text_shaping:: text_editor::
cargo test -p sinomo-ui-demo --lib tests::parses_text_rendering_web_benchmark_mode -- --exact
cargo test -p sinomo-ui-demo --lib tests::parses_old_text_page_aliases -- --exact
```

For visual inspection, run the demo and open its text pages: Text rendering
compares render policies under a magnifier, Scripts and shaping checks each
script on the current system, and Text editor exercises editing, input
methods, and large documents:

```bash
cargo run -p sinomo-ui-demo
```

For browser profiling, serve the web demo:

```bash
trunk serve --config crates/sui-demo/web/Trunk.toml
```

Then open the focused presets:

```text
http://127.0.0.1:8080/?benchmark=retained-text&warmup=60&frames=180
http://127.0.0.1:8080/?benchmark=text-editor&warmup=60&frames=180
http://127.0.0.1:8080/?benchmark=text-rendering&warmup=30&frames=120
```

Use [Text rendering benchmarks](text-rendering-benchmarks.md) for the ignored
renderer microbenchmark, desktop interaction benchmark, DPR quality matrix,
snapshot environment variables, expected signals, and reporting template.
Compare performance runs on the same machine and commit; use the Text
rendering page's magnifier and captures for perceptual review rather than treating changed-pixel
percentage as a complete quality score.

## Limitations

The current system is intentionally optimized for atlas-backed UI text and
practical editable controls. These boundaries remain:

- `TextWritingMode::Vertical` exists in the document model, but the current
  layout implementation is horizontal.
- `TextSurface` owns a `String`-backed editor document. It does not yet accept a
  rope, external document adapter, or virtualized storage provider.
- Unwrapped multiline surfaces incrementally shape visible per-line layouts;
  wrapped surfaces still lay out the complete document before submitting a
  visible line window.
- Windows ClearType and Linux fontconfig/Xft preferences are session settings,
  not per-monitor panel probes. GTK XSettings and compositor output rotation
  are not queried. macOS and Android do not request LCD text automatically.
- Large transformed or artistic text still uses the glyph atlas; there is no
  separate outline/vector text rendering path.
- The shared `EditorState` is private. Applications that build a wholly custom
  editor cannot currently reuse it as a public editing engine.
