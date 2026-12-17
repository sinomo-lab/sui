# Web demo benchmark

Measures the web demo in Chrome: how long each frame keeps the page's main
thread, whether frames arrive at the target rate, how the page starts, and
what happens to the Wasm memory. It drives the real build with real input
and reads Chrome's own trace, so the numbers include the browser's share.

The target is 120 Hz, which gives a frame 8.33 ms. Change it with `--hz`.

## Run

Build and prepare the demo as for a deployment, then point the runner at it:

```sh
trunk build --config crates/sui-demo/web/Trunk.toml --release --cargo-profile web-release --locked
node crates/sui-demo/web/prepare-dist.mjs crates/sui-demo/web/dist
npm run web:bench -- --output target/web-bench/results
npm run web:bench:load -- --output target/web-bench/load
npm run web:bench:memory -- --scenario animation,editorial
```

The runner uses the installed Chrome (`--channel chrome`), headless unless
`--headed` is given, with the machine's own graphics adapter. It serves the
`dist` itself, with the Brotli or gzip sidecars and cache headers of a static
host (`--encoding br`, `gzip` or `none`); `trunk serve` sends neither. Use
`--dist` for a build in another directory, and `--encoding none` for one that
`prepare-dist.mjs` has not been run on.

`npm run web:bench -- --list` names the scenarios. `--scenario a,b` picks
some. Each one loads a page of the demo, finds what it acts on by semantic
node, warms up, and then scrolls, moves the pointer, types, resizes, draws or
just watches an animation for a few seconds. They are in `scenarios.mjs`.

| Option | Effect |
| --- | --- |
| `--repeat 3` | Timed runs of each scenario; the summary takes their median. |
| `--cold` | Skips the warm-up: the numbers of the first interaction after loading. |
| `--cpu-throttle 4` | Chrome's CPU throttling, for a slower processor. |
| `--dpr 2` | Device pixel ratio; with 1280 by 800 it is a 2560 by 1600 canvas. |
| `--semantic-dom off` | Loads the page with `?canvas-only=1`, without the accessibility mirror. |
| `--profile` | One more run under V8's sampling profiler; writes `<scenario>.cpuprofile`. |
| `--counts` | One more run that counts WebGPU calls and uploaded bytes for each frame. |
| `--keep-traces` | Keeps each timed run's Chrome trace, to open in the Performance panel. |
| `--screenshots` | Saves the page before and after the first run of each scenario. |

The app sizes its canvas by the device pixels the browser really has, which
an emulated device pixel ratio does not change. The runner therefore starts
Chrome at the scale `--dpr` names, and stops if the canvas does not come out
at the size that scale gives.

## What a timed run reports

- **frames**, **p50**, **p95**, **max**: the app's frames, and the time each
  one kept the main thread: the call from the browser into the app's
  animation-frame callback, with the Wasm code and the WebGPU calls it makes.
- **over budget**: frames longer than one frame at the target rate.
- **fps** and **late**: how many frames started each second, and how many
  started more than a frame and a half after the one before. `late` is only
  given where the scenario asks for a frame at every tick.
- **main**: the share of the measured time the main thread was busy, with
  the browser's own layout, painting and the page's scripts.
- **gpu-proc**: CPU time of the browser's GPU process.
- **wasm**: the size of the Wasm memory at the end, and how much it grew
  during the run. It never shrinks.

`results.json` has every run in full: each kind of call into the app (frame,
input event by type, timer), garbage collection, Wasm functions compiled
during the run, and the compositor's count of presented and dropped frames.

## Comparing two builds

Give each build its own output directory and compare the two:

```sh
npm run web:bench:compare -- target/web-bench/before target/web-bench/after
```

It prints the mean frame time of each scenario with the lowest and highest
run, and marks a change whose two ranges do not overlap.

Runs of one build taken an hour apart differ by a few percent with nothing
changed, which is enough to show a regression that is not there or hide one
that is. For a difference of that size, measure the builds in turn, each
into a directory of its own, and pool them:

```sh
npm run web:bench:compare -- --before before1,before2 --after after1,after2
```

A change that frees memory can slow the first interactions after loading.
Wasm memory grows in steps, each of which costs the browser about a tenth of
a millisecond whatever its size, and a build that starts with less free
memory takes more of them while it warms up. The `wasm` column shows the
growth during a run, and `--cold` measures those first interactions.

## The frame clock

Frames come at the target rate from the display where the browser's display
has that rate: `frameClock` is `display` in `results.json`. Run `--headed`
on a monitor of that rate to get this.

Where it has another rate, as in a headless browser, over remote desktop or
on a slower monitor, the runner starts Chrome with its frame rate unlimited
and replaces `requestAnimationFrame` with a clock that ticks at the target
rate: `frameClock` is `paced`. Two things then differ from a real display,
and both are the benchmark's doing:

- Every frame the clock or an input event causes changes one pixel of the
  page. Without that, Chrome with an unlimited frame rate waits a sixtieth of
  a second after any frame that changed nothing.
- Wheel events are made in the page, one between every two ticks. Those
  that Chrome's debugging interface sends come in pairs of a wheel event and
  the end of its gesture, and the second makes a frame that changes nothing.

The time of each frame is measured the same way under both clocks. `fps`,
`late`, `gpu-proc` and the compositor's counts describe the paced clock's
pipeline, which is close to a display's but not the same; with
`--cpu-throttle` the clock's own timers slow down too, so read only the frame
times of a throttled paced run. `--frame-clock display` or `paced` forces one.

## Profiles

`--profile` writes a `.cpuprofile` for each scenario, which Chrome's
Performance panel opens. To read one here:

```sh
npm run web:bench:profile -- target/web-bench/results/editorial.cpuprofile
npm run web:bench:profile -- <profile> --match "sui_text|cosmic_text" --top 40
npm run web:bench:profile -- <profile> --callers "dlmalloc.*::malloc$"
```

The first prints where the main thread's time went by kind of code and by
Rust crate, then the functions with the most time of their own and the most
time with everything they call. `--match` keeps the functions whose names
match, and `--callers` says who calls them.

The deployed Wasm has no function names, so its profile shows only
`wasm-function[123]`. For names, run the same steps as Trunk on the same
compiled module, but keep the name section:

```sh
wasm-bindgen --target web --no-typescript --out-dir target/web-bench/named \
  --out-name sinomo-ui-demo target/wasm32-unknown-unknown/web-release/sui_demo_app.wasm
wasm-opt -Os -g -o target/web-bench/named/named.wasm target/web-bench/named/sinomo-ui-demo_bg.wasm
```

Copy `dist` without its `.br` and `.gz` files and its
`compression-manifest.json`, put `named.wasm` in as `sinomo-ui-demo_bg.wasm`,
and run with `--dist <that copy> --encoding none --profile`. The code is the
same as the deployed module's; only the names are added. `wasm-opt` is in
Trunk's cache directory if it is not on the path.

## Loading and memory

`load.mjs` loads the page in a fresh browser profile and then reloads it,
and reports when the first frame was ready, what the server sent, how busy
the main thread was, what V8 did with the Wasm module, and how the Wasm
memory grew. `--mbps` and `--rtt-ms` throttle the connection: on a local
server the download otherwise takes no time at all.

`memory.mjs` repeats a scenario (`--rounds 8`) and prints the Wasm memory
after every round. A cache that fills up stops growing after a few rounds; a
leak does not. It runs at the display's own frame rate.
