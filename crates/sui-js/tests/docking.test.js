// Docking: tab options, panels added and removed at runtime, and close requests.
import assert from "node:assert/strict";
import { test } from "node:test";
import { capturingErrors, sui } from "./support.js";

function start(root) {
  const window = new sui.Window("Docking").setInitialSize(new sui.Size(900, 600)).root(root);
  return new sui.App().window(window).start();
}

function tabsState(...ids) {
  return new sui.DockState(new sui.DockLayout(sui.DockNode.tabs(ids)));
}

test("panel options describe a tab", () => {
  const options = new sui.DockPanelOptions("main.rs", "folder", true, true, new sui.Size(240, 120));
  assert.equal(options.title, "main.rs");
  assert.equal(options.icon, "folder");
  assert.equal(options.closable, true);
  assert.equal(options.dirty, true);
  assert.equal(options.minSize.width, 240);

  const plain = new sui.DockPanelOptions("Output");
  assert.equal(plain.icon, null);
  assert.equal(plain.closable, false);
  assert.equal(plain.minSize.height, 0);

  const spec = new sui.DockPanelSpec("1", "Files", sui.label("Files"), undefined, true);
  assert.equal(spec.title, "Files");
  assert.equal(spec.options.closable, true);

  assert.throws(() => new sui.DockPanelOptions("Bad", "not-an-icon"));
  assert.throws(() => new sui.DockPanelOptions("Bad", undefined, false, false, new sui.Size(-1, 0)));
  assert.throws(() => sui.DockPlacement.root("diagonal"));
});

test("panels are added, updated, reordered, and removed while mounted", () => {
  const state = tabsState("1");
  const built = [];
  const running = start(
    sui.dockWorkspace(state, [new sui.DockPanelSpec("1", "Files", sui.label("Files panel"))], {
      panelBuilder(panel) {
        built.push(panel);
        return sui.label(`Built panel ${panel}`);
      },
    }),
  );
  running.render();

  assert.throws(() => state.addPanel("1", new sui.DockPanelOptions("Files")));
  state.addPanel("2", new sui.DockPanelOptions("Search"), sui.DockPlacement.beside("1", "right"));
  state.addPanel("3", new sui.DockPanelOptions("Output"), sui.DockPlacement.hidden());
  state.addPanel("4", new sui.DockPanelOptions("Notes"));
  assert.equal(state.isRegistered("2"), true);
  assert.deepEqual(state.snapshot().hidden, ["3"]);

  let snapshot = running.render();
  assert.deepEqual(built, ["2", "3", "4"]);
  assert.equal(snapshot.find({ name: "Built panel 2" }).length, 1);

  // Panel 4 joined panel 1's group; move it in front.
  assert.equal(state.dockTab("4", "1", false), true);
  state.updatePanel("4", new sui.DockPanelOptions("Notes (edited)", undefined, false, true));
  snapshot = running.render();
  const tab = snapshot.getOne({ role: "button", name: "Notes (edited)" });
  assert.ok(tab.bounds.x < snapshot.getOne({ role: "button", name: "Files" }).bounds.x);

  assert.equal(state.removePanel("4"), true);
  assert.equal(state.removePanel("4"), false);
  assert.equal(state.isRegistered("4"), false);
  assert.throws(() => state.updatePanel("4", new sui.DockPanelOptions("Gone")));
  assert.equal(running.render().find({ name: "Notes (edited)" }).length, 0);
});

test("close requests hide, keep, or remove a panel", () => {
  const state = tabsState("1", "2", "3");
  const actions = { 1: "keep", 2: "remove", 3: undefined };
  const asked = [];
  const panel = (id, title) =>
    new sui.DockPanelSpec(id, title, sui.label(`${title} panel`), undefined, true);
  const running = start(
    sui.dockWorkspace(state, [panel("1", "One"), panel("2", "Two"), panel("3", "Three")], {
      onCloseRequest(id) {
        asked.push(id);
        return actions[id];
      },
    }),
  );
  const close = (title) =>
    running.click(running.render().getOne({ role: "button", name: `Close ${title}` }));

  close("One");
  assert.equal(state.snapshot().hidden.length, 0);
  close("Two");
  assert.equal(state.isRegistered("2"), false);
  close("Three");
  assert.deepEqual(state.snapshot().hidden, ["3"]);
  assert.equal(state.isRegistered("3"), true);
  assert.deepEqual(asked, ["1", "2", "3"]);
});

