// Benchmarks a prepared web demo `dist` in Chrome.
//
//   node tools/web-bench/run.mjs --dist crates/sui-demo/web/dist --output target/web-bench/results
//
// Each scenario loads the demo, drives it with real input events through
// the browser, and records a Chrome trace of the measured part. See
// README.md for what the numbers mean.
import { mkdir, readdir, stat, writeFile } from 'node:fs/promises';
import { cpus } from 'node:os';
import { join, resolve } from 'node:path';
import { chromium } from 'playwright';
import { SCENARIOS } from './scenarios.mjs';
import { startServer } from './server.mjs';
import { summarizeProfile } from './profile.mjs';
import { summarizeTrace } from './trace.mjs';

const TRACE_CATEGORIES = [
  '-*',
  'devtools.timeline',
  'disabled-by-default-devtools.timeline',
  'v8',
  'v8.wasm',
  'benchmark',
  'cc',
];

function parseArguments(argv) {
  const options = {
    dist: 'crates/sui-demo/web/dist',
    output: null,
    scenarios: null,
    semanticDom: 'accessibility',
    width: 1280,
    height: 800,
    dpr: 1,
    hz: 120,
    frameClock: 'auto',
    cpuThrottle: 1,
    repeat: 3,
    encoding: 'br',
    channel: 'chrome',
    headed: false,
    profile: false,
    counts: false,
    screenshots: false,
    keepTraces: false,
    cold: false,
    list: false,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    const value = () => {
      index += 1;
      if (index >= argv.length) throw new Error(`${argument} needs a value`);
      return argv[index];
    };
    switch (argument) {
      case '--dist': options.dist = value(); break;
      case '--output': options.output = value(); break;
      case '--scenario': options.scenarios = value().split(','); break;
      case '--semantic-dom': options.semanticDom = value(); break;
      case '--width': options.width = Number(value()); break;
      case '--height': options.height = Number(value()); break;
      case '--dpr': options.dpr = Number(value()); break;
      case '--hz': options.hz = Number(value()); break;
      case '--frame-clock': options.frameClock = value(); break;
      case '--cpu-throttle': options.cpuThrottle = Number(value()); break;
      case '--repeat': options.repeat = Number(value()); break;
      case '--encoding': options.encoding = value(); break;
      case '--channel': options.channel = value(); break;
      case '--headed': options.headed = true; break;
      case '--profile': options.profile = true; break;
      case '--counts': options.counts = true; break;
      case '--screenshots': options.screenshots = true; break;
      case '--keep-traces': options.keepTraces = true; break;
      case '--cold': options.cold = true; break;
      case '--list': options.list = true; break;
      default: throw new Error(`unknown argument ${argument}`);
    }
  }
  if (!['auto', 'display', 'paced'].includes(options.frameClock)) {
    throw new Error('--frame-clock is auto, display or paced');
  }
  if (!(options.hz > 0)) throw new Error('--hz must be positive');
  return options;
}

const BROWSER_ARGUMENTS = [
  '--enable-unsafe-webgpu',
  // A covered or unfocused window must keep its frame rate.
  '--disable-backgrounding-occluded-windows',
  '--disable-renderer-backgrounding',
  '--disable-background-timer-throttling',
];
// Lets the browser produce frames as fast as it is asked to, for the paced
// frame clock to ask at the target rate.
const UNLIMITED_FRAME_RATE = ['--disable-frame-rate-limit', '--disable-gpu-vsync'];

/** The rate the browser runs animation frames at, on the display it has. */
async function displayFrameRate(browser) {
  const page = await browser.newPage();
  try {
    return await page.evaluate(
      () =>
        new Promise((done) => {
          const stamps = [];
          const tick = (stamp) => {
            stamps.push(stamp);
            if (stamp - stamps[0] < 1500) requestAnimationFrame(tick);
            else done(((stamps.length - 1) * 1000) / (stamp - stamps[0]));
          };
          requestAnimationFrame(tick);
        }),
    );
  } finally {
    await page.close();
  }
}

