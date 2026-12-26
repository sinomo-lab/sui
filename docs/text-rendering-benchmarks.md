# Text Rendering Benchmarks

Use these benchmarks to measure text rendering from two angles:

- performance: cache churn, atlas uploads, text submission cost, and interactive frame cost
- quality: perceptual weight, edge coverage, DPR stability, LCD fallback, and inspectable captures

The benchmark suite should use the real SUI text path. Do not validate text rendering with offscreen preview images that bypass `DrawText`, `DrawShapedText`, `PushTextRenderPolicy`, or the WGPU text atlas path.

## Performance Benchmarks

### 1. Renderer Policy Cache Microbenchmark

Purpose: prove that coverage policy changes and text color animation do not duplicate glyph atlas entries, while render-mode/subpixel-order changes still create the distinct entries they need.

Run:

```bash
cargo test -p sinomo-ui-render-wgpu text_render_policy_cache_benchmark -- --ignored --nocapture
```

Scenarios to inspect:

- grayscale perceptual warm path
- linear/perceptual/boost/gamma coverage churn over the same glyphs
- dark/light text color churn over the same glyphs
- LCD RGB text on an axis-aligned transform
- grayscale rotated text as the fallback cache prime
- LCD RGB requested through the same non-LCD-safe transform, which should fall back to the primed grayscale cache entries

Primary metrics:

- wall time per prepared frame
- glyph cache entries, hits, and misses
- text atlas miss count and upload bytes
- generated text instance count

Expected signals:

- coverage churn should keep glyph cache entries stable after the first policy frame
- color churn should keep glyph cache entries stable after the first color frame
- LCD RGB should have separate atlas entries from grayscale
- unsafe LCD fallback should reuse the matching grayscale rotated cache entries instead of creating LCD entries

### 2. Retained Text Scroll Benchmark

Purpose: measure text-heavy retained scrolling through the normal desktop harness, including packet rebuilds, vertex uploads, glyph instances, atlas misses, and frame time.

Run on a machine with a desktop display:

```bash
cargo test -p sinomo-ui-demo --test desktop_e2e desktop_retained_text_scroll_upload_benchmark -- --ignored --exact --nocapture
```

Primary metrics:

- average, max, and p95 frame time
- average text glyph instances
- average text vertex bytes
- average atlas misses and atlas upload bytes
- retained packet rebuild counts
- retained packet build time

Expected signals:

- average frame time should remain within the printed 60 fps budget
- atlas misses should converge after warmup
- text bytes per glyph should remain stable across policy changes

### 3. Text Editing Interaction Benchmark

Purpose: verify editor-style workloads on the Text editor page, where highlighted code is typed, composed with an input method, selected, and scrolled.

Run:

```bash
cargo test -p sinomo-ui-demo --test desktop_e2e desktop_text_editing_benchmark_reports_frame_samples -- --exact --nocapture
```

Primary metrics:

- frame time distribution during type/select/scroll stages
- text glyph instances
- text payload bytes
- uploaded geometry bytes

Expected signals:

- text payloads and geometry uploads should stay nonzero while interacting
- no stage should stall without publishing new frames

### 4. Web Benchmark Presets

Purpose: check wasm/browser presentation with the same real text surfaces.

Launch:

```bash
trunk serve --config crates/sui-demo/web/Trunk.toml
```

Open:

```text
http://127.0.0.1:8080/?benchmark=retained-text&warmup=60&frames=180
http://127.0.0.1:8080/?benchmark=text-editor&warmup=60&frames=180
http://127.0.0.1:8080/?benchmark=text-rendering&warmup=30&frames=120
```

Primary metrics:

- browser-reported frame timing
- canvas mode and color-management mode
- whether the text-rendering comparison visibly changes between linear, perceptual, LCD, and stem-darkened policies

## Quality Benchmarks

### Chrome reference comparison

`npm run text:compare` captures the native headless SUI path and installed Google
Chrome using the same embedded font bytes, weight, sizes, positions, line heights,
and unrounded colors. The snapshot binary writes `samples.json`; the browser
reads that manifest instead of maintaining a second copy of the corpus. The
corpus includes muted/body text and blue, green, red, purple, and orange accents.

Install the Node dependencies with `npm ci` and install the selected browser.
Run the comparison from the repository root:

```powershell
$env:SUI_TEXT_COMPARE_SURFACE = 'dark' # light or dark
$env:SUI_TEXT_COMPARE_DPI_SCALE = '1.5' # also compare 1, 1.25, and 2
$env:SUI_TEXT_COMPARE_COVERAGE = 'browser'
$env:SUI_TEXT_COMPARE_MODE = 'grayscale' # or lcd; LCD defaults to RGB order
$env:SUI_TEXT_COMPARE_OUTPUT = 'target/text-rendering-compare/dark-1.5x'
npm run text:compare
```

