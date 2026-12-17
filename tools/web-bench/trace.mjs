// Reads a Chrome trace of the web demo and reports what the page's main
// thread did: how busy it was, what each call into the app cost, and how
// many frames reached the screen.

const APP_SCRIPT = /sinomo-ui-demo\.js$/;

export function percentile(sorted, ratio) {
  if (!sorted.length) return 0;
  return sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * ratio))];
}

/** Count, total, mean, median, 95th percentile and maximum of `values`, in the unit they came in. */
export function distribution(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const total = sorted.reduce((sum, value) => sum + value, 0);
  const round = (value) => Number(value.toFixed(3));
  return {
    count: sorted.length,
    total: round(total),
    mean: round(sorted.length ? total / sorted.length : 0),
    p50: round(percentile(sorted, 0.5)),
    p95: round(percentile(sorted, 0.95)),
    max: round(sorted.length ? sorted[sorted.length - 1] : 0),
  };
}

function eventsOf(trace) {
  return Array.isArray(trace) ? trace : (trace.traceEvents ?? []);
}

/**
 * The renderer main thread that ran the app: with spare renderers around,
 * the one that spent the longest in tasks.
 */
function findMainThread(events) {
  const names = new Map();
  for (const event of events) {
    if (event.ph === 'M' && event.name === 'thread_name') {
      names.set(`${event.pid}:${event.tid}`, event.args?.name);
    }
  }
  const busy = new Map();
  for (const event of events) {
    if (event.ph !== 'X' || event.name !== 'RunTask') continue;
    const key = `${event.pid}:${event.tid}`;
    if (names.get(key) !== 'CrRendererMain') continue;
    busy.set(key, (busy.get(key) ?? 0) + (event.dur ?? 0));
  }
  let best = null;
  for (const [key, time] of busy) {
    if (!best || time > best.time) best = { key, time };
  }
  return { key: best?.key ?? null, names };
}

/**
 * Summarizes a trace. Times are in milliseconds.
 *
 * - `main.busyMs`: time the main thread spent in tasks, of `durationMs`.
 * - `app.calls`: every call from the browser into the app's script, by what
 *   made it: an animation frame, an input event of some type, a timer.
 *   The animation-frame calls are the app's frames. `framesOverBudget`
 *   counts those longer than `budgetMs`, the time one frame has at the
 *   target rate.
 * - `app.cadence`: how regularly the frames started. `late` counts those
 *   that started more than a frame and a half after the one before.
 * - `mainFrames`: the browser's main-thread frames, with input dispatch,
 *   frame callbacks, style, layout, paint and commit.
 * - `compositor`: frames the compositor presented, dropped, or had nothing
 *   new to show for.
 */