// Runs in the page before any of its scripts.
function instrument({ countCalls, pacedHz }) {
  const bench = (window.__suiBench = {
    marks: {},
    memory: null,
    gpuFrames: 0,
    counts: {},
    bytes: {},
  });
  const mark = (name) => {
    if (!(name in bench.marks)) bench.marks[name] = performance.now();
  };
  for (const key of ['instantiateStreaming', 'instantiate']) {
    const native = WebAssembly[key].bind(WebAssembly);
    WebAssembly[key] = async (...args) => {
      mark('wasm-instantiate-start');
      const result = await native(...args);
      mark('wasm-instantiate-end');
      const instance = result.instance ?? result;
      for (const exported of Object.values(instance.exports ?? {})) {
        if (exported instanceof WebAssembly.Memory) bench.memory = exported;
      }
      return result;
    };
  }
  for (const [event, name] of [
    ['TrunkApplicationStarted', 'wasm-started'],
    ['sui-canvas-configured', 'canvas-configured'],
    ['sui-app-ready', 'app-ready'],
  ]) {
    window.addEventListener(event, () => mark(name), { once: true });
  }

  if (pacedHz) {
    // A frame clock at `pacedHz`, for a browser whose own display runs at
    // another rate. Callbacks wait for the next tick of the clock, and then
    // go to the browser's unlimited `requestAnimationFrame` one by one, so
    // that a trace shows them just as it does on a display of that rate.
    const period = 1000 / pacedHz;
    const request = window.requestAnimationFrame.bind(window);
    const cancel = window.cancelAnimationFrame.bind(window);
    const origin = performance.now();
    let waiting = new Map();
    const requested = new Map();
    let nextId = 1;
    let timer = 0;

    // With its frame rate unlimited, the browser still waits out a sixtieth
    // of a second after a frame that changed nothing on the page, and an
    // input event or a callback that draws nothing makes such a frame. A
    // one-pixel change in every frame the benchmark causes keeps the
    // browser from waiting, as a display at the target rate would.
    let pixel = null;
    let flipped = false;
    const change = () => {
      if (!pixel) {
        if (!document.documentElement) return;
        pixel = document.createElement('div');
        pixel.style.cssText =
          'position:fixed;left:0;top:0;width:1px;height:1px;z-index:2147483647;' +
          'pointer-events:none;background:rgba(0,0,0,0.02);will-change:transform';
        document.documentElement.appendChild(pixel);
      }
      flipped = !flipped;
      pixel.style.transform = flipped ? 'translateX(1px)' : 'none';
    };
    for (const type of ['wheel', 'pointermove', 'pointerdown', 'pointerup', 'keydown', 'keyup']) {
      window.addEventListener(type, change, { capture: true, passive: true });
    }

    // Wheel events for the paced clock come from the page itself. Those
    // the browser's debugging interface sends arrive in pairs, a wheel
    // event and the end of its gesture, and the page never sees the second
    // one, which leaves a frame that changes nothing. One event goes out
    // halfway between two ticks of the clock, so that each frame has
    // exactly one to show whichever way the timers drift.
    bench.wheel = (x, y, deltaY, durationMs) =>
      new Promise((done) => {
        const canvas = document.getElementById('sui-main-canvas');
        const start = performance.now();
        let sent = 0;
        const next = () => {
          const now = performance.now() - origin;
          return (Math.floor(now / period + 0.5) + 1) * period - period / 2 - now;
        };
        const step = () => {
          if (performance.now() - start >= durationMs) {
            done(sent);
            return;
          }
          canvas.dispatchEvent(
            new WheelEvent('wheel', {
              clientX: x,
              clientY: y,
              deltaY,
              deltaMode: 0,
              bubbles: true,
              cancelable: true,
              view: window,
            }),
          );
          sent += 1;
          setTimeout(step, next());
        };
        setTimeout(step, next());
      });

    const tick = () => {
      timer = 0;
      const callbacks = waiting;
      waiting = new Map();
      requested.clear();
      change();
      for (const [id, callback] of callbacks) requested.set(id, request(callback));
    };
    window.requestAnimationFrame = (callback) => {
      const id = nextId;
      nextId += 1;
      waiting.set(id, callback);
      if (!timer) {
        const now = performance.now() - origin;
        timer = setTimeout(tick, Math.ceil((now + 0.25) / period) * period - now);
      }
      return id;
    };
    window.cancelAnimationFrame = (id) => {
      if (!waiting.delete(id) && requested.has(id)) cancel(requested.get(id));
    };
  }

  if (!countCalls) return;
  // Counts WebGPU calls, to show what a frame asks of the GPU process.
  // The wrappers cost time themselves, so runs that count are not timed.
  const count = (name, bytes = 0) => {
    bench.counts[name] = (bench.counts[name] ?? 0) + 1;
    if (bytes) bench.bytes[name] = (bench.bytes[name] ?? 0) + bytes;
  };
  const wrap = (prototype, method, bytesOf) => {
    const native = prototype?.[method];
    if (typeof native !== 'function') return;
    prototype[method] = function (...args) {
      count(method, bytesOf ? bytesOf(args) : 0);
      return native.apply(this, args);
    };
  };
  const viewBytes = (data, offset, size) =>
    size ?? (data?.byteLength ?? 0) - (offset ?? 0) * (data?.BYTES_PER_ELEMENT ?? 1);
  const install = () => {
    if (!window.GPUDevice) return;
    for (const method of [
      'createBuffer', 'createTexture', 'createBindGroup', 'createBindGroupLayout', 'createSampler',
      'createShaderModule', 'createRenderPipeline', 'createPipelineLayout', 'createCommandEncoder',
    ]) {
      wrap(GPUDevice.prototype, method);
    }
    wrap(GPUQueue.prototype, 'submit');
    wrap(GPUQueue.prototype, 'writeBuffer', (a) => viewBytes(a[2], a[3], a[4]));
    wrap(GPUQueue.prototype, 'writeTexture', (a) => a[1]?.byteLength ?? 0);
    wrap(GPUTexture.prototype, 'createView');
    wrap(GPUCommandEncoder.prototype, 'beginRenderPass');
    wrap(GPUCommandEncoder.prototype, 'copyTextureToTexture');
    for (const method of [
      'setPipeline', 'setBindGroup', 'setVertexBuffer', 'setIndexBuffer', 'setScissorRect',
      'setViewport', 'draw', 'drawIndexed',
    ]) {
      wrap(GPURenderPassEncoder.prototype, method);
    }
    const getCurrentTexture = GPUCanvasContext.prototype.getCurrentTexture;
    GPUCanvasContext.prototype.getCurrentTexture = function (...args) {
      bench.gpuFrames += 1;
      return getCurrentTexture.apply(this, args);
    };
  };
  install();
}

