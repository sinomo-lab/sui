SUI Demo web build

Trunk is integrated for the browser build.

Development server

  cd crates/sui-demo/web
  trunk serve

Or from the workspace root:

  trunk serve --config crates/sui-demo/web/Trunk.toml

Production build

  trunk build --config crates/sui-demo/web/Trunk.toml --release --cargo-profile web-release --locked
  node crates/sui-demo/web/prepare-dist.mjs crates/sui-demo/web/dist

The `web-release` profile optimizes for bundle size with thin LTO and one
codegen unit. The Pages workflow uses the same profile and keeps a 16 MiB
uncompressed Wasm budget. Native release builds retain their existing profile.

Output goes to:

  crates/sui-demo/web/dist

The preparation step writes Brotli and gzip sidecars for compressible assets,
`compression-manifest.json`, and an `_headers` file for static hosts that support
the Cloudflare Pages/Netlify header format. Fingerprinted application assets and
versioned font payloads receive a one-year immutable cache lifetime on those
hosts, while HTML and the manifest remain revalidated.

GitHub Pages always controls its own response headers. It currently serves gzip
but does not negotiate the generated Brotli sidecars or allow a custom cache
lifetime. The browser loader therefore retains the server-decoded Wasm and font
responses in a revisioned Cache Storage entry. Pages supplies gzip on the first
load, while later loads avoid its ten-minute cache limit. Static hosts that
support `_headers` and Brotli negotiation use the immutable response rules and
the generated `.br` sidecars directly. The Pages workflow runs the preparation
step automatically before uploading the artifact.

After startup, `asset-cache-worker.js` adds the fingerprinted JavaScript module
to that same revisioned cache and serves it on later visits. HTML, the
compression manifest, and the worker itself remain revalidated so deployments
can advance without pinning the entry point.

Trunk's Wasm preload remains active for parallel cold-start fetching. On later
visits the service worker satisfies that preload from the same revisioned cache,
so it does not bypass the long-lived cache or start a network transfer.

Loading screen

Startup waits on the Wasm module and both web fonts, so the page shows a
progress bar over the canvas until the first frame. `compression-loader.js`
counts the decoded bytes of those three downloads and reports them through a
`sui-load-progress` window event. With a compression manifest the total is
known up front; without one it uses each unencoded `Content-Length`, and falls
back to an indeterminate bar when the server compresses responses. The screen
fades out two animation frames after the first canvas configuration, and shows
the error instead if startup fails. A renderer that cannot start reaches the
page as an uncaught error. For a browser with no WebGPU adapter, the screen
says that the demo draws with WebGPU ahead of the renderer's message.

Accessibility mirror

By default the page mirrors the app's semantic nodes into DOM elements for
assistive technology. While the nodes keep changing, as on every frame of a
scroll or an animation, the page asks the app for a node list at most every
100 ms through `window.__suiSnapshotNodeIntervalMs`. It updates the mirror
once the content has been still for 100 ms, and every 500 ms while it keeps
moving, so the mirror matches the canvas again shortly after motion stops.
A window that is being resized moves the mirror on the same schedule.
`?semantic-dom=automation` and `?sui-debug=1` follow every frame, as tests
that read the nodes need. `?canvas-only=1` turns the mirror off.

Opening a demo directly

Add `?demo=crt` to the page URL to open **CRT monitor** in the workspace.
Type in the green display, use **SCAN** to toggle the shader, or press
**CLEAR** and **RESET** to empty and restore the sample text.

Benchmark mode

The web build can launch focused benchmark surfaces by query string:

  http://127.0.0.1:8080/?benchmark=retained-text
  http://127.0.0.1:8080/?benchmark=text-editor
  http://127.0.0.1:8080/?benchmark=text-rendering
  http://127.0.0.1:8080/?benchmark=widget-book
  http://127.0.0.1:8080/?benchmark=dev

The development workspace can open a current feature surface directly:

  http://127.0.0.1:8080/?benchmark=dev&demo=rich-documents
  http://127.0.0.1:8080/?benchmark=dev&demo=layout
  http://127.0.0.1:8080/?benchmark=dev&demo=commands

Optional tuning parameters:

  ?benchmark=retained-text&warmup=60&frames=180

Behavior:
- the Rust app selects a focused benchmark surface from the query string
- `benchmark=dev&demo=...` selects a development card without navigating the launcher
- `text-rendering` opens the Text rendering page: the window's text settings, two render policies side by side with a magnifier, and probes for each setting (`text-comparison` still works)
- `text-editor` opens the Text editor page (`text-editing` still works)
- the page runs a requestAnimationFrame benchmark after startup
- results are written into the page overlay and also logged to the browser console as:

  SUI_BENCHMARK_RESULT { ...json... }

Notes:
- Trunk builds ../Cargo.toml as the Rust/WASM asset.
- The config enables --no-default-features plus the web feature.
- `compression-loader.js` is inactive when no compression manifest is present,
  so normal `trunk serve` development keeps using the original assets.
- The watch config includes the `sinomo-ui-demo` package and the workspace root so edits in the Rust sources trigger rebuilds.

Measured benchmark

The frame interval the page reports says whether frames kept coming, not what
each one cost. `tools/web-bench` drives a prepared `dist` in Chrome and
measures the main-thread time of every frame against a 120 Hz budget, the
page's start, and its Wasm memory, and compares two builds:

  npm run web:bench -- --output target/web-bench/results

See `tools/web-bench/README.md`.

Editorial browser regression check

With a web demo running, exercise opening the Editorial engine, animated reflow,
pause/play/reset, resize, and tab switching through SUI's semantic automation:

  npm run web:smoke:editorial -- http://127.0.0.1:8080/

Install the Playwright Chromium browser with `npx playwright install chromium`,
or set `SUI_BROWSER_EXECUTABLE` to an installed Chromium executable. The check
also accepts a deployed demo URL. It fails on browser panics or stopped motion;
a Wasm compile check alone cannot detect unsupported runtime clock calls.

Startup failure check

With a web demo running, load it in a Chromium that has no graphics adapter
and check that the loading screen reports the failure:

  npm run web:smoke:startup-failure -- http://127.0.0.1:8080/

The check starts the browser without a GPU process, so `requestAdapter()`
resolves to null. It fails if the screen stays on its progress bar.
