// What the benchmark does to the demo. Each scenario names a page by its
// query string, finds what it acts on by semantic node (`discover`), and
// drives the page with input events for the measured time (`run`).
//
// `warm` is `run` for a shorter time: the runner calls it before measuring
// so that the measured part runs code the browser has already compiled.
// With `--cold` it is skipped, and the numbers are those of the first
// interaction after loading.
//
// `continuous` marks a scenario that asks for a frame at every tick of the
// frame clock, so that a longer gap between two frames is a late frame.

// Wheel and pointer events arrive at the target frame rate, `helpers.hz`.
// Scrolling covers this distance a second whatever that rate is.
const SCROLL_SPEED = 1800;
const TYPE_DELAY_MS = 50;

const CODE =
  'let mean = values.iter().sum::<f32>() / values.len() as f32; // the average\n' +
  'if mean > limit { return Err(TooWide { mean, limit }); }\n';
const PROSE =
  'A paragraph that keeps growing while it is typed, so the document parses and lays out its tail again. ';

function find(nodes, role, name) {
  const node = nodes.find(
    (candidate) =>
      candidate.role === role &&
      (name === undefined ||
        (name instanceof RegExp ? name.test(candidate.name ?? '') : candidate.name === name)),
  );
  if (!node) throw new Error(`the page has no ${role} named ${name}`);
  return node;
}

const center = (node) => ({
  x: Math.round(node.bounds.x + node.bounds.width / 2),
  y: Math.round(node.bounds.y + node.bounds.height / 2),
});

const largest = (nodes, role) =>
  nodes
    .filter((node) => node.role === role)
    .sort((a, b) => b.bounds.width * b.bounds.height - a.bounds.width * a.bounds.height)[0];

/** Scrolls down for half of `seconds` and back up for the other half. */
const scrollBothWays = async ({ scroll, move, hz }, at, seconds, speed) => {
  // The app scrolls what is under the pointer, and a wheel event alone
  // does not tell it where the pointer is.
  await move(at.x, at.y);
  const half = (seconds * 1000) / 2;
  const step = speed / hz;
  await scroll(at.x, at.y, step, half);
  await scroll(at.x, at.y, -step, half);
};

/** Moves the pointer along a curve that covers `bounds`. */
const sweep = ({ paced, move, hz }, bounds, seconds) =>
  paced(hz, seconds * 1000, (index) => {
    const t = index / hz;
    return move(
      Math.round(bounds.x + bounds.width * (0.5 + 0.45 * Math.sin(t * 1.3))),
      Math.round(bounds.y + bounds.height * (0.5 + 0.45 * Math.sin(t * 2.1))),
    );
  });

/**
 * `pick` returns the node to scroll, or the point to hold the pointer at.
 * `speed` is the distance scrolled in a second.
 */
const scrolling = (description, query, pick, { seconds = 4, speed = SCROLL_SPEED } = {}) => ({
  description,
  query,
  continuous: true,
  discover: async ({ nodes }) => {
    const picked = pick(await nodes());
    return { at: picked.bounds ? center(picked) : picked };
  },
  warm: (helpers, { at }) => scrollBothWays(helpers, at, 1.5, speed),
  run: (helpers, { at }) => scrollBothWays(helpers, at, seconds, speed),
});

const hovering = (description, query, pick, seconds = 4) => ({
  description,
  query,
  discover: async ({ nodes }) => ({ bounds: pick(await nodes()).bounds }),
  warm: (helpers, { bounds }) => sweep(helpers, bounds, 1.5),
  run: (helpers, { bounds }) => sweep(helpers, bounds, seconds),
});

const animating = (description, query, seconds = 4) => ({
  description,
  query,
  continuous: true,
  warm: ({ sleep }) => sleep(1500),
  run: ({ sleep }) => sleep(seconds * 1000),
});

const KEYS = { '\n': 'Enter', '\b': 'Backspace' };

/** Presses the keys of `text`, over and over, one every `TYPE_DELAY_MS`. */
async function type({ page }, text, seconds) {
  const started = performance.now();
  for (let index = 0; ; index += 1) {
    const due = started + index * TYPE_DELAY_MS;
    if (due - started >= seconds * 1000) break;
    while (performance.now() < due) await new Promise(setImmediate);
    const character = text[index % text.length];
    await page.keyboard.press(KEYS[character] ?? character);
  }
}

const typing = (description, query, pick, text, seconds = 4) => ({
  description,
  query,
  discover: async ({ nodes }) => ({ at: center(pick(await nodes())) }),
  prepare: async ({ page, sleep }, { at }) => {
    await page.mouse.click(at.x, at.y);
    await sleep(200);
  },
  warm: (helpers) => type(helpers, text, 1.5),
  run: (helpers) => type(helpers, text, seconds),
});

