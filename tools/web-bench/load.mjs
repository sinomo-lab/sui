// Measures how the web demo starts: a first visit with empty caches, then
// repeat visits in the same browser profile.
//
//   node tools/web-bench/load.mjs --dist crates/sui-demo/web/dist --output target/web-bench/load
//
// `--mbps` and `--rtt-ms` throttle the connection, which a local server
// otherwise leaves out of the picture entirely.
import { mkdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { chromium } from 'playwright';
import { startServer } from './server.mjs';
import { summarizeTrace } from './trace.mjs';

const TRACE_CATEGORIES = [
  '-*',
  'devtools.timeline',
  'disabled-by-default-devtools.timeline',
  'v8',
  'v8.wasm',
  'loading',
];

function parseArguments(argv) {
  const options = {
    dist: 'crates/sui-demo/web/dist',
    output: null,
    query: '',
    encoding: 'br',
    repeat: 3,
    reloads: 3,
    mbps: 0,
    rttMs: 0,
    cpuThrottle: 1,
    width: 1280,
    height: 800,
    channel: 'chrome',
    headed: false,
    keepTraces: false,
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
      case '--query': options.query = value(); break;
      case '--encoding': options.encoding = value(); break;
      case '--repeat': options.repeat = Number(value()); break;
      case '--reloads': options.reloads = Number(value()); break;
      case '--mbps': options.mbps = Number(value()); break;
      case '--rtt-ms': options.rttMs = Number(value()); break;
      case '--cpu-throttle': options.cpuThrottle = Number(value()); break;
      case '--width': options.width = Number(value()); break;
      case '--height': options.height = Number(value()); break;
      case '--channel': options.channel = value(); break;
      case '--headed': options.headed = true; break;
      case '--keep-traces': options.keepTraces = true; break;
      default: throw new Error(`unknown argument ${argument}`);
    }
  }
  return options;
}