The default captures SUI's raw coverage and linear-light blending.
`SUI_TEXT_COMPARE_COVERAGE=perceptual` changes only the mask.
`SUI_TEXT_COMPARE_COMPOSITING=srgb` changes only the blend space.
`SUI_TEXT_COMPARE_COVERAGE=browser` selects both browser settings and
disables automatic LCD smoothing. An explicit compositing setting takes
precedence over the preset. The summary reports both choices.

`SUI_TEXT_COMPARE_FONT` can select another local TTF for
both renderers (for example `C:\Windows\Fonts\segoeui.ttf`).
`SUI_TEXT_COMPARE_BROWSER` selects a Playwright channel; the default is `chrome`.
Set `SUI_BROWSER_EXECUTABLE` to use a specific Chrome for Testing binary
in place of the channel. The report includes the actual browser version.
Use `SUI_TEXT_COMPARE_MODE=lcd` with an explicit RGB/BGR subpixel order to compare
LCD rendering; setting the order alone does not select LCD mode.
`SUI_TEXT_COMPARE_COVERAGE=legacy-perceptual` selects a foreground-only coverage
boost as a control, without adapting to the actual backdrop.

Chrome antialiases the same way as the requested SUI mode: a grayscale run
launches it with `--disable-lcd-text`, and an LCD run lets it use the system's
LCD smoothing. Otherwise Chrome uses ClearType wherever the system does, and a
grayscale comparison would measure SUI against LCD text.
`SUI_TEXT_COMPARE_BROWSER_TEXT=lcd` or `grayscale` overrides this for a
deliberately mixed control; the default is `match`.

The tool prints a short summary: the antialiasing each side actually produced,
the weight ratio, the share of differing ink, the mean error before and after
alignment, and how many rows needed each vertical and horizontal shift. It
warns when the two sides antialiased differently.

It writes original captures to `sui.png`, `browser.png`, and `diff.png`.
`summary.json` records Chrome's version, the font SHA-256, the requested
SUI and browser modes, order and hinting, and observed chromatic edges in a
neutral RGB probe. `likeForLike` is true when both sides rendered the same kind
of antialiasing. Check it, and `suiLcdChromaticEdges` when requesting LCD:
unavailable or ineligible LCD correctly falls back to gray, and a browser with
system LCD smoothing off cannot produce LCD.

To compare across the whole matrix, run:

```bash
npm run text:compare:matrix
```

To check the shared grayscale defaults, set `SUI_TEXT_COMPARE_MATRIX_MODES`
to `grayscale` and `SUI_TEXT_COMPARE_MATRIX_SCALES` to `1,1.25,1.5,2,2.625`.
Read the weight ratio together with the aligned error. Matching the total
amount of ink can hide differences in individual strokes. Check both
backgrounds separately, since opposite weight errors can cancel out.

By default, the matrix runs every combination of light and dark surfaces, scales 1, 1.25, 1.5 and
2, and grayscale and LCD modes, then prints one table and writes
`matrix.json`. `SUI_TEXT_COMPARE_MATRIX_SURFACES`, `_SCALES`, and `_MODES`
take comma-separated lists to narrow it; `SUI_TEXT_COMPARE_OUTPUT` sets the
root directory (default `target/text-rendering-compare/matrix`), with one
subdirectory per run.

Judge glyph shape and coverage with `alignedRowInkStats` or
`textQuality.aligned.meanInkChannelError`. Each isolated sample row is registered
with Chrome using one integer translation within ±2 **physical** pixels in X/Y.
The search minimizes summed absolute RGB error, with ties preferring the
smallest shift. It never resamples pixels, scales glyphs, adjusts colors, or
moves individual glyphs independently. This affects only comparison
images. SUI places the baseline in logical units, then snaps the glyph
origin vertically to physical pixels.

Keep placement visible alongside the quality score:

- `rowInkStats` contains unaligned measurements within each sample's padded
  text region. `textQuality.raw` aggregates those ink errors. The top-level
  image-diff fields describe the full original captures, including the backdrop.
- `sourceRect` records each crop in physical pixels. Its bounds come from the
  sample's X/Y position, width, and line height, expanded by six CSS pixels on
  each side and clipped to the capture. Unrelated canvas borders are excluded.