test("a failing close handler keeps the panel open", async () => {
  const state = tabsState("1");
  const running = start(
    sui.dockWorkspace(
      state,
      [new sui.DockPanelSpec("1", "One", sui.label("One panel"), undefined, true)],
      {
        onCloseRequest() {
          throw new RangeError("close failed");
        },
      },
    ),
  );
  const errors = await capturingErrors(() => {
    running.click(running.render().getOne({ role: "button", name: "Close One" }));
  });
  assert.equal(errors.length, 1);
  assert.deepEqual(state.snapshot().hidden, []);
  assert.equal(state.isRegistered("1"), true);
});

test("a lone panel can go without its tab header", () => {
  const state = new sui.DockState(new sui.DockLayout(sui.DockNode.tabs(["1"]), [], ["2"]));
  const panels = [
    new sui.DockPanelSpec("1", "One", sui.label("One panel")),
    new sui.DockPanelSpec("2", "Two", sui.label("Two panel")),
  ];
  const running = start(sui.dockWorkspace(state, panels, { loneTabHeader: false }));

  let snapshot = running.render();
  assert.equal(snapshot.find({ name: "One panel" }).length, 1);
  assert.equal(snapshot.find({ role: "button", name: "One" }).length, 0);

  // A second docked panel brings the headers back.
  assert.equal(state.dock("2", "1", "right"), true);
  snapshot = running.render();
  assert.equal(snapshot.find({ role: "button", name: "One" }).length, 1);
  assert.equal(snapshot.find({ role: "button", name: "Two" }).length, 1);
});

// A dock workspace beside a "Shelf" drag source and a "Tray" drop target, all
// in one drag scope.
function workspaceWithNeighbors(state, { shelf = {}, tray = {} } = {}) {
  const scope = new sui.DragScope();
  const tile = (name) => sui.sizedBox({ child: sui.label(name), width: 120, height: 120 });
  const panels = [
    new sui.DockPanelSpec("1", "One", sui.label("One panel")),
    new sui.DockPanelSpec("2", "Two", sui.label("Two panel")),
  ];
  const workspace = sui.dockWorkspace(state, panels, { dragScope: scope });
  const running = start(
    sui.row([
      sui.column([
        sui.draggable(scope, tile("Shelf"), "shelf-entry", shelf),
        sui.dropTarget(scope, tile("Tray"), { effect: "move", ...tray }),
      ]),
      sui.sizedBox({ child: workspace, width: 700, height: 500 }),
    ]),
  );
  const center = (query) => running.render().getOne(query).center;
  return { running, center };
}

// Presses at `from`, drags to `to`, and leaves the pointer held there.
function dragTo(running, from, to) {
  running.handleEvent(sui.Event.pointer("down", from, undefined, undefined, "primary", 1));
  // The first moves start the drag; the repeated ones settle on the target.
  for (const position of [new sui.Point(from.x + 20, from.y + 20), to, to]) {
    running.handleEvent(sui.Event.pointer("move", position, undefined, undefined, undefined, 1));
  }
}

function release(running, position) {
  running.handleEvent(sui.Event.pointer("up", position, undefined, undefined, "primary"));
}

