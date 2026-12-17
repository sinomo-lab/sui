// Reads a V8 sampling CPU profile of the web demo and reports where the
// main thread's time went. Function names inside the Wasm module need a
// build that kept its name section; see README.md.
//
//   node tools/web-bench/profile.mjs target/web-bench/results/editorial.cpuprofile
//   node tools/web-bench/profile.mjs <profile> --top 40 --match "sui_text|cosmic_text"
//   node tools/web-bench/profile.mjs <profile> --callers "dlmalloc.*::malloc$"
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const round = (value) => Number(value.toFixed(2));

/** A demangled Rust symbol without the hash that follows each crate name. */
export function plainName(name) {
  return name.replace(/\[[0-9a-f]{8,}\]/g, '');
}

/** The crate a demangled Rust symbol belongs to, as far as its name tells. */
export function crateOf(name) {
  let text = plainName(name);
  // `<sui_core::Rect as core::fmt::Debug>::fmt` belongs to the type's crate.
  while (/^[<&*\[(]/.test(text)) {
    text = text.replace(/^[<&*\[(]+(mut |const |dyn )*/, '');
  }
  const match = /^([A-Za-z_][A-Za-z0-9_]*)::/.exec(text);
  return match ? match[1] : '(other)';
}

function kindOf(frame) {
  const url = frame.url ?? '';
  const name = frame.functionName ?? '';
  if (name === '(idle)') return 'idle';
  if (name === '(garbage collector)') return 'gc';
  if (name === '(program)') return 'browser';
  if (name === '(root)') return 'root';
  if (url.startsWith('wasm://') || url.endsWith('.wasm')) return 'wasm';
  if (/sinomo-ui-demo\.js/.test(url)) return 'glue';
  if (!url) return 'native';
  return 'page';
}

/**
 * Summarizes a profile from `Profiler.stop`. Times are in milliseconds and
 * leave out idle time.
 *
 * - `byKind`: Wasm code, the JavaScript glue between Wasm and the browser,
 *   native browser functions called from it (WebGPU among them), the
 *   page's own scripts, garbage collection, and other browser work.
 * - `byCrate`: self time of Wasm code by Rust crate.
 * - `self`: functions by their own time. `inclusive`: by their time with
 *   everything they call.
 */
export function summarizeProfile(profile, { top = 60 } = {}) {
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const selfById = new Map();
  let sampled = 0;
  for (let index = 0; index < profile.samples.length; index += 1) {
    const delta = profile.timeDeltas[index] ?? 0;
    selfById.set(profile.samples[index], (selfById.get(profile.samples[index]) ?? 0) + delta);
    sampled += delta;
  }

  const label = (frame) => {
    const kind = kindOf(frame);
    const name = plainName(frame.functionName || '(anonymous)');
    return kind === 'page' ? `${name} [${(frame.url ?? '').split('/').pop().split('?')[0]}:${frame.lineNumber}]` : name;
  };

  const byKind = {};
  const byCrate = {};
  const selfByName = new Map();
  for (const [id, time] of selfById) {
    const frame = nodes.get(id).callFrame;
    const kind = kindOf(frame);
    byKind[kind] = (byKind[kind] ?? 0) + time;
    if (kind === 'idle' || kind === 'root') continue;
    if (kind === 'wasm') {
      const crate = crateOf(frame.functionName ?? '');
      byCrate[crate] = (byCrate[crate] ?? 0) + time;
    }
    const key = `${kind}\t${label(frame)}`;
    selfByName.set(key, (selfByName.get(key) ?? 0) + time);
  }

  // Inclusive time, counting a recursive function once per outermost call.
  const inclusiveByName = new Map();
  const root = profile.nodes[0];
  const visit = (node, onStack) => {
    const frame = node.callFrame;
    const kind = kindOf(frame);
    const key = `${kind}\t${label(frame)}`;
    const outermost = !onStack.has(key);
    if (outermost) onStack.add(key);
    let total = selfById.get(node.id) ?? 0;
    for (const childId of node.children ?? []) total += visit(nodes.get(childId), onStack);
    if (outermost) {
      onStack.delete(key);
      if (kind !== 'idle' && kind !== 'root') {
        inclusiveByName.set(key, (inclusiveByName.get(key) ?? 0) + total);
      }
    }
    return total;
  };
  visit(root, new Set());

  const active = sampled - (byKind.idle ?? 0);
  const rows = (map) =>
    [...map.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, top)
      .map(([key, time]) => {
        const [kind, name] = key.split('\t');
        return { ms: round(time / 1000), percent: round((time / active) * 100), kind, name };
      });
  const table = (object) =>
    Object.fromEntries(
      Object.entries(object)
        .sort((a, b) => b[1] - a[1])
        .map(([key, time]) => [key, { ms: round(time / 1000), percent: round((time / active) * 100) }]),
    );
  delete byKind.root;
  const idleMs = round((byKind.idle ?? 0) / 1000);
  delete byKind.idle;
  return {
    sampledMs: round(sampled / 1000),
    activeMs: round(active / 1000),
    idleMs,
    byKind: table(byKind),
    byCrate: table(byCrate),
    self: rows(selfByName),
    inclusive: rows(inclusiveByName),
  };
}

// Frames that every stack passes through on its way from the browser into
// the app, and library code that says little about who asked for the work.
const ENTRY = /^(real|js-to-wasm|<winit::|wasm_bindgen|\(anonymous\)|<sui_platform::desktop::DesktopApp>::process_event)/;
const PLUMBING = /^(<?alloc::|<?core::|<?std::|<?hashbrown|<?dlmalloc|<?lru::|<?rustc_hash|__rustc)/;

/**
 * Who calls the functions whose names match `pattern`, by the time spent in
 * them through each caller. A caller is the nearest `depth` frames up the
 * stack that are not allocator, collection or standard library code.
 */
export function callersOf(profile, pattern, { depth = 2, top = 12 } = {}) {
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const parent = new Map();
  for (const node of profile.nodes) {
    for (const child of node.children ?? []) parent.set(child, node.id);
  }
  const self = new Map();
  profile.samples.forEach((id, index) => {
    self.set(id, (self.get(id) ?? 0) + (profile.timeDeltas[index] ?? 0));
  });
  const inclusive = new Map();
  const total = (node) => {
    let time = self.get(node.id) ?? 0;
    for (const child of node.children ?? []) time += total(nodes.get(child));
    inclusive.set(node.id, time);
    return time;
  };
  total(profile.nodes[0]);

  const name = (id) => plainName(nodes.get(id).callFrame.functionName || '(anonymous)');
  const byCaller = new Map();
  let sum = 0;
  for (const node of profile.nodes) {
    if (!pattern.test(name(node.id))) continue;
    // A match below another match is already counted in the outer one.
    let up = parent.get(node.id);
    let nested = false;
    while (up !== undefined && !nested) {
      nested = pattern.test(name(up));
      up = parent.get(up);
    }
    if (nested) continue;
    const time = inclusive.get(node.id);
    sum += time;
    const chain = [];
    for (up = parent.get(node.id); up !== undefined && chain.length < depth; up = parent.get(up)) {
      if (!PLUMBING.test(name(up))) chain.push(name(up));
    }
    const key = chain.join('  <-  ');
    byCaller.set(key, (byCaller.get(key) ?? 0) + time);
  }
  return {
    totalMs: round(sum / 1000),
    callers: [...byCaller.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, top)
      .map(([caller, time]) => ({ ms: round(time / 1000), caller })),
  };
}

function main(argv) {
  let file = null;
  let top = 30;
  let match = null;
  let callers = null;
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    const value = () => {
      index += 1;
      if (index >= argv.length) throw new Error(`${argument} needs a value`);
      return argv[index];
    };
    if (argument === '--top') top = Number(value());
    else if (argument === '--match') match = new RegExp(value(), 'i');
    else if (argument === '--callers') callers = new RegExp(value());
    else if (argument.startsWith('--')) throw new Error(`unknown argument ${argument}`);
    else file = argument;
  }
  if (!file) throw new Error('give a .cpuprofile file');
  const profile = JSON.parse(readFileSync(file, 'utf8'));
  const cut = (text) => (text.length > 110 ? `${text.slice(0, 107)}...` : text);

  if (callers) {
    const result = callersOf(profile, callers, { top });
    console.log(`${callers}: ${result.totalMs} ms`);
    for (const row of result.callers) console.log(`${String(row.ms).padStart(9)} ms  ${cut(row.caller)}`);
    return;
  }

  const summary = summarizeProfile(profile, { top: Number.MAX_SAFE_INTEGER });
  const share = (table, limit) =>
    Object.entries(table)
      .slice(0, limit)
      .map(([name, value]) => `${name} ${value.percent}%`)
      .join(', ');
  console.log(`active ${summary.activeMs} ms of ${summary.sampledMs} ms sampled`);
  console.log(`by kind:  ${share(summary.byKind, 10)}`);
  console.log(`by crate: ${share(summary.byCrate, 16)}`);
  const print = (title, rows) => {
    console.log(`\n${title}`);
    for (const row of rows.filter((row) => !match || match.test(row.name)).slice(0, top)) {
      console.log(`${String(row.percent).padStart(6)}%  ${String(row.ms).padStart(9)} ms  ${row.kind.padEnd(7)} ${cut(row.name)}`);
    }
  };
  print('own time', summary.self);
  print(
    'time with everything called',
    summary.inclusive.filter((row) => !ENTRY.test(row.name)),
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(String(error.message ?? error));
    process.exitCode = 1;
  }
}