/** Calls `action(index)` at `hz` for `durationMs`, without drifting. */
async function paced(hz, durationMs, action) {
  const start = performance.now();
  const pending = [];
  for (let index = 0; ; index += 1) {
    const due = start + (index * 1000) / hz;
    if (due - start >= durationMs) break;
    // Node's timers are too coarse on Windows to pace input at 60 Hz or more.
    while (performance.now() < due) await new Promise(setImmediate);
    pending.push(Promise.resolve(action(index)).catch(() => {}));
  }
  await Promise.all(pending);
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function directorySizes(dist) {
  const sizes = {};
  for (const name of await readdir(dist)) {
    const info = await stat(join(dist, name));
    if (info.isFile()) sizes[name] = info.size;
  }
  return sizes;
}

function medianOf(runs, pick) {
  const values = runs.map(pick).filter((value) => typeof value === 'number' && Number.isFinite(value));
  if (!values.length) return null;
  values.sort((a, b) => a - b);
  return values[Math.floor((values.length - 1) / 2)];
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  if (options.list) {
    for (const [name, scenario] of Object.entries(SCENARIOS)) {
      console.log(`${name.padEnd(24)} ${scenario.description}`);
    }
    return;
  }
  const names = options.scenarios ?? Object.keys(SCENARIOS);
  for (const name of names) {
    if (!SCENARIOS[name]) throw new Error(`unknown scenario ${name}; see --list`);
  }
  if (!options.output) throw new Error('--output <directory> is required');
  const output = resolve(options.output);
  await mkdir(output, { recursive: true });

  const dist = resolve(options.dist);
  const server = await startServer(dist, { encoding: options.encoding });
  const launch = (extra = []) =>
    chromium.launch({
      headless: !options.headed,
      channel: options.channel,
      // The app sizes its canvas by the device pixels the browser really
      // has, which an emulated device pixel ratio alone does not change.
      args: [...BROWSER_ARGUMENTS, `--force-device-scale-factor=${options.dpr}`, ...extra],
    });
  // Frames come at the target rate from the display where it has that
  // rate, and from the paced clock where it does not: in a headless
  // browser, over remote desktop, on a slower monitor.
  let browser = await launch();
  const displayHz = await displayFrameRate(browser);
  const pacedClock =
    options.frameClock === 'paced' ||
    (options.frameClock === 'auto' && Math.abs(displayHz - options.hz) / options.hz > 0.05);
  if (pacedClock) {
    await browser.close();
    browser = await launch(UNLIMITED_FRAME_RATE);
  }
  const pacedHz = pacedClock ? options.hz : 0;
  const budgetMs = 1000 / options.hz;
  console.log(
    `target ${options.hz} Hz (${budgetMs.toFixed(2)} ms a frame), ` +
      (pacedClock
        ? `paced: the browser's display runs at ${displayHz.toFixed(1)} Hz`
        : `from the display at ${displayHz.toFixed(1)} Hz`),
  );
  const browserSession = await browser.newBrowserCDPSession();
  const processCpu = async () => {
    const { processInfo } = await browserSession.send('SystemInfo.getProcessInfo');
    const seconds = {};
    for (const info of processInfo) seconds[info.type] = (seconds[info.type] ?? 0) + info.cpuTime;
    return seconds;
  };

  const report = {
    meta: {
      date: new Date().toISOString(),
      browser: browser.version(),
      headed: options.headed,
      cpu: cpus()[0]?.model ?? null,
      targetHz: options.hz,
      frameBudgetMs: Number(budgetMs.toFixed(3)),
      frameClock: pacedClock ? 'paced' : 'display',
      displayHz: Number(displayHz.toFixed(1)),
      viewport: { width: options.width, height: options.height, dpr: options.dpr },
      semanticDom: options.semanticDom,
      cpuThrottle: options.cpuThrottle,
      cold: options.cold,
      encoding: options.encoding,
      repeat: options.repeat,
      distBytes: await directorySizes(dist),
      gpu: null,
    },
    scenarios: {},
  };

  const urlFor = (scenario, semanticDom) => {
    const url = new URL(server.url);
    for (const [key, value] of Object.entries(scenario.query ?? {})) url.searchParams.set(key, value);
    if (url.searchParams.has('benchmark')) {
      // The page's own frame-interval loop would keep frames coming.
      url.searchParams.set('frames', '1');
      url.searchParams.set('warmup', '0');
    }
    if (semanticDom === 'off') url.searchParams.set('canvas-only', '1');
    else if (semanticDom !== 'accessibility') url.searchParams.set('semantic-dom', semanticDom);
    return url.href;
  };

  const openPage = async (scenario, semanticDom, { countCalls = false } = {}) => {
    const context = await browser.newContext({
      viewport: { width: options.width, height: options.height },
      deviceScaleFactor: options.dpr,
    });
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (error) => errors.push(String(error).slice(0, 300)));
    page.on('console', (message) => {
      if (message.type() === 'error') errors.push(message.text().slice(0, 300));
    });
    await page.addInitScript(instrument, { countCalls, pacedHz });
    const session = await context.newCDPSession(page);
    if (options.cpuThrottle > 1) {
      await session.send('Emulation.setCPUThrottlingRate', { rate: options.cpuThrottle });
    }
    const navigationStart = performance.now();
    await page.goto(urlFor(scenario, semanticDom), { waitUntil: 'load' });
    await page.waitForFunction(() => window.__suiBench?.marks['app-ready'] !== undefined, null, {
      timeout: 120_000,
    });
    const readyAfterMs = performance.now() - navigationStart;
    const canvas = await page.evaluate(() => {
      const element = document.getElementById('sui-main-canvas');
      return [element.width, element.height];
    });
    const expected = [Math.round(options.width * options.dpr), Math.round(options.height * options.dpr)];
    if (Math.abs(canvas[0] - expected[0]) > 1 || Math.abs(canvas[1] - expected[1]) > 1) {
      throw new Error(
        `the canvas is ${canvas.join(' by ')} pixels where the viewport and --dpr ask for ${expected.join(' by ')}: ` +
          'the browser is not at this device pixel ratio',
      );
    }
    const helpers = {
      page,
      session,
      options,
      hz: options.hz,
      paced,
      sleep,
      // Wheel events of `deltaY` each at the target rate, for `durationMs`.
      scroll: (x, y, deltaY, durationMs) =>
        pacedClock
          ? page.evaluate(
              ([px, py, delta, duration]) => window.__suiBench.wheel(px, py, delta, duration),
              [x, y, deltaY, durationMs],
            )
          : paced(options.hz, durationMs, () =>
              session.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY }),
            ),
      move: (x, y) => session.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y }),
      nodes: () => page.evaluate(() => window.__suiInteropState?.nodes ?? []),
    };
    return { context, page, session, errors, helpers, readyAfterMs };
  };

  // A scenario finds what it acts on by semantic node, which only a page
  // that mirrors its nodes has. A canvas-only run takes the positions from
  // a mirrored page of the same size first.
  const discover = async (scenario) => {
    if (!scenario.discover) return {};
    const { context, helpers } = await openPage(scenario, 'automation');
    try {
      await sleep(500);
      return await scenario.discover(helpers);
    } finally {
      await context.close();
    }
  };

  try {
    for (const name of names) {
      const scenario = SCENARIOS[name];
      const targets = await discover(scenario);
      const runs = [];
      const passes = [];
      for (let index = 0; index < options.repeat; index += 1) passes.push('timing');
      if (options.counts) passes.push('counts');
      if (options.profile) passes.push('profile');

      for (const [passIndex, pass] of passes.entries()) {
        const { context, page, session, errors, helpers, readyAfterMs } = await openPage(
          scenario,
          options.semanticDom,
          { countCalls: pass === 'counts' },
        );
        try {
          if (!report.meta.gpu) {
            report.meta.gpu = await page.evaluate(async () => {
              const adapter = await navigator.gpu?.requestAdapter();
              const info = adapter?.info;
              return info
                ? { vendor: info.vendor, architecture: info.architecture, fallback: info.isFallbackAdapter ?? null }
                : null;
            });
          }
          await sleep(scenario.settleMs ?? 1000);
          await scenario.prepare?.(helpers, targets);
          if (!options.cold && scenario.warm) {
            await scenario.warm(helpers, targets);
            // Lets the browser finish optimizing the code that just ran.
            await sleep(1500);
          }
          if (options.screenshots && passIndex === 0) {
            await page.screenshot({ path: join(output, `${name}-before.png`) });
          }

          const before = await page.evaluate(() => ({
            wasmBytes: window.__suiBench.memory?.buffer.byteLength ?? null,
            jsHeapBytes: performance.memory?.usedJSHeapSize ?? null,
            gpuFrames: window.__suiBench.gpuFrames,
            counts: { ...window.__suiBench.counts },
            bytes: { ...window.__suiBench.bytes },
            frameIndex: window.__suiInteropState?.frameIndex ?? null,
          }));
          const cpuBefore = await processCpu();
          if (pass === 'profile') {
            await session.send('Profiler.enable');
            await session.send('Profiler.setSamplingInterval', { interval: 100 });
            await session.send('Profiler.start');
          } else if (pass === 'timing') {
            await browser.startTracing(page, { categories: TRACE_CATEGORIES });
          }
          const startedAt = performance.now();
          await scenario.run(helpers, targets);
          const elapsedMs = performance.now() - startedAt;

          let run = { pass, elapsedMs: Number(elapsedMs.toFixed(1)), readyAfterMs: Number(readyAfterMs.toFixed(1)) };
          if (pass === 'profile') {
            const { profile } = await session.send('Profiler.stop');
            await writeFile(join(output, `${name}.cpuprofile`), JSON.stringify(profile));
            run.profile = summarizeProfile(profile);
          } else if (pass === 'timing') {
            const buffer = await browser.stopTracing();
            if (options.keepTraces) await writeFile(join(output, `${name}-${passIndex}.trace.json`), buffer);
            run = { ...run, ...summarizeTrace(JSON.parse(buffer.toString('utf8')), { budgetMs }) };
          }
          const cpuAfter = await processCpu();
          const after = await page.evaluate(() => ({
            wasmBytes: window.__suiBench.memory?.buffer.byteLength ?? null,
            jsHeapBytes: performance.memory?.usedJSHeapSize ?? null,
            gpuFrames: window.__suiBench.gpuFrames,
            counts: { ...window.__suiBench.counts },
            bytes: { ...window.__suiBench.bytes },
            frameIndex: window.__suiInteropState?.frameIndex ?? null,
          }));
          run.processCpuMs = Object.fromEntries(
            Object.keys(cpuAfter).map((type) => [
              type,
              Number((((cpuAfter[type] ?? 0) - (cpuBefore[type] ?? 0)) * 1000).toFixed(1)),
            ]),
          );
          run.memory = {
            wasmMiB: after.wasmBytes === null ? null : Number((after.wasmBytes / 1048576).toFixed(1)),
            wasmGrowthMiB:
              after.wasmBytes === null ? null : Number(((after.wasmBytes - before.wasmBytes) / 1048576).toFixed(2)),
            jsHeapMiB: after.jsHeapBytes === null ? null : Number((after.jsHeapBytes / 1048576).toFixed(1)),
          };
          if (after.frameIndex !== null && before.frameIndex !== null) {
            run.appFrames = after.frameIndex - before.frameIndex;
          }
          if (pass === 'counts') {
            const frames = after.gpuFrames - before.gpuFrames;
            const perFrame = {};
            for (const [method, total] of Object.entries(after.counts)) {
              const delta = total - (before.counts[method] ?? 0);
              if (delta) perFrame[method] = Number((delta / Math.max(1, frames)).toFixed(2));
            }
            const bytesPerFrame = {};
            for (const [method, total] of Object.entries(after.bytes)) {
              const delta = total - (before.bytes[method] ?? 0);
              if (delta) bytesPerFrame[method] = Math.round(delta / Math.max(1, frames));
            }
            run.gpuCalls = { frames, perFrame, bytesPerFrame };
          }
          if (options.screenshots && passIndex === 0) {
            await page.screenshot({ path: join(output, `${name}-after.png`) });
          }
          if (errors.length) run.errors = errors.slice(0, 5);
          runs.push(run);
        } finally {
          await context.close();
        }
      }

      const timing = runs.filter((run) => run.pass === 'timing');
      const summary = {
        description: scenario.description,
        frames: medianOf(timing, (run) => run.app?.frames.count),
        frameMeanMs: medianOf(timing, (run) => run.app?.frames.mean),
        frameP50Ms: medianOf(timing, (run) => run.app?.frames.p50),
        frameP95Ms: medianOf(timing, (run) => run.app?.frames.p95),
        frameMaxMs: Math.max(0, ...timing.map((run) => run.app?.frames.max ?? 0)),
        framesOverBudget: medianOf(timing, (run) => run.app?.framesOverBudget),
        framesPerSecond: medianOf(timing, (run) => run.app?.cadence.framesPerSecond),
        // Frames arrive one after another only where the scenario keeps
        // them coming; elsewhere the gaps between them are the input's.
        lateFrames: scenario.continuous ? medianOf(timing, (run) => run.app?.cadence.late) : null,
        mainBusyPercent: medianOf(timing, (run) => run.main?.busyPercent),
        appPercent: medianOf(timing, (run) => run.app?.percent),
        longTasks: medianOf(timing, (run) => run.main?.longTasks),
        dropped: medianOf(timing, (run) => run.compositor?.dropped),
        presented: medianOf(timing, (run) => run.compositor?.presented),
        rendererCpuMs: medianOf(timing, (run) => run.processCpuMs?.renderer),
        gpuCpuMs: medianOf(timing, (run) => run.processCpuMs?.GPU),
        wasmMiB: medianOf(runs, (run) => run.memory?.wasmMiB),
        wasmGrowthMiB: Math.max(0, ...runs.map((run) => run.memory?.wasmGrowthMiB ?? 0)),
        durationMs: medianOf(timing, (run) => run.durationMs),
      };
      report.scenarios[name] = { summary, runs };
      const s = summary;
      console.log(
        `${name.padEnd(24)} frames ${String(s.frames ?? '-').padStart(4)}  ` +
          `p50 ${String(s.frameP50Ms ?? '-').padStart(7)} ms  p95 ${String(s.frameP95Ms ?? '-').padStart(7)} ms  ` +
          `max ${String(s.frameMaxMs).padStart(7)} ms  over budget ${String(s.framesOverBudget ?? '-').padStart(3)}  ` +
          `${String(s.framesPerSecond ?? '-').padStart(5)} fps  late ${String(s.lateFrames ?? '-').padStart(3)}  ` +
          `main ${String(s.mainBusyPercent ?? '-').padStart(5)}%  ` +
          `gpu-proc ${String(s.gpuCpuMs ?? '-').padStart(6)} ms  wasm ${s.wasmMiB} MiB (+${s.wasmGrowthMiB})`,
      );
    }
  } finally {
    await writeFile(join(output, 'results.json'), JSON.stringify(report, null, 2));
    await browser.close();
    await server.close();
  }
  console.log(`\nresults: ${join(output, 'results.json')}`);
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
