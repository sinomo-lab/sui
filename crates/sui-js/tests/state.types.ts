import { State, button, checkbox, label, rebuildOnChange, slider, textInput, virtualTable } from "../index.js";
import type { BindingValue, TableModel } from "../index.js";

const count = new State(0);
count.set(2);
count.update(n => n + 1);
const doubled: number = count.get() * 2;
const caption = count.select(n => n.toFixed(2));
caption.watch(text => { text.toUpperCase(); });
const next: Promise<string> = caption.changed();
const changes: AsyncIterable<number> = count.changes();
label(count);
rebuildOnChange([count, caption], () => label(doubled));

const enabled = new State(false);
enabled.set(true);
class Counter extends State<number> {}
new Counter(0).update(n => n + 1);
class LegacyState extends State {}
new LegacyState(0).set("ready");
function create<T extends BindingValue>(value: T): State<T> { return new State<T>(value); }
create("draft").get();
const title = new State("");
title.set("Name");
button(title, { enabled });
checkbox("Enabled", { checked: enabled });
slider("Count", { value: count });
textInput("Name", { value: title });

const mixed = new State<BindingValue>(0);
mixed.set("later");
textInput("Mixed", { value: mixed });
const mode = new State<"edit" | "view">("edit");
mode.set("view");

declare const model: TableModel;
virtualTable("Rows", [], model, { selected: title });
virtualTable("Rows", [], model, { selected: count });

// @ts-expect-error A numeric state only accepts numbers.
count.set("two");
// @ts-expect-error A mixed-state consumer could write a string into the counter.
const wider: State<BindingValue> = count;
// @ts-expect-error Updates must synchronously return the same value type.
count.update(async n => n + 1);
// @ts-expect-error A text input writes strings back into its state.
textInput("Name", { value: count });
// @ts-expect-error The field can produce strings outside the literal union.
textInput("Mode", { value: mode });
// @ts-expect-error Selection writes numeric or string keys.
virtualTable("Rows", [], model, { selected: enabled });
// @ts-expect-error Host state supports scalar values.
new State({ value: 1 });