- Each aligned row reports `alignment.suiShiftX` / `suiShiftY`: the translation
  applied to SUI toward Chrome, in physical pixels; negative Y moves SUI up.
- `alignment.suiShiftXRows` / `suiShiftYRows` count the rows needing each
  shift. A shift shared by most rows is a placement difference, such as
  baseline rounding, rather than per-glyph noise.
- `atSearchBoundary` flags a best shift at the search limit. Inspect that row's
  placement before assuming alignment is complete.
- `absoluteErrorReduction` uses summed errors before/after alignment. It does
  not divide MAEs, whose ink-union denominators can differ after translation.

`aligned-sui.png`, `aligned-browser.png`, and `aligned-diff.png` contain the
sample crops stacked in manifest order at their original physical resolution.
`alignedImageRect` locates each row in those sheets. Crops include the
six-CSS-pixel sample margin and two additional physical pixels of padding on
each side, retaining ink that a translation moves past a crop edge. Rows with
different widths are padded to the widest crop when assembling the sheets;
that sheet padding does not contribute to their scores.
`alignedImageStats` describes these sheets; their dimensions differ from the
original captures, so their full-image diff percentages are not interchangeable.

Per-row `inkMassRatio` compares the total encoded-luminance difference from the
background (ideal ratio 1). `meanInkChannelError` measures absolute RGB error over
the union of ink pixels, in **0–255 channel units**, not percent mismatch.
`textQuality` aggregates errors, ink mass, and ink-pixel counts across all rows,
including an overall `inkMassRatio` and `differingInkRatio`; it is weighted by
each row's ink, rather than an equal average of row scores.
Matching weight alone does not establish matching sharpness.

Run the comparison-metric regressions without a browser or GPU:

```bash
npm run text:compare:test
```

