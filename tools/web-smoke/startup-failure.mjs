import assert from 'node:assert/strict';
import { chromium } from 'playwright';

// Load the demo in a browser that offers no graphics adapter and check that
// the loading screen reports the failure instead of waiting forever.
const url = new URL(process.argv[2] ?? 'http://127.0.0.1:8080/');
const browser = await chromium.launch({
  ...(process.env.SUI_BROWSER_EXECUTABLE
    ? { executablePath: process.env.SUI_BROWSER_EXECUTABLE }
    : {}),
  // Without a GPU process the browser still has `navigator.gpu`, but
  // `requestAdapter()` resolves to null.
  args: ['--disable-gpu'],
});
const page = await browser.newPage({ viewport: { width: 1000, height: 640 } });
const uncaught = [];
page.on('pageerror', error => uncaught.push(String(error)));

try {
  await page.goto(url.href, { waitUntil: 'load' });
  const adapter = await page.evaluate(async () =>
    navigator.gpu ? Boolean(await navigator.gpu.requestAdapter()) : false);
  assert.equal(adapter, false, 'This check needs a browser without a WebGPU adapter');

  await page.waitForSelector('#sui-loading.sui-loading-failed', { timeout: 60_000 });
  const status = page.locator('#sui-loading-status');
  const text = await status.textContent();
  assert.match(text, /^The demo could not start\./);
  assert.match(text, /WebGPU/, 'The screen must say what the demo needs');
  assert.match(text, /failed to acquire wgpu adapter/, 'The screen must show the renderer error');
  assert.equal(await status.getAttribute('role'), 'alert');
  assert.equal(await page.locator('.sui-loading-track').isVisible(), false);
  assert.ok(
    uncaught.some(error => error.includes('failed to acquire wgpu adapter')),
    'The failure must reach the page as an uncaught error',
  );
  console.log('PASS: A browser without a graphics adapter gets the failure on the loading screen.');
} catch (error) {
  if (uncaught.length) console.error(uncaught.join('\n'));
  throw error;
} finally {
  await browser.close();
}
