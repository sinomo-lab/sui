// Compare text masks, compositing and final pixels separately. The Linux
// grayscale reference and pinned sources are in docs/text-system.md.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { PNG } from 'pngjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const out = path.resolve(process.env.SUI_TEXT_COMPARE_OUTPUT ?? path.join(root, 'target/text-color-compare'));
const font = readFileSync(path.join(root, 'crates/sui-text/assets/NotoSans-Regular.ttf'));
const columns = 40;
const width = columns * 48;
const gray = x => [x, x, x];
const levels = [0, 32, 75, 125, 144, 188, 211, 255];
const inks = levels.flatMap(r => levels.flatMap(g => levels.map(b => [r, g, b])));
inks.push(...Array.from({ length: 256 }, (_, i) => gray(i)));
const transfer = inks.flatMap(fg => [0, 255].map(bg => [...fg, ...gray(bg), 255]));
const palette = [
  gray(0), gray(255), gray(48), gray(128), gray(206), gray(250),
  [255, 0, 0], [0, 255, 0], [0, 0, 255], [0, 255, 255], [255, 0, 255], [255, 255, 0],
  [9, 17, 29], [13, 93, 247], [23, 165, 127], [181, 83, 219], [249, 121, 2], [175, 20, 48],
  [11, 136, 245], [26, 214, 91], [254, 216, 151], [14, 65, 91], [238, 198, 40], [255, 28, 135]
];
const cross = (colors, a) => colors.flatMap(fg => colors.map(bg => [...fg, ...bg, a]));
let seed = 1234;
function byte() {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed >>> 24;
}
const randomPair = () => Array.from({ length: 6 }, byte);
const samples = [
  ...cross(palette, 255),
  ...Array.from({ length: 1024 }, () => [...randomPair(), 255]),
  ...[0, 32, 64, 128, 192, 224, 255].flatMap(a => cross(palette.slice(0, 12), a)),
  ...Array.from({ length: 592 }, () => [...randomPair(), byte()])
];

async function capture(browser, pairs, name) {
  const height = 32 * Math.ceil(pairs.length / columns);
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
  const cells = pairs.map(([r, g, b, x, y, z, a]) =>
    `<div style="color:rgba(${r},${g},${b},${a / 255});background:rgb(${x},${y},${z})">M@</div>`
  ).join('');
  await page.setContent(`<!doctype html><style>
    @font-face{font-family:Probe;src:url(data:font/ttf;base64,${font.toString('base64')})}
    body{margin:0;display:grid;grid-template-columns:repeat(${columns},48px)}
    div{overflow:hidden;height:32px;padding-left:4px;font:20px/32px Probe}
    </style>${cells}`);
  assert.equal(await page.evaluate(async () => (await document.fonts.load('20px Probe', 'M@')).length), 1);
  const data = await page.screenshot({ path: path.join(out, name), animations: 'disabled' });
  await page.close();
  return PNG.sync.read(data).data;
}

// Reference A8 model in double precision. No fitting to the captured pixels.
function expand(v) {
  return (v << 5) | (v << 2) | (v >> 1);
}
function row([r, g, b]) {
  return (54 * expand(r >> 5) + 183 * expand(g >> 5) + 19 * expand(b >> 5)) >> 13;
}
const gamma = Math.trunc(1.2 * 64) / 64;
const ramps = Array.from({ length: 8 }, (_, i) => {
  const text = expand(i) / 255;
  const bg = 1 - text;
  return Array.from({ length: 256 }, (_, j) => {
    const u = j / 255;
    const a = u + 0.2 * bg ** gamma * u * (1 - u);
    const result = (text ** gamma * a + bg ** gamma * (1 - a)) ** (1 / gamma);
    return Math.round(255 * (result - bg) / (text - bg));
  });
});
function blend(ink, paper, opacity, mask) {
  const scale = (v, a) => (v * (a + 1)) >> 8;
  return scale(Math.round(ink * opacity / 255), mask) + scale(paper, 255 - scale(opacity, mask));
}
function pixel(cell, x, y) {
  return 4 * ((Math.floor(cell / columns) * 32 + y) * width + cell % columns * 48 + x);
}

// For identical ink over white and black, subtracting the composites
// cancels the premultiplied foreground. The remaining term is 255 - mask.
function identifyMasks(image) {
  const masks = inks.map((_, i) => {
    const mask = Buffer.alloc(48 * 32);
    for (let y = 0; y < 32; y++) {
      for (let x = 0; x < 48; x++) {
        mask[y * 48 + x] = 255 - image[pixel(i * 2 + 1, x, y)] + image[pixel(i * 2, x, y)];
      }
    }
    return mask;
  });
  const reference = ramps.map((_, i) => masks[512 + 32 * i]);
  const signatures = new Set(Array.from(reference[0].keys(), i => reference.map(m => m[i]).join(',')));
  const expected = new Set(ramps[0].map((_, i) => ramps.map(m => m[i]).join(',')));
  return {
    reference,
    counts: {
      distinctMasks: new Set(masks.map(m => m.toString('hex'))).size,
      selected: masks.filter((m, i) => m.equals(reference[row(inks[i])])).length,
      foregrounds: inks.length,
      signatures: signatures.size,
      recognized: [...signatures].filter(key => expected.has(key)).length
    }
  };
}