// Runs in the page before any of its scripts.
function instrument() {
  const bench = (window.__suiBench = { marks: {}, memory: null, memorySamples: [] });
  const mark = (name) => {
    if (!(name in bench.marks)) bench.marks[name] = performance.now();
  };
  for (const key of ['instantiateStreaming', 'instantiate']) {
    const native = WebAssembly[key].bind(WebAssembly);
    WebAssembly[key] = async (...args) => {
      mark('wasm-instantiate-start');
      bench.instantiate = key;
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
  // The Wasm memory never shrinks, so its size over time shows the peak.
  const timer = setInterval(() => {
    if (bench.memory) bench.memorySamples.push([performance.now(), bench.memory.buffer.byteLength]);
    if (bench.marks['app-ready'] !== undefined && performance.now() - bench.marks['app-ready'] > 1500) {
      clearInterval(timer);
    }
  }, 10);
}

const round = (value) => (typeof value === 'number' ? Number(value.toFixed(1)) : value);
const mib = (bytes) => Number((bytes / 1048576).toFixed(2));

function median(values) {
  const sorted = values.filter((value) => typeof value === 'number').sort((a, b) => a - b);
  return sorted.length ? sorted[Math.floor((sorted.length - 1) / 2)] : null;
}

/** The main thread's longest tasks, with the event that took most of each. */
function longTasks(trace, limit = 8) {
  const events = trace.traceEvents ?? trace;
  const names = new Map();
  for (const event of events) {
    if (event.ph === 'M' && event.name === 'thread_name') names.set(`${event.pid}:${event.tid}`, event.args?.name);
  }
  const busy = new Map();
  for (const event of events) {
    if (event.ph !== 'X' || event.name !== 'RunTask') continue;
    const key = `${event.pid}:${event.tid}`;
    if (names.get(key) === 'CrRendererMain') busy.set(key, (busy.get(key) ?? 0) + (event.dur ?? 0));
  }
  const mainKey = [...busy.entries()].sort((a, b) => b[1] - a[1])[0]?.[0];
  const main = events
    .filter((event) => event.ph === 'X' && `${event.pid}:${event.tid}` === mainKey)
    .sort((a, b) => a.ts - b.ts);
  const origin = main[0]?.ts ?? 0;
  const tasks = main.filter((event) => event.name === 'RunTask' && (event.dur ?? 0) >= 16_000);
  return tasks
    .sort((a, b) => b.dur - a.dur)
    .slice(0, limit)
    .map((task) => {
      const inside = main.filter(
        (event) => event !== task && event.ts >= task.ts && event.ts + (event.dur ?? 0) <= task.ts + task.dur,
      );
      const longest = inside.sort((a, b) => (b.dur ?? 0) - (a.dur ?? 0)).slice(0, 3);
      return {
        atMs: round((task.ts - origin) / 1000),
        ms: round(task.dur / 1000),
        within: longest.map((event) => {
          const data = event.args?.data ?? {};
          const detail = data.functionName || data.type || (data.url ?? '').split('/').pop() || '';
          return `${event.name}${detail ? `(${detail})` : ''} ${round((event.dur ?? 0) / 1000)} ms`;
        }),
      };
    });
}

/** What V8 did with the Wasm module: compiled it, or took it from its code cache. */
function wasmEvents(trace) {
  const events = trace.traceEvents ?? trace;
  const found = {};
  for (const event of events) {
    const interesting =
      /^v8\.wasm\./.test(event.name ?? '') ||
      /^wasm\.(StartStreamingCompilation|FinishStreamingCompilation|BaselineFinished|SyncCompile|AsyncCompile|Deserialize|InstantiateModule|SerializeModule)/.test(
        event.name ?? '',
      );
    if (!interesting) continue;
    const entry = (found[event.name] ??= { count: 0, ms: 0 });
    entry.count += 1;
    entry.ms = round(entry.ms + (event.dur ?? 0) / 1000);
  }
  let baseline = 0;
  let topTier = 0;
  for (const event of events) {
    if (event.ph !== 'X') continue;
    if (event.name === 'wasm.BaselineCompilation') baseline += event.dur ?? 0;
    if (event.name === 'wasm.TopTierCompilation') topTier += event.dur ?? 0;
  }
  return { events: found, baselineCompileMs: round(baseline / 1000), topTierCompileMs: round(topTier / 1000) };
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  if (!options.output) throw new Error('--output <directory> is required');
  const output = resolve(options.output);
  await mkdir(output, { recursive: true });
  const server = await startServer(resolve(options.dist), { encoding: options.encoding });
  const browser = await chromium.launch({
    headless: !options.headed,
    channel: options.channel,
    args: [
      '--enable-unsafe-webgpu',
      '--disable-backgrounding-occluded-windows',
      '--disable-renderer-backgrounding',
      '--disable-background-timer-throttling',
    ],
  });

  const url = server.url + (options.query ? `?${options.query}` : '');
  const visits = [];
  try {
    for (let repeat = 0; repeat < options.repeat; repeat += 1) {
      // A new context has empty HTTP, Cache Storage and code caches.
      const context = await browser.newContext({
        viewport: { width: options.width, height: options.height },
        deviceScaleFactor: 1,
      });
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', (error) => errors.push(String(error).slice(0, 300)));
      await page.addInitScript(instrument);
      const session = await context.newCDPSession(page);
      if (options.mbps > 0 || options.rttMs > 0) {
        const bytesPerSecond = options.mbps > 0 ? (options.mbps * 1_000_000) / 8 : -1;
        await session.send('Network.enable');
        await session.send('Network.emulateNetworkConditions', {
          offline: false,
          latency: options.rttMs,
          downloadThroughput: bytesPerSecond,
          uploadThroughput: bytesPerSecond,
        });
      }
      if (options.cpuThrottle > 1) {
        await session.send('Emulation.setCPUThrottlingRate', { rate: options.cpuThrottle });
      }

      for (let visit = 0; visit <= options.reloads; visit += 1) {
        const requestsBefore = server.requests.length;
        await browser.startTracing(page, { categories: TRACE_CATEGORIES });
        if (visit === 0) await page.goto(url, { waitUntil: 'load', timeout: 300_000 });
        else await page.reload({ waitUntil: 'load', timeout: 300_000 });
        await page.waitForFunction(() => window.__suiBench?.marks['app-ready'] !== undefined, null, {
          timeout: 300_000,
        });
        await page.waitForTimeout(500);
        const buffer = await browser.stopTracing();
        const trace = JSON.parse(buffer.toString('utf8'));
        if (options.keepTraces) await writeFile(join(output, `load-${repeat}-${visit}.trace.json`), buffer);

        const inPage = await page.evaluate(() => {
          const bench = window.__suiBench;
          const navigation = performance.getEntriesByType('navigation')[0];
          const resources = performance
            .getEntriesByType('resource')
            .filter((entry) => /\.(wasm|otf|ttf|js|json)(\?|$)/.test(entry.name))
            .map((entry) => ({
              name: entry.name.split('/').pop().split('?')[0],
              startMs: entry.startTime,
              endMs: entry.responseEnd,
              transferBytes: entry.transferSize,
              decodedBytes: entry.decodedBodySize,
            }));
          const samples = bench.memorySamples;
          return {
            marks: bench.marks,
            instantiate: bench.instantiate ?? null,
            documentEndMs: navigation?.responseEnd ?? null,
            resources,
            wasmBytesAtReady: bench.memory?.buffer.byteLength ?? null,
            wasmBytesFirst: samples[0]?.[1] ?? null,
            memorySteps: samples.filter((sample, index) => index === 0 || sample[1] !== samples[index - 1][1]),
            assets: window.__suiCompressedAssets?.snapshot() ?? null,
          };
        });
        // Let the cache writes of this visit finish before the next one reads them.
        await page.evaluate(() => window.__suiCompressedAssets?.whenCached());
        await page.waitForTimeout(visit === 0 ? 4000 : 1500);

        const summary = summarizeTrace(trace);
        const served = server.requests.slice(requestsBefore);
        visits.push({
          repeat,
          visit,
          kind: visit === 0 ? 'first' : `repeat-${visit}`,
          marksMs: Object.fromEntries(Object.entries(inPage.marks).map(([name, at]) => [name, round(at)])),
          instantiate: inPage.instantiate,
          documentEndMs: round(inPage.documentEndMs),
          resources: inPage.resources.map((resource) => ({
            ...resource,
            startMs: round(resource.startMs),
            endMs: round(resource.endMs),
          })),
          servedMiB: mib(served.reduce((sum, request) => sum + request.bytes, 0)),
          servedRequests: served.length,
          assetSource: inPage.assets?.encodings ?? null,
          mainBusyMs: summary.main.busyMs,
          longTaskCount: summary.main.longTasks,
          maxTaskMs: summary.main.maxTaskMs,
          longestTasks: longTasks(trace),
          appCalls: summary.app.calls,
          wasm: wasmEvents(trace),
          wasmMemoryMiB: inPage.wasmBytesAtReady === null ? null : mib(inPage.wasmBytesAtReady),
          wasmMemoryStepsMiB: inPage.memorySteps.map(([at, bytes]) => [round(at), mib(bytes)]),
          errors: errors.splice(0),
        });
        const last = visits[visits.length - 1];
        console.log(
          `${last.kind.padEnd(9)} ready ${String(last.marksMs['app-ready']).padStart(8)} ms  ` +
            `wasm running ${String(last.marksMs['wasm-started']).padStart(8)} ms  ` +
            `served ${String(last.servedMiB).padStart(6)} MiB in ${last.servedRequests} requests  ` +
            `main busy ${String(last.mainBusyMs).padStart(7)} ms  longest task ${String(last.maxTaskMs).padStart(6)} ms  ` +
            `wasm memory ${last.wasmMemoryMiB} MiB`,
        );
      }
      await context.close();
    }
  } finally {
    const kinds = [...new Set(visits.map((visit) => visit.kind))];
    const summary = Object.fromEntries(
      kinds.map((kind) => {
        const of = visits.filter((visit) => visit.kind === kind);
        return [
          kind,
          {
            readyMs: median(of.map((visit) => visit.marksMs['app-ready'])),
            wasmStartedMs: median(of.map((visit) => visit.marksMs['wasm-started'])),
            canvasConfiguredMs: median(of.map((visit) => visit.marksMs['canvas-configured'])),
            servedMiB: median(of.map((visit) => visit.servedMiB)),
            mainBusyMs: median(of.map((visit) => visit.mainBusyMs)),
            maxTaskMs: median(of.map((visit) => visit.maxTaskMs)),
            topTierCompileMs: median(of.map((visit) => visit.wasm.topTierCompileMs)),
          },
        ];
      }),
    );
    await writeFile(
      join(output, 'load.json'),
      JSON.stringify(
        {
          meta: {
            date: new Date().toISOString(),
            browser: browser.version(),
            url,
            encoding: options.encoding,
            mbps: options.mbps,
            rttMs: options.rttMs,
            cpuThrottle: options.cpuThrottle,
          },
          summary,
          visits,
        },
        null,
        2,
      ),
    );
    await browser.close();
    await server.close();
  }
  console.log(`\nresults: ${join(output, 'load.json')}`);
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