export function summarizeTrace(trace, { fromTs = null, toTs = null, budgetMs = 1000 / 120 } = {}) {
  const all = eventsOf(trace);
  const { key: mainKey, names } = findMainThread(all);
  const inWindow = (event) =>
    (fromTs === null || event.ts >= fromTs) && (toTs === null || event.ts <= toTs);

  let first = Infinity;
  let last = -Infinity;
  const main = [];
  const lazyCompiles = [];
  const backgroundCompile = [];
  const gc = [];
  const frameStates = new Map();
  let displayed = 0;
  for (const event of all) {
    if (event.ph === 'M' || typeof event.ts !== 'number' || !inWindow(event)) continue;
    const thread = `${event.pid}:${event.tid}`;
    if (event.ph === 'X') {
      first = Math.min(first, event.ts);
      last = Math.max(last, event.ts + (event.dur ?? 0));
    }
    if (thread === mainKey && event.ph === 'X') {
      main.push(event);
      if (event.name === 'wasm.CompileLazy') lazyCompiles.push((event.dur ?? 0) / 1000);
      if (event.name === 'MinorGC' || event.name === 'MajorGC') gc.push((event.dur ?? 0) / 1000);
    } else if (event.ph === 'X' && event.name === 'wasm.TopTierCompilation') {
      backgroundCompile.push((event.dur ?? 0) / 1000);
    }
    if (event.name === 'Display::FrameDisplayed') displayed += 1;
    if (event.name === 'PipelineReporter' && event.ph === 'b') {
      const state = event.args?.frame_reporter?.state;
      if (state) frameStates.set(state, (frameStates.get(state) ?? 0) + 1);
    }
  }
  main.sort((a, b) => a.ts - b.ts || (b.dur ?? 0) - (a.dur ?? 0));

  // What made each call into the app: the innermost enclosing animation
  // frame, event dispatch or timer on the same thread.
  const entries = [];
  const appCalls = new Map();
  const tasks = [];
  const mainFrames = [];
  const frameStarts = [];
  let appTotal = 0;
  for (const event of main) {
    const end = event.ts + (event.dur ?? 0);
    while (entries.length && entries[entries.length - 1].end < event.ts) entries.pop();
    if (event.name === 'RunTask') {
      tasks.push((event.dur ?? 0) / 1000);
    } else if (event.name === 'ProxyMain::BeginMainFrame') {
      mainFrames.push((event.dur ?? 0) / 1000);
    } else if (event.name === 'FireAnimationFrame') {
      entries.push({ end, kind: 'frame' });
    } else if (event.name === 'EventDispatch') {
      entries.push({ end, kind: `event:${event.args?.data?.type ?? 'unknown'}` });
    } else if (event.name === 'TimerFire') {
      entries.push({ end, kind: 'timer' });
    } else if (event.name === 'FunctionCall' && APP_SCRIPT.test(event.args?.data?.url ?? '')) {
      // Nested calls into the app's script are part of the outer one.
      if (entries.length && entries[entries.length - 1].kind === 'app') continue;
      const kind = entries.length ? entries[entries.length - 1].kind : 'other';
      const duration = (event.dur ?? 0) / 1000;
      if (!appCalls.has(kind)) appCalls.set(kind, []);
      appCalls.get(kind).push(duration);
      if (kind === 'frame') frameStarts.push(event.ts / 1000);
      appTotal += duration;
      entries.push({ end, kind: 'app' });
    }
  }

  const durationMs = first < last ? (last - first) / 1000 : 0;
  const busyMs = tasks.reduce((sum, value) => sum + value, 0);
  const frameCalls = appCalls.get('frame') ?? [];
  const intervals = frameStarts.slice(1).map((start, index) => start - frameStarts[index]);
  const frameSpanMs = frameStarts.length > 1 ? frameStarts[frameStarts.length - 1] - frameStarts[0] : 0;
  return {
    durationMs: Number(durationMs.toFixed(1)),
    mainThread: names.get(mainKey) ?? null,
    main: {
      busyMs: Number(busyMs.toFixed(1)),
      busyPercent: Number((durationMs ? (busyMs / durationMs) * 100 : 0).toFixed(1)),
      longTasks: tasks.filter((value) => value >= 50).length,
      maxTaskMs: Number(Math.max(0, ...tasks).toFixed(2)),
    },
    app: {
      totalMs: Number(appTotal.toFixed(1)),
      percent: Number((durationMs ? (appTotal / durationMs) * 100 : 0).toFixed(1)),
      frames: distribution(frameCalls),
      framesOverBudget: frameCalls.filter((value) => value > budgetMs).length,
      cadence: {
        framesPerSecond: Number((frameSpanMs ? (intervals.length * 1000) / frameSpanMs : 0).toFixed(1)),
        intervalMs: distribution(intervals),
        late: intervals.filter((value) => value > budgetMs * 1.5).length,
      },
      calls: Object.fromEntries(
        [...appCalls.entries()].sort().map(([kind, values]) => [kind, distribution(values)]),
      ),
    },
    mainFrames: distribution(mainFrames),
    gc: distribution(gc),
    wasm: {
      lazyCompiles: distribution(lazyCompiles),
      backgroundTierUpMs: Number(backgroundCompile.reduce((sum, value) => sum + value, 0).toFixed(1)),
    },
    compositor: {
      displayed,
      presented: frameStates.get('STATE_PRESENTED_ALL') ?? 0,
      presentedPartially: frameStates.get('STATE_PRESENTED_PARTIAL') ?? 0,
      dropped: frameStates.get('STATE_DROPPED') ?? 0,
      noUpdateDesired: frameStates.get('STATE_NO_UPDATE_DESIRED') ?? 0,
    },
  };
}