// Reference for the physical default. Decode the paint colors, blend
// with opacity times coverage, then encode for the screenshot.
const linear = Array.from({ length: 256 }, (_, i) => {
  const c = i / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
});
function linearBlend(ink, paper, opacity, mask) {
  const a = opacity * mask / (255 * 255);
  const v = linear[ink] * a + linear[paper] * (1 - a);
  return Math.round(255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055));
}

function compare(chrome, masks, sui, raw, begin, end) {
  let inkChannels = 0, total = 0, peak = 0;
  let edges = 0, error = 0, edgePeak = 0, chromePeak = 0;
  let channels = 0;
  const controls = [
    ['linear', rawLinear, linearBlend, false],
    ['perceptualLinear', perceptualLinear, linearBlend, true],
    ['linearSrgb', rawSrgb, blend, false],
    ['browser', sui, blend, true]
  ].map(([name, pixels, composite, corrected]) =>
    ({ name, pixels, composite, corrected, total: 0, max: 0 }));
  for (let i = begin; i < end; i++) {
    const colors = samples[i];
    const index = row(colors);
    // Ignore the rectangle edge, leaving a margin around all glyph ink.
    for (let y = 2; y < 30; y++) {
      for (let x = 2; x < 46; x++) {
        const p = pixel(i, x, y);
        const mask = raw[p + 3];
        const active = [0, 1, 2].some(k => sui[p + k] !== colors[k + 3] || chrome[p + k] !== colors[k + 3]);
        for (let k = 0; k < 3; k++) {
          const predicted = m => blend(colors[k], colors[k + 3], colors[6], m);
          const browser = predicted(masks[index][y * 48 + x]);
          chromePeak = Math.max(chromePeak, Math.abs(chrome[p + k] - browser));
          if (mask > 0) {
            channels++;
            for (const control of controls) {
              const m = control.corrected ? ramps[index][mask] : mask;
              const expected = control.composite(colors[k], colors[k + 3], colors[6], m);
              const delta = Math.abs(control.pixels[p + k] - expected);
              control.max = Math.max(control.max, delta);
              control.total += delta;
            }
          }
          if (mask > 0 && mask < 255 && colors[6]) {
            const delta = Math.abs(sui[p + k] - predicted(ramps[index][mask]));
            edgePeak = Math.max(edgePeak, delta);
            error += delta;
            edges++;
          }
          if (active) {
            const delta = Math.abs(sui[p + k] - chrome[p + k]);
            peak = Math.max(peak, delta);
            total += delta;
            inkChannels++;
          }
        }
      }
    }
  }
  assert.ok(edges > 0 && inkChannels > 0);
  return {
    samples: end - begin,
    chromeBlendMaxError: chromePeak,
    compositing: Object.fromEntries(controls.map(({ name, total, max }) =>
      [name, { mean: total / channels, max, channels }])),
    sameMask: { mean: error / edges, max: edgePeak, channels: edges },
    vsChrome: { mean: total / inkChannels, max: peak, channels: inkChannels }
  };
}

mkdirSync(out, { recursive: true });
writeFileSync(path.join(out, 'colors.bin'), Buffer.from(samples.flat()));
execFileSync('cargo', [
  'test', '--locked', '-p', 'sinomo-ui-render-wgpu', '--lib',
  'tests::text_colors::capture_grayscale_color_grid', '--', '--exact', '--ignored'
], { cwd: root, env: { ...process.env, SUI_TEXT_COMPARE_OUTPUT: out }, stdio: 'inherit' });

const readGrid = name => {
  const data = readFileSync(path.join(out, name + '.rgba'));
  const height = 32 * samples.length / columns;
  assert.equal(data.length, width * height * 4);
  writeFileSync(path.join(out, name + '.png'), PNG.sync.write({ width, height, data }));
  return data;
};
const sui = readGrid('sui');
const raw = readGrid('mask');
const rawLinear = readGrid('linear');
const perceptualLinear = readGrid('perceptual-linear');
const rawSrgb = readGrid('linear-srgb');
const executablePath = process.env.SUI_BROWSER_EXECUTABLE;
const browser = await chromium.launch({
  ...(executablePath ? { executablePath } : { channel: process.env.SUI_TEXT_COMPARE_BROWSER ?? 'chrome' }),
  args: ['--disable-lcd-text']
});
try {
  const { reference, counts } = identifyMasks(await capture(browser, transfer, 'transfer.png'));
  const chrome = await capture(browser, samples, 'chrome.png');
  const summary = {
    browser: browser.version(), platform: process.platform, gamma, contrast: 0.2, ...counts,
    opaque: compare(chrome, reference, sui, raw, 0, 1600),
    variedOpacity: compare(chrome, reference, sui, raw, 1600, 3200)
  };
  const json = JSON.stringify(summary, null, 2);
  writeFileSync(path.join(out, 'colors.json'), json + '\n');
  console.log(json);
} finally {
  await browser.close();
}
