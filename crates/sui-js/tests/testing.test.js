// Host-driven test helpers: scoped queries, time control, and screenshots.
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { backend, capturingErrors, sui } from "./support.js";

function start(root, width = 320, height = 200) {
  const window = new sui.Window("Helpers").setInitialSize(new sui.Size(width, height)).root(root);
  return new sui.App().window(window).start();
}

test("queries can be scoped to a subtree", () => {
  const running = start(
    sui.row([
      sui.semanticRegion("Left", sui.button("Save")),
      sui.semanticRegion("Right", sui.button("Save")),
    ]),
  );
  const snapshot = running.render();
  assert.equal(snapshot.find({ role: "button", name: "Save" }).length, 2);
  const right = snapshot.getOne({ name: "Right" });
  const save = snapshot.getOne({ role: "button", name: "Save", within: right.id });
  const ids = (within) => snapshot.find({ within: within.id }).map((node) => node.id);
  assert.ok(ids(right).includes(save.id));
  assert.ok(!ids(snapshot.getOne({ name: "Left" })).includes(save.id));
  assert.deepEqual(snapshot.find({ within: save.id }), []);
});

test("role queries accept any spelling", () => {
  const snapshot = start(sui.textInput("Name")).render();
  for (const role of ["text_input", "text-input", "textInput"]) {
    assert.equal(snapshot.getOne({ role }).name, "Name");
  }
});

test("advanceTime and settleAnimations", () => {
  const running = start(sui.switchControl("Wi-Fi"));
  const snapshot = running.render();
  assert.equal(running.frameTime, 0);
  running.click(snapshot.getOne({ role: "switch" }));
  const elapsed = running.settleAnimations();
  assert.ok(elapsed > 0 && elapsed < 2);
  assert.ok(running.frameTime >= elapsed);
  assert.equal(running.settleAnimations(), 0);

  running.advanceTime(0.5);
  assert.ok(Math.abs(running.frameTime - (elapsed + 0.5)) <= 0.02);
  assert.throws(() => running.advanceTime(-1));
});

test("motion preference off finishes transitions immediately", () => {
  sui.setMotionPreference("off");
  try {
    const running = start(sui.switchControl("Wi-Fi"));
    running.click(running.render().getOne({ role: "switch" }));
    assert.equal(running.settleAnimations(), 0);
  } finally {
    sui.setMotionPreference(null);
  }
  assert.throws(() => sui.setMotionPreference("slow"), /unknown motion preference/);
});

/**
 * Capture PNG data, skipping where no GPU adapter is available and in the
 * WebAssembly build, which cannot render offscreen synchronously.
 */
function screenshot(t, running) {
  if (backend === "web") {
    t.skip("screenshots need the Node addon");
    return null;
  }
  try {
    return running.screenshotPng();
  } catch (error) {
    if (String(error?.message).includes("failed to acquire wgpu adapter")) {
      t.skip("no wgpu adapter is available on this machine");
      return null;
    }
    throw error;
  }
}

