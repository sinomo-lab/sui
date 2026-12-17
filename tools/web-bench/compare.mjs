// Compares the frame times and memory of two builds from their results.
//
//   node tools/web-bench/compare.mjs target/web-bench/before target/web-bench/after
//   node tools/web-bench/compare.mjs --before a1,a2 --after b1,b2
//
// Each argument is a directory `run.mjs` wrote, or its `results.json`.
// Several directories for one side pool their runs, which is how to read
// builds measured in turn (before, after, before, after).
import { readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

function parseArguments(argv) {
  const sides = { before: [], after: [] };
  const positional = [];
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === '--before' || argument === '--after') {
      index += 1;
      if (index >= argv.length) throw new Error(`${argument} needs a value`);
      sides[argument.slice(2)].push(...argv[index].split(','));
    } else if (argument.startsWith('--')) {
      throw new Error(`unknown argument ${argument}`);
    } else {
      positional.push(argument);
    }
  }
  if (positional.length === 2 && !sides.before.length && !sides.after.length) {
    sides.before.push(positional[0]);
    sides.after.push(positional[1]);
  } else if (positional.length) {
    throw new Error('give two results, or --before and --after');
  }
  if (!sides.before.length || !sides.after.length) throw new Error('give two results, or --before and --after');
  return sides;
}

function load(path) {
  const file = statSync(path).isDirectory() ? join(path, 'results.json') : path;
  return JSON.parse(readFileSync(file, 'utf8'));
}

/** The timed runs of each scenario, from every report of one side. */
function pool(reports) {
  const scenarios = new Map();
  for (const report of reports) {
    for (const [name, scenario] of Object.entries(report.scenarios)) {
      const runs = scenario.runs.filter((run) => run.pass === 'timing' && run.app);
      scenarios.set(name, [...(scenarios.get(name) ?? []), ...runs]);
    }
  }
  return scenarios;
}

function median(values) {
  const sorted = values.filter((value) => typeof value === 'number').sort((a, b) => a - b);
  return sorted.length ? sorted[Math.floor((sorted.length - 1) / 2)] : null;
}

const fixed = (value, digits = 2) => (value === null ? '-' : value.toFixed(digits));

function describe(runs) {
  const means = runs.map((run) => run.app.frames.mean).filter((value) => value > 0);
  return {
    runs: runs.length,
    mean: median(means),
    low: means.length ? Math.min(...means) : null,
    high: means.length ? Math.max(...means) : null,
    p95: median(runs.map((run) => run.app.frames.p95)),
    wasm: median(runs.map((run) => run.memory?.wasmMiB)),
  };
}

function main() {
  const sides = parseArguments(process.argv.slice(2));
  const reports = { before: sides.before.map(load), after: sides.after.map(load) };
  const before = pool(reports.before);
  const after = pool(reports.after);

  for (const side of ['before', 'after']) {
    const meta = reports[side][0].meta;
    console.log(
      `${side.padEnd(6)} ${reports[side].length} result(s): ${meta.targetHz} Hz ${meta.frameClock} clock, ` +
        `${meta.viewport.width}x${meta.viewport.height} at ${meta.viewport.dpr}x, CPU throttle ${meta.cpuThrottle}, ` +
        `Chrome ${meta.browser}`,
    );
  }
  console.log(
    '\nMean frame time in ms: the median of the runs, with the lowest and highest run.\n' +
      'A change is marked when the two ranges do not overlap.\n',
  );
  console.log(
    `${'scenario'.padEnd(24)} ${'before'.padStart(22)} ${'after'.padStart(22)} ${'change'.padStart(8)}   ` +
      `${'p95 ms'.padStart(13)}   ${'wasm MiB'.padStart(13)}`,
  );
  for (const name of before.keys()) {
    if (!after.has(name)) continue;
    const a = describe(before.get(name));
    const b = describe(after.get(name));
    if (a.mean === null || b.mean === null) {
      console.log(`${name.padEnd(24)} ${'no frames'.padStart(22)} ${''.padStart(22)} ${''.padStart(8)}   ${''.padStart(13)}   ${`${fixed(a.wasm, 1)} ${fixed(b.wasm, 1)}`.padStart(13)}`);
      continue;
    }
    const range = (side) => `${fixed(side.mean, 3)} (${fixed(side.low, 3)}-${fixed(side.high, 3)})`;
    const change = ((b.mean - a.mean) / a.mean) * 100;
    const apart = b.low > a.high || b.high < a.low;
    console.log(
      `${name.padEnd(24)} ${range(a).padStart(22)} ${range(b).padStart(22)} ` +
        `${`${change >= 0 ? '+' : ''}${change.toFixed(1)}%`.padStart(8)} ${apart ? '*' : ' '} ` +
        `${`${fixed(a.p95)} ${fixed(b.p95)}`.padStart(13)}   ${`${fixed(a.wasm, 1)} ${fixed(b.wasm, 1)}`.padStart(13)}`,
    );
  }
}

try {
  main();
} catch (error) {
  console.error(String(error.message ?? error));
  process.exitCode = 1;
}