Browser antialiasing and font metrics depend on the platform and output path.
For Linux, also compare an installed font such as DejaVu Sans with
`SUI_TEXT_COMPARE_FONT=/usr/share/fonts/TTF/DejaVuSans.ttf`. For Android,
use the device's Roboto font when checking the portable rasterizer on a desktop;
this checks those font bytes, not Android presentation. Run native device checks
separately. Include grayscale light/dark rows at every scale before assessing
LCD captures: a headless browser can remain grayscale even with LCD requested.
Check the observed render modes in `summary.json` when comparing with SUI's
grayscale default. Aligned scores separate line placement from glyph shape and
coverage; they do not imply identical hinting or rasterization. For coverage and
hinting behavior, see [WGPU rendering policies](text-system.md#wgpu-rendering-policies).

The renderer regression `transformed_text_rasterizes_at_display_resolution`
separately compares scene-scaled text to directly sized text, including retained
layers, zoom-out, and fractional DPI. This avoids confusing scene zoom with DPI.

LCD regressions cover physical RGB/BGR sample direction, grayscale fallback on
devices without dual-source blending, opacity/effect/transform/output eligibility,
retained capability and opacity transitions, font hint-range cache boundaries,
and GPU channel blending against a separately rendered linear-mask reference.

### Grayscale color comparison

Run `npm run text:compare:colors` from the repository root after `npm ci`.
For a pinned Chrome for Testing build, set `SUI_BROWSER_EXECUTABLE` to the
executable path. The command uses the bundled Noto Sans Regular at 20 px and
1×, turns off LCD rendering, and compares unshifted pixels. It writes the
original captures, the SUI alpha mask and `colors.json` under
`target/text-color-compare` or `SUI_TEXT_COMPARE_OUTPUT`.

The [reference formulas](text-system.md#browser-compatibility) come
from Chromium and its pinned Skia revision. The probe checks them in stages.

1. Draw the same glyphs on black and white. Subtracting the two results
   cancels the ink contribution and recovers the corrected mask. The
   transfer sheet covers all 512 combinations of the three-bit color
   channels and all 256 neutral grays. `selected` counts correct mask
   selections. `recognized` counts distinct sets of eight coverage values
   at the same pixel that occur in the calculated ramps.
2. Apply the browser masks to 1,600 opaque and 1,600 varied-opacity pairs.
   The samples include equal colors, primaries, complementary colors,
   grays and seeded random pairs. `chromeBlendMaxError` checks the byte
   arithmetic independently of SUI.
3. `compositing` checks all four combinations of coverage and blend space
   against independent calculations using the raw glyph alpha. It includes
   fully covered pixels and edges. The images are `linear.png` (the default),
   `perceptual-linear.png`, `linear-srgb.png` and `sui.png` (the browser preset).
4. `sameMask` checks the browser preset on partially covered pixels with
   nonzero ink opacity. `vsChrome` includes all differences in
   glyph shape, position and color. The latter counts RGB channels wherever
   either renderer differs from the background. Both skip a two-pixel
   margin at the cell edges and report errors in 8-bit channel values.

On the Linux Chrome 153.0.8010.12 reference, the probe identified 8 masks,
selected all 768 correctly, recognized 147 of 147 signatures and reproduced
the browser's blends exactly. Other Chrome backends can use different
hinting, mask settings or byte rounding. A small average error does not
guarantee identical individual pixels.

### 1. Renderer Quality Matrix

Purpose: verify perceptual text behavior across DPR and light/dark surfaces with metrics that are closer to perceived weight than raw changed-pixel percentages.

Run:

```bash
cargo test -p sinomo-ui-render-wgpu text_coverage_quality_matrix_capture -- --nocapture
```

To also write PNGs:

```bash
SUI_TEXT_COVERAGE_WRITE_PNGS=1 \
cargo test -p sinomo-ui-render-wgpu text_coverage_quality_matrix_capture -- --nocapture
```

Outputs:

- console metrics for 1x, 1.5x, and 2x
- light and dark surfaces
- linear, perceptual with sRGB blending, and LCD RGB policies
- optional PNGs in `target/text-coverage-matrix/`

Primary metrics:

- core luma
- foreground-weight delta from the background
- edge/core coverage ratio
- inked pixel count

Expected signals:

- perceptual coverage should preserve opaque cores and transparent padding,
  while adapting edge weight to the foreground and backdrop
- all DPR variants should produce finite edge/core metrics and nontrivial inked pixels
- optional captures should show distinct policy behavior, especially in small UI labels

### 2. Snapshot Capture Matrix

Purpose: generate human-reviewable native captures for policy combinations, including HiDPI and subpixel order.

Example commands:

```bash
SUI_TEXT_COMPARE_DPI_SCALE=1.0 \
SUI_TEXT_COMPARE_COVERAGE=browser \
cargo run -p sinomo-ui-demo --bin sui-text-render-snapshot

SUI_TEXT_COMPARE_DPI_SCALE=1.5 \
SUI_TEXT_COMPARE_COVERAGE=linear \
cargo run -p sinomo-ui-demo --bin sui-text-render-snapshot

SUI_TEXT_COMPARE_DPI_SCALE=2.0 \
SUI_TEXT_COMPARE_COVERAGE=perceptual \
SUI_TEXT_COMPARE_MODE=lcd \
SUI_TEXT_COMPARE_SUBPIXEL_ORDER=rgb \
cargo run -p sinomo-ui-demo --bin sui-text-render-snapshot
```

Run the following cases at 1×, 1.5× and 2×. For LCD, also set
`SUI_TEXT_COMPARE_MODE=lcd` and `SUI_TEXT_COMPARE_SUBPIXEL_ORDER=rgb`.

| Coverage | Compositing | Purpose |
| --- | --- | --- |
| linear | linear | Default and canvas reference |
| perceptual | linear | Corrected mask in linear light |
| linear | srgb | Encoded blending with raw coverage |
| perceptual | srgb | Browser reference for grayscale and LCD |

Expected signals:

- text remains crisp at 1.5x and 2x
- perceptual and linear are visibly distinct in small labels
- LCD requires `SUI_TEXT_COMPARE_MODE=lcd`, a subpixel order, and eligible output;
  RGB/BGR order alone does not enable it

### Reviewing Captures

Inspect captures at their original resolution as well as magnified. Use aligned
crops to compare stem weight, edge sharpness, and color fringing; use the original
captures and reported offsets to assess placement. Compare light and dark
surfaces at multiple device scales, and repeat on the target platform.

A low numeric difference alone does not establish text quality. Grayscale text
should have no LCD color fringes, while eligible RGB/BGR rendering should retain
the requested channel order. Check that transformed and HiDPI text stays sharp.

## Reporting Template

Keep run-specific results, captures, and investigation notes in an ignored local
directory such as `target/text-rendering-compare/`; do not add development logs
or result histories to the reference documentation. Record each run with:

```text
date:
commit:
machine:
gpu/backend:
os/display:
font:
dpr:
policy:
subpixel order:

performance:
- avg frame:
- p95 frame:
- max frame:
- glyph cache entries/hits/misses:
- atlas misses/upload bytes:
- text bytes/glyph:

quality:
- core luma:
- foreground weight:
- edge/core ratio:
- notes from visual review:
```

For regression tracking, compare against a baseline commit on the same machine. Use relative deltas for timing and upload metrics; avoid hard absolute gates unless the runner is fixed.