export const SCENARIOS = {
  'launcher-idle': {
    description: 'The launcher, untouched',
    query: {},
    run: ({ sleep }) => sleep(3000),
  },
  'launcher-hover': hovering(
    'Pointer moving over the launcher cards',
    {},
    (nodes) => find(nodes, 'Window'),
  ),

  'widget-book-scroll': scrolling(
    'Wheel scrolling the widget book',
    { benchmark: 'widget-book' },
    (nodes) => find(nodes, 'ScrollView', 'Widget book gallery'),
    { seconds: 6 },
  ),
  'widget-book-hover': hovering(
    'Pointer moving over the widget book',
    { benchmark: 'widget-book' },
    (nodes) => find(nodes, 'ScrollView', 'Widget book gallery'),
  ),
  'widget-book-theme': {
    description: 'Switching the widget book between its light and dark themes',
    query: { benchmark: 'widget-book' },
    discover: async ({ nodes }) => {
      const all = await nodes();
      return { light: center(find(all, 'RadioButton', 'Light')), dark: center(find(all, 'RadioButton', 'Dark')) };
    },
    warm: async ({ page, sleep }, { light, dark }) => {
      for (const at of [dark, light]) {
        await page.mouse.click(at.x, at.y);
        await sleep(400);
      }
    },
    run: async ({ page, sleep }, { light, dark }) => {
      for (let index = 0; index < 10; index += 1) {
        const at = index % 2 === 0 ? dark : light;
        await page.mouse.click(at.x, at.y);
        await sleep(400);
      }
    },
  },
  'widget-book-filter': typing(
    'Typing into the widget book filter, which rebuilds the page',
    { benchmark: 'widget-book' },
    (nodes) => find(nodes, 'TextInput', 'Filter components'),
    'button\b\b\b\b\b\bslider\b\b\b\b\b\b',
  ),
  'widget-book-resize': {
    description: 'Resizing the window over the widget book',
    query: { benchmark: 'widget-book' },
    warm: (helpers) => resize(helpers, 1500),
    run: (helpers) => resize(helpers, 4000),
  },

  'text-editor-type': typing(
    'Typing code into the text editor',
    { benchmark: 'text-editor' },
    (nodes) => find(nodes, 'TextInput', 'Text editor document'),
    CODE,
  ),
  'text-editor-scroll': scrolling(
    'Wheel scrolling the text editor',
    { benchmark: 'text-editor' },
    (nodes) => find(nodes, 'TextInput', 'Text editor document'),
  ),

  'rich-document-type': typing(
    'Typing into the Markdown source of the rich document demo',
    { benchmark: 'dev', demo: 'markdown' },
    (nodes) => largest(nodes, 'TextInput'),
    PROSE,
  ),
  'text-shaping-scroll': scrolling(
    'Wheel scrolling the scripts and shaping page',
    { benchmark: 'dev', demo: 'scripts' },
    (nodes) => find(nodes, 'ScrollView', 'Scripts and shaping scroll'),
    { speed: 480 },
  ),

  animation: animating('The animation demo, looping its curves', { benchmark: 'dev', demo: 'animation' }),
  editorial: animating('The editorial engine, reflowing text every frame', { benchmark: 'dev', demo: 'editorial' }),
  shrinkwrap: animating('The shrinkwrap conversation, animating its width', { benchmark: 'dev', demo: 'shrinkwrap' }),

  'paint-draw': {
    description: 'Drawing a brush stroke in the paint demo',
    query: { benchmark: 'dev', demo: 'paint' },
    continuous: true,
    discover: async ({ nodes }) => ({ bounds: find(await nodes(), 'Canvas', 'Paint').bounds }),
    warm: (helpers, { bounds }) => stroke(helpers, bounds, 1.5),
    run: (helpers, { bounds }) => stroke(helpers, bounds, 4),
  },
};

/** Swings the viewport's width and height, one step per frame. */
async function resize({ page, options }, durationMs) {
  const started = performance.now();
  for (;;) {
    const elapsed = performance.now() - started;
    if (elapsed >= durationMs) break;
    const phase = (1 - Math.cos((elapsed / 1000) * Math.PI)) / 2;
    await page.setViewportSize({
      width: Math.round(options.width - 360 * phase),
      height: Math.round(options.height - 160 * phase),
    });
  }
  await page.setViewportSize({ width: options.width, height: options.height });
}

/** Drags the pointer in a widening spiral inside `bounds`. */
async function stroke({ page, session, paced, hz }, bounds, seconds) {
  const cx = bounds.x + bounds.width / 2;
  const cy = bounds.y + bounds.height / 2;
  const reach = Math.min(bounds.width, bounds.height) * 0.4;
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await paced(hz, seconds * 1000, (index) => {
    const t = index / hz;
    const radius = reach * (0.2 + 0.8 * ((t / seconds) % 1));
    return session.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: Math.round(cx + radius * Math.cos(t * 5)),
      y: Math.round(cy + radius * Math.sin(t * 5)),
      button: 'left',
      buttons: 1,
    });
  });
  await page.mouse.up();
}