test("a draggable carrying a dock panel docks it in the workspace", () => {
  const state = new sui.DockState(new sui.DockLayout(sui.DockNode.tabs(["1"]), [], ["2"]));
  const started = [];
  const ended = [];
  const { running, center } = workspaceWithNeighbors(state, {
    shelf: {
      dockPanel: "2",
      onStart: (payload) => started.push(payload),
      onEnd: (payload) => ended.push(payload),
    },
  });
  const panel = center({ name: "One panel" });
  dragTo(running, center({ name: "Shelf" }), panel);
  release(running, panel);

  assert.deepEqual(state.snapshot().hidden, []);
  assert.equal(running.render().find({ role: "button", name: "Two" }).length, 1);
  assert.deepEqual(started, ["shelf-entry"]);
  assert.deepEqual(ended, ["shelf-entry"]);
  assert.throws(() => sui.draggable(new sui.DragScope(), sui.label("Bad"), "bad", { dockPanel: "two" }));
});

test("a drop target receives a tab dragged out of the workspace", () => {
  const state = tabsState("1", "2");
  const panels = [];
  const texts = [];
  const { running, center } = workspaceWithNeighbors(state, {
    tray: {
      onDrop: (payload) => texts.push(payload),
      onDockPanelDrop: (panel) => panels.push(panel),
    },
  });
  const tray = center({ name: "Tray" });
  dragTo(running, center({ role: "button", name: "Two" }), tray);
  release(running, tray);
  assert.deepEqual(panels, ["2"]);
  assert.deepEqual(texts, []);

  // A text drag in the same scope still reaches the text callback.
  dragTo(running, center({ name: "Shelf" }), tray);
  release(running, tray);
  assert.deepEqual(texts, ["shelf-entry"]);
  assert.deepEqual(panels, ["2"]);
});

test("a drop target without a dock panel callback refuses a dragged tab", () => {
  const state = tabsState("1", "2");
  const texts = [];
  const hovers = [];
  const { running, center } = workspaceWithNeighbors(state, {
    tray: {
      onDrop: (payload) => texts.push(payload),
      onHoverChange: (hovered) => hovers.push(hovered),
    },
  });
  const tray = center({ name: "Tray" });
  dragTo(running, center({ role: "button", name: "Two" }), tray);
  release(running, tray);
  assert.deepEqual(texts, []);
  assert.deepEqual(hovers, []);
});

test("a drop target reports a drag that rests on it", () => {
  const state = tabsState("1", "2");
  let dwells = 0;
  const texts = [];
  const files = [];
  const { running, center } = workspaceWithNeighbors(state, {
    tray: {
      dwellSeconds: 0.4,
      onDwell: () => (dwells += 1),
      onDrop: (payload) => texts.push(payload),
      onFileOver: (paths, x, y) => files.push([paths, x, y]),
      onFileDrop: (paths, x, y) => files.push([paths, x, y]),
      highlight: true,
    },
  });
  const tray = center({ name: "Tray" });
  dragTo(running, center({ name: "Shelf" }), tray);
  running.advanceTime(0.2);
  assert.equal(dwells, 0);
  running.advanceTime(0.3);
  assert.equal(dwells, 1);
  running.advanceTime(2);
  assert.equal(dwells, 1);

  // The drag goes on: the target still takes the drop.
  release(running, tray);
  assert.deepEqual(texts, ["shelf-entry"]);
  assert.deepEqual(files, []);
  assert.throws(() => sui.dropTarget(new sui.DragScope(), sui.label("Bad"), { dwellSeconds: -1 }));
});

test("retainPanels prunes a saved layout", () => {
  const saved = new sui.DockLayout(
    sui.DockNode.split("horizontal", 0.3, sui.DockNode.tabs(["1"]), sui.DockNode.tabs(["9"])),
    [new sui.DockFloatingGroup("1", ["8"], "8", new sui.Rect(10, 10, 300, 200))],
    ["7"],
  );
  const pruned = saved.retainPanels(["1"]);
  assert.deepEqual(pruned.floating, []);
  assert.deepEqual(pruned.hidden, []);
  // The remaining layout is valid and holds only panel 1.
  const state = new sui.DockState(pruned);
  assert.equal(state.hide("1"), true);
  assert.throws(() => state.activate("9"));
});