function pngSize(data) {
  assert.deepEqual([...data.subarray(0, 8)], [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  return [view.getUint32(16), view.getUint32(20)];
}

test("screenshots render the window", async (t) => {
  const running = start(sui.button("Capture"), 160, 90);
  const data = screenshot(t, running);
  if (data === null) {
    return;
  }
  assert.deepEqual(pngSize(data), [160, 90]);

  const directory = await mkdtemp(join(tmpdir(), "sui-js-"));
  try {
    const path = join(directory, "window.png");
    await running.saveScreenshot(path);
    assert.deepEqual(pngSize(await readFile(path)), [160, 90]);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test("unsized windows are captured at their content size", (t) => {
  const app = new sui.App().window(new sui.Window("No size").root(sui.button("Content")));
  const data = screenshot(t, app.start());
  if (data === null) {
    return;
  }
  const [width, height] = pngSize(data);
  assert.ok(width > 0 && width < 320);
  assert.ok(height > 0 && height < 200);
});

test("WGSL drawing and subtree filtering keep local images and semantics", (t) => {
  const ink = sui.Shader.wgsl(
    "fn shade(uv: vec2f) -> vec4f { return sample_tile(uv) * vec4f(uniforms.tint, uniforms.alpha); }",
    { tint: [1, 1, 1], alpha: 1 },
    { tile: sui.ImageHandle.local(2) },
  );
  const flip = sui.Shader.wgsl("fn shade(uv: vec2f) -> vec4f { return sample_child(uv).bgra; }");
  const swatch = (paint) => new sui.Widget({
    name: "Swatch",
    measure: (c) => c.clamp(new sui.Size(32, 16)),
    paint,
    semantics: (s) => s.node("button", "Swatch"),
  });
  const red = swatch((p) => {
    p.rgbaImage(2, 1, 1, Uint8Array.from([255, 0, 0, 255]));
    p.drawShaderRect(p.bounds, ink);
  });
  const filtered = start(sui.shaderEffect(red, flip), 32, 16);
  assert.equal(filtered.render().find({ role: "button", name: "Swatch" }).length, 1);
  if (backend !== "web") {
    // Both reference and effect are sampled quads. A filled rectangle
    // has different edge coverage when feathering is enabled.
    const blue = swatch((p) => {
      p.drawImage(p.bounds, p.rgbaImage(2, 1, 1, Uint8Array.from([0, 0, 255, 255])));
    });
    const pixels = screenshot(t, filtered);
    if (pixels) assert.deepEqual(pixels, screenshot(t, start(blue, 32, 16)));
  }
});

test("WGSL errors are reported before rendering", () => {
  const source = "fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }";
  assert.throws(() => sui.Shader.wgsl("invalid syntax"), /WGSL/);
  assert.throws(() => sui.Shader.wgsl(source, { gain: NaN }), /finite/);
  assert.throws(() => sui.Shader.wgsl(source, { tint: [1, 2, 3, 4, 5] }), /one to four/);
  assert.throws(() => sui.shaderEffect(sui.label("Test"), sui.Shader.hueBar()), /WGSL|wgsl/);
  const local = sui.Shader.wgsl(source, {}, { tile: sui.ImageHandle.local(0) });
  assert.throws(() => sui.shaderEffect(sui.label("Test"), local), /registered with the app/);
});

test("a shader effect keeps the child's state and input bindings", () => {
  const source = new sui.State("before");
  const shader = sui.Shader.wgsl("fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }");
  const running = start(sui.shaderEffect(sui.button(source), shader));
  assert.equal(running.render().getOne({ role: "button" }).name, "before");
  source.set("after");
  running.drain();
  assert.equal(running.render().getOne({ role: "button" }).name, "after");
});

test("mapped widget geometry routes hits before delivery and keeps child coordinates", () => {
  const hits = [];
  function field(name) {
    return new sui.Widget({
      measure: (c) => c.clamp(new sui.Size(100, 50)),
      semantics: (s) => s.node("button", name),
      event(event) {
        if (event.kind === "pointer" && event.action === "down") {
          hits.push([name, event.position.x]);
          return true;
        }
      },
    });
  }
  const front = field("Front")
    .withHitTest((r, p) => p.x - r.x < 20)
    .transformed(sui.Transform.translation(50, 0));
  const stack = new sui.Widget({
    measure: (c) => c.clamp(new sui.Size(200, 50)),
    arrange: () => [new sui.Rect(0, 0, 200, 50), new sui.Rect(10, 0, 40, 50)],
  }, [field("Back"), front]);
  const mapped = stack.withCoordinateMap(
    (r, p) => [p.x * p.x / r.width, p.y],
    (r, p) => [Math.sqrt(p.x * r.width), p.y],
  );
  const shader = sui.Shader.wgsl(
    "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(uv.x * uv.x, uv.y)); }",
  );
  const running = start(sui.shaderEffect(mapped, shader), 200, 50);
  const node = running.render().getOne({ name: "Front" });
  assert.ok(Math.abs(node.bounds.x - Math.sqrt(60 * 200)) < 0.001);
  for (const x of [120, 130]) {
    const point = new sui.Point(x, 20);
    running.handleEvent(sui.Event.pointer("down", point, undefined, undefined, "primary", 1));
    running.handleEvent(sui.Event.pointer("up", point, undefined, undefined, "primary"));
  }
  assert.deepEqual(hits.map(([name]) => name), ["Front", "Back"]);
  assert.ok(Math.abs(hits[0][1] - 22) < 0.001);
  assert.ok(Math.abs(hits[1][1] - 84.5) < 0.001);
});

test("a failed hit predicate or inverse map reports the error without activating the child", async () => {
  let presses = 0;
  const field = new sui.Widget({
    measure: c => c.clamp(new sui.Size(200, 50)),
    event(event) {
      if (event.kind === "pointer" && event.action === "down") presses++;
    },
  });
  const errors = await capturingErrors(() => {
    const roots = [
      field.withHitTest(() => { throw new Error("broken mask"); }),
      field.withCoordinateMap(() => [NaN, 10], (_, p) => [p.x, p.y]),
    ];
    for (const root of roots) {
      const running = start(root, 200, 50);
      running.render();
      const p = new sui.Point(30, 20);
      running.handleEvent(sui.Event.pointer("down", p, undefined, undefined, "primary", 1));
    }
  });
  assert.equal(presses, 0);
  assert.equal(errors.length, 2);
  assert.equal(errors[0].message, "broken mask");
  assert.match(errors[1].message, /finite/);
});

test("screenshots follow the window's text blend space", (t) => {
  const ink = new sui.Widget({
    name: "Paint",
    measure: (c) => c.clamp(new sui.Size(144, 40)),
    paint(p) {
      p.fillBounds(new sui.Color(0, 0, 0, 1));
      p.drawText(p.bounds, "Swatch", new sui.Color(1, 1, 1, 0.5), 25, 40);
    },
  });
  const running = start(ink, 144, 40);
  const window = running.windowHandle(0);
  const capture = (textCompositing) => {
    running.setRenderOptions(window, { feathering: false, textCompositing });
    return screenshot(t, running);
  };
  const linear = capture("linear");
  if (linear === null) return;
  assert.notDeepEqual(capture("srgb"), linear);
  assert.deepEqual(capture("linear"), linear);
});
