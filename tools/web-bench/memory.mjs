// Watches the Wasm memory of the web demo while a scenario repeats.
//
//   node tools/web-bench/memory.mjs --dist crates/sui-demo/web/dist --scenario animation --rounds 8
//
// Wasm memory never shrinks, so what matters is whether it stops growing:
// a cache that fills up levels off after a few rounds, a leak does not.
import { resolve } from 'node:path';
import { chromium } from 'playwright';
import { SCENARIOS } from './scenarios.mjs';
import { startServer } from './server.mjs';

function parseArguments(argv) {
  const options = { dist: 'crates/sui-demo/web/dist', scenarios: null, rounds: 8, width: 1280, height: 800, hz: 60, channel: 'chrome' };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    const value = () => {
      index += 1;
      if (index >= argv.length) throw new Error(`${argument} needs a value`);
      return argv[index];
    };
    switch (argument) {
      case '--dist': options.dist = value(); break;
      case '--scenario': options.scenarios = value().split(','); break;
      case '--rounds': options.rounds = Number(value()); break;
      case '--width': options.width = Number(value()); break;
      case '--height': options.height = Number(value()); break;
      case '--hz': options.hz = Number(value()); break;
      case '--channel': options.channel = value(); break;
      default: throw new Error(`unknown argument ${argument}`);
    }
  }
  return options;
}

// Runs in the page before any of its scripts.
function instrument() {
  const bench = (window.__suiBench = { marks: {}, memory: null });
  for (const key of ['instantiateStreaming', 'instantiate']) {
    const native = WebAssembly[key].bind(WebAssembly);
    WebAssembly[key] = async (...args) => {
      const result = await native(...args);
      const instance = result.instance ?? result;
      for (const exported of Object.values(instance.exports ?? {})) {
        if (exported instanceof WebAssembly.Memory) bench.memory = exported;
      }
      return result;
    };
  }
  window.addEventListener('sui-app-ready', () => (bench.marks['app-ready'] = performance.now()), { once: true });
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function paced(hz, durationMs, action) {
  const start = performance.now();
  const pending = [];
  for (let index = 0; ; index += 1) {
    const due = start + (index * 1000) / hz;
    if (due - start >= durationMs) break;
    while (performance.now() < due) await new Promise(setImmediate);
    pending.push(Promise.resolve(action(index)).catch(() => {}));
  }
  await Promise.all(pending);
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  const names = options.scenarios ?? Object.keys(SCENARIOS);
  const server = await startServer(resolve(options.dist), { encoding: 'br' });
  const browser = await chromium.launch({
    headless: true,
    channel: options.channel,
    args: ['--enable-unsafe-webgpu', '--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding'],
  });
  try {
    for (const name of names) {
      const scenario = SCENARIOS[name];
      if (!scenario) throw new Error(`unknown scenario ${name}`);
      const open = async (semanticDom) => {
        const context = await browser.newContext({
          viewport: { width: options.width, height: options.height },
          deviceScaleFactor: 1,
        });
        const page = await context.newPage();
        await page.addInitScript(instrument);
        const session = await context.newCDPSession(page);
        const url = new URL(server.url);
        for (const [key, value] of Object.entries(scenario.query ?? {})) url.searchParams.set(key, value);
        if (url.searchParams.has('benchmark')) {
          url.searchParams.set('frames', '1');
          url.searchParams.set('warmup', '0');
        }
        if (semanticDom) url.searchParams.set('semantic-dom', semanticDom);
        await page.goto(url.href, { waitUntil: 'load' });
        await page.waitForFunction(() => window.__suiBench?.marks['app-ready'] !== undefined, null, {
          timeout: 120_000,
        });
        await sleep(1000);
        const helpers = {
          page,
          session,
          options,
          hz: options.hz,
          paced,
          sleep,
          scroll: (x, y, deltaY, durationMs) =>
            paced(options.hz, durationMs, () =>
              session.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY }),
            ),
          move: (x, y) => session.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y }),
          nodes: () => page.evaluate(() => window.__suiInteropState?.nodes ?? []),
        };
        return { context, page, helpers };
      };
      // The scenario finds its targets by semantic node, on a page that
      // publishes every node list; the page that is measured is the
      // ordinary one.
      let targets = {};
      if (scenario.discover) {
        const scout = await open('automation');
        targets = await scenario.discover(scout.helpers);
        await scout.context.close();
      }
      const { context, page, helpers } = await open(null);
      await scenario.prepare?.(helpers, targets);
      const read = () =>
        page.evaluate(() => ({
          wasm: window.__suiBench.memory.buffer.byteLength / 1048576,
          frame: window.__suiInteropState?.frameIndex ?? 0,
        }));
      const sizes = [await read()];
      for (let round = 0; round < options.rounds; round += 1) {
        await scenario.run(helpers, targets);
        sizes.push(await read());
      }
      const growth = sizes.slice(1).map((size, index) => size.wasm - sizes[index].wasm);
      const frames = sizes.slice(1).map((size, index) => size.frame - sizes[index].frame);
      console.log(
        `${name.padEnd(22)} start ${sizes[0].wasm.toFixed(1)} MiB  after each round: ` +
          sizes.slice(1).map((size) => size.wasm.toFixed(1)).join(' ') +
          `  | growth per round: ${growth.map((value) => value.toFixed(1)).join(' ')}` +
          `  | frames per round: ${frames.join(' ')}`,
      );
      await context.close();
    }
  } finally {
    await browser.close();
    await server.close();
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
