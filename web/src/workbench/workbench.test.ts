import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type {
  BenchStatus,
  CheckReport,
  Diagnostic,
  DrawingRequest,
  NetlistDrawing,
  SchematicDocument,
  SimulationResult,
  Simulator,
  WorkbenchHandle,
} from "../contracts";
import { h } from "../dom";
import { loadFixture } from "../fixtures";
import { mountSchematic, SCHEMATIC_EXAMPLES } from "../schematic";
import { mountScope } from "../scope";
import { mountWorkbench } from "./index";
import { mountPlainEditor } from "./plain-editor";

const drawing: SchematicDocument = {
  version: 3,
  title: "Load",
  components: [
    {
      ...{ id: "a", kind: "resistor", name: "R1", at: { x: 0, y: 0 } },
      ...{ rotation: 0, mirrored: false, values: { value: "1000" } },
    },
  ],
  wires: [],
  directives: ".op",
};
const divider = { kind: "netlist", netlist: { text: "Mine\nR1 a 0 5\n.op\n", files: {} } } as const;
const fine: CheckReport = {
  ...{ title: "", diagnostics: [], notes: [], runnable: true, analyses: [], points: 1, signals: [], requested: [] },
};

/** What a drawing of the netlist gives. */
let drawn: NetlistDrawing | null;
const drawNetlist = vi.fn(async (_request: DrawingRequest) => drawn);

let element: HTMLElement;
let bench: WorkbenchHandle;
let answer: SimulationResult;
let report: CheckReport;
let status: BenchStatus | null;
let shown: string[];
/** Gives the answer. Until then, the simulation runs. */
let finish: (result?: SimulationResult) => void;
let isSlow: boolean;
/** Whether the simulator is there, or still loads until `begin`. */
let isLoaded: boolean;
let begin: () => void;

const simulator = {
  check: vi.fn(async () => report),
  run: vi.fn((_request, onUpdate, onBegin) => {
    if (isLoaded) onBegin?.();
    begin = () => onBegin?.();
    const ending = new Promise<SimulationResult>((resolve) => {
      finish = (result = answer) => {
        finish = () => {};
        onUpdate?.(result);
        resolve(result);
      };
    });
    if (!isSlow) finish();
    return ending;
  }),
  stop: vi.fn(() => finish({ ...answer, status: "stopped" })),
  dispose: vi.fn(),
} satisfies Simulator;

const text = () => element.querySelector("textarea.plain") as HTMLTextAreaElement;
const part = (name: string) => element.querySelector(`.${name}`) as HTMLElement;
const press = (name: string, where = element) => {
  const buttons = [...where.querySelectorAll("button")];
  const button = buttons.find((button) => button.textContent?.startsWith(name));
  if (!button) throw new Error(`no button ${name}`);
  button.click();
};

function type(value: string): void {
  text().value = value;
  text().dispatchEvent(new Event("input"));
}

/** Changes the value of the only part. */
function draw(value: string): void {
  const canvas = element.querySelector(".sch-canvas");
  canvas?.dispatchEvent(new KeyboardEvent("keydown", { key: "." }));
  vi.advanceTimersByTime(50);
  const field = element.querySelector<HTMLInputElement>('.sch [name="value"]');
  if (!field) throw new Error("the part has no field");
  field.value = value;
  field.dispatchEvent(new Event("input"));
}

/** Long enough for a check and what follows it. */
const pause = () => vi.advanceTimersByTimeAsync(400);

beforeEach(async () => {
  localStorage.clear();
  answer = await loadFixture("failed");
  vi.useFakeTimers();
  vi.clearAllMocks();
  report = fine;
  finish = () => {};
  isSlow = false;
  isLoaded = true;
  shown = [];
  element = h("div");
  document.body.append(element);
  const pane = (name: string) => {
    const place = h("div", { class: name });
    element.append(place);
    return place;
  };
  bench = mountWorkbench({
    ...{ simulator, drawNetlist, mountSchematic, mountScope, mountEditor: mountPlainEditor },
    panes: {
      ...{ schematic: pane("schematic"), netlist: pane("netlist"), scope: pane("scope-pane") },
      readings: pane("readings-pane"),
      sliders: pane("sliders-pane"),
      show: (name) => shown.push(name),
    },
  });
  bench.on("status", (now) => {
    status = now;
  });
});

afterEach(() => {
  bench.destroy();
  for (const pane of element.children) expect(pane.childElementCount).toBe(0);
  element.remove();
  vi.useRealTimers();
});

test("the netlist follows the drawing until somebody edits it", () => {
  bench.open({ kind: "schematic", schematic: drawing });
  expect(part("netlist").textContent).toContain("This text comes from the drawing");
  draw("2k");
  expect(text().value).toContain("R1 r1_a r1_b 2k");
  expect(bench.getCircuit().kind).toBe("schematic");
  expect(bench.hasEdits()).toBe(false);

  type("Mine\nR1 a 0 5\n.op\n");
  expect(bench.hasEdits()).toBe(true);
  draw("3k");
  expect(text().value).toContain("Mine");
  expect(part("schematic").textContent).toContain("runs instead of this drawing");
  // Both are kept, for links and for the next visit.
  expect(bench.getCircuit()).toMatchObject({
    ...{ kind: "netlist", netlist: { text: "Mine\nR1 a 0 5\n.op\n" }, isEdited: true },
    schematic: { components: [{ values: { value: "3k" } }] },
  });

  press("Use the drawing");
  expect(text().value).toContain("R1 r1_a r1_b 3k");
  expect(bench.getCircuit().kind).toBe("schematic");
});

test("undoing all edits makes the netlist follow the drawing again", () => {
  bench.open({ kind: "schematic", schematic: drawing });
  const before = text().value;
  type(`${before}*`);
  type(before);
  expect(bench.hasEdits()).toBe(false);
  draw("2k");
  expect(text().value).toContain("2k");
});

test("drawing beside a netlist does not replace it, and opening a drawing does", () => {
  bench.open(divider);
  part("schematic").querySelector<HTMLElement>(".sch-canvas")?.dispatchEvent(new KeyboardEvent("keydown", { key: "g" }));
  part("schematic").querySelector<HTMLElement>(".sch-canvas")?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
  expect(bench.getCircuit().schematic?.components).toHaveLength(1);
  expect(text().value).toBe(divider.netlist.text);
  const example = SCHEMATIC_EXAMPLES[0]?.document.title ?? "";
  press(example, part("schematic"));
  expect(text().value).toContain(example);

  type("Mine");
  press(example, part("schematic"));
  expect(text().value).toBe("Mine");
});

test("a netlist is checked once after typing", async () => {
  type("a");
  type("ab");
  await pause();
  expect(simulator.check).toHaveBeenCalledTimes(1);
  expect(simulator.run).not.toHaveBeenCalled();
});

test("an unfinished drawing is no mistake", async () => {
  const diagnostic = { hint: null, place: null };
  const empty: Diagnostic = { ...diagnostic, severity: "error", code: "E0616", message: "no elements" };
  report = { ...fine, runnable: false, diagnostics: [empty] };
  bench.open({ kind: "schematic", schematic: { ...drawing, components: [], directives: "" } });
  await pause();
  expect(status).toEqual({ state: "ready", text: "Empty drawing" });
  expect(part("readings-pane").textContent).not.toContain("no elements");

  const unasked: Diagnostic = { ...diagnostic, severity: "warning", code: "W1101", message: "no analysis" };
  report = { ...fine, runnable: false, diagnostics: [unasked] };
  bench.open({ kind: "schematic", schematic: { ...drawing, directives: "" } });
  await pause();
  expect(status).toEqual({ state: "ready", text: "No analysis yet" });
  expect(part("readings-pane").textContent).toContain("no analysis");

  // An empty text is not a drawing that somebody begins.
  report = { ...fine, runnable: false, diagnostics: [empty] };
  bench.open({ kind: "netlist", netlist: { text: "", files: {} } });
  await pause();
  expect(status).toMatchObject({ state: "error" });
});

test("a circuit that ran is simulated again after a change", async () => {
  bench.open(divider, { run: true });
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(1);
  type("Mine\nR1 a 0 6\n.op\n");
  type("Mine\nR1 a 0 60\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  expect(simulator.run.mock.lastCall?.[0].netlist.text).toContain("60");

  report = { ...fine, runnable: false, diagnostics: [message(2)] };
  type("Mine\nR1 a 0 x\n.op\n");
  await pause();
  expect(status).toEqual({ state: "error", text: "1 error" });
  expect(part("readings-pane").textContent).toContain("is wrong");
  report = fine;
  bench.setLive(false);
  type("Mine\nR1 a 0 7\n.op\n");
  await pause();
  expect(status?.state).toBe("changed");
  expect(simulator.run).toHaveBeenCalledTimes(2);
  bench.setLive(true);
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(3);
});

test("a long simulation goes on when the circuit changes, and can be stopped", async () => {
  isSlow = true;
  bench.open(divider, { run: true });
  await vi.advanceTimersByTimeAsync(3000);
  type("Mine\nR1 a 0 6\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(1);
  expect(status?.state).toBe("running");
  bench.stop();
  expect(status?.state).toBe("changed");
  type("Mine\nR1 a 0 8\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(1);
});

test("the end of a simulation does not hide a mistake that was made meanwhile", async () => {
  isSlow = true;
  bench.open(divider, { run: true });
  const mistake = { severity: "error", code: "E1", message: "no such element", hint: null, place: null } as const;
  report = { ...fine, runnable: false, diagnostics: [mistake] };
  type("Mine\nR1 a 0\n.op\n");
  await pause();
  expect(status?.state).toBe("running");
  finish();
  expect(status).toEqual({ state: "error", text: "1 error" });
  expect(part("readings").textContent).toContain("no such element");
});

test("a run that somebody asks for is told apart from one that begins by itself", async () => {
  const asked = vi.fn();
  bench.on("run", asked);
  bench.open(divider, { run: true });
  expect(asked).toHaveBeenCalledTimes(1);
  type("Mine\nR1 a 0 6\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  expect(asked).toHaveBeenCalledTimes(1);
});

test("the time for loading the simulator does not count for the circuit", async () => {
  [isSlow, isLoaded] = [true, false];
  bench.open(divider, { run: true, atMost: 5000 });
  await vi.advanceTimersByTimeAsync(20_000);
  expect(status?.state).toBe("running");
  begin();
  await vi.advanceTimersByTimeAsync(100);
  finish();
  type("Mine\nR1 a 0 6\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(2);
});

test("Run takes over what began by itself, and only then it can be stopped", async () => {
  bench.open(divider, { run: true });
  isSlow = true;
  type("Mine\nR1 a 0 6\n.op\n");
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  bench.run();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  expect(status).toEqual({ state: "running", text: "Running" });
  // Another circuit is another simulation.
  finish();
  type("Mine\nR1 a 0 7\n.op\n");
  await pause();
  type("Mine\nR1 a 0 8\n.op\n");
  bench.run();
  expect(simulator.run).toHaveBeenCalledTimes(4);
});

test("a simulation with a limit is stopped, and says so", async () => {
  isSlow = true;
  bench.open(divider, { run: true, atMost: 5000 });
  await vi.advanceTimersByTimeAsync(5100);
  expect(status).toMatchObject({ state: "ready", text: expect.stringContaining("Stopped after 5 s") });
});

test("the end of an older simulation does not count", () => {
  isSlow = true;
  const results = vi.fn();
  bench.on("result", results);
  bench.open(divider, { run: true });
  bench.run();
  expect(results).not.toHaveBeenCalled();
  finish();
  expect(results).toHaveBeenCalledTimes(1);
});

test("a run shows waveforms and values", async () => {
  vi.useRealTimers();
  answer = await loadFixture("rc-step");
  bench.run();
  expect(element.querySelectorAll(".scope-trace").length).toBeGreaterThan(0);
  expect(element.querySelector(".readings")?.textContent).toContain("thalf693.2 µ");
});

test("a signal that is asked for later comes to the screen", async () => {
  vi.useRealTimers();
  const full = await loadFixture("rc-step");
  const asking = (wanted: string[]) => ({
    ...full,
    sets: full.sets.map((set) => ({
      ...set,
      waves: set.waves.map((wave) => ({ ...wave, requested: wanted.includes(wave.name) })),
    })),
  });
  const names = full.sets.flatMap(({ waves }) => waves.map(({ name }) => name));
  const [first = "", second = ""] = names;
  const traces = () => [...element.querySelectorAll(".scope-trace")].map(({ textContent }) => textContent);
  answer = asking([first]);
  bench.run();
  expect(traces()).toEqual([first]);
  answer = { ...asking([first, second]), run: full.run + 1 };
  bench.run();
  expect(traces()).toEqual([first, second]);
});

const message = (line: number, text = "is wrong"): Diagnostic => ({
  ...{ severity: "error", code: "E1", message: text, hint: null },
  place: { file: null, from: 2, to: 4, line, column: 1 },
});

test("messages are text and lead to their line", () => {
  const hostile = "<img src=x onerror=alert(1)>";
  answer = { ...answer, diagnostics: [message(2, hostile)] };
  bench.open({ kind: "netlist", netlist: { text: "abcdefg", files: {} } }, { run: true });
  expect(element.querySelector("img")).toBeNull();
  expect(element.textContent).toContain(hostile);
  press("Line 2");
  expect([text().selectionStart, text().selectionEnd]).toEqual([2, 4]);
  expect(shown.at(-1)).toBe("netlist");
});

test("messages about a drawing lead to the component and mark it", () => {
  // V1, R1 and C1 follow the title and an empty line, and then the statements.
  answer = { ...answer, diagnostics: [message(4), message(7)] };
  const schematic = SCHEMATIC_EXAMPLES.find(({ id }) => id === "rc-low-pass")?.document ?? drawing;
  bench.open({ kind: "schematic", schematic }, { run: true });
  vi.advanceTimersByTime(50);
  expect(element.querySelector(".sch-problem")).not.toBeNull();
  expect(part("readings-pane").textContent).toContain("Line 7");
  press("R1", part("readings-pane"));
  vi.advanceTimersByTime(50);
  expect(shown.at(-1)).toBe("schematic");
  expect(element.querySelector(".sch-part.selected")).not.toBeNull();
  expect(part("schematic").textContent).toContain("is wrong");
});

const [resistor] = drawing.components;
const other = { ...drawing, title: "Mine", components: [{ ...resistor, values: { value: "5" } }] } as SchematicDocument;
/** Lets promises that are done go on. */
const settle = () => vi.advanceTimersByTimeAsync(0);
const undo = (key = "z") =>
  element.querySelector(".sch-canvas")?.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey: true }));

test("a netlist becomes a drawing, and one undo brings everything back", async () => {
  drawn = { document: other, isChange: false, notes: ["`Rx` stays in the text."] };
  bench.open(divider);
  expect(part("netlist").textContent).toContain("no drawing yet");
  press("Draw it", part("netlist"));
  await settle();
  expect(drawNetlist.mock.lastCall?.[0].netlist.text).toBe(divider.netlist.text);
  expect(text().value).toContain("R1 r1_a r1_b 5");
  expect(bench.getCircuit()).toMatchObject({ kind: "schematic", schematic: { title: "Mine" } });
  expect(shown.at(-1)).toBe("schematic");
  expect(part("schematic").textContent).toContain("`Rx` stays in the text.");
  // They follow each other again.
  draw("6");
  expect(text().value).toContain("R1 r1_a r1_b 6");

  undo();
  expect(text().value).toContain("R1 r1_a r1_b 5");
  undo();
  expect(text().value).toBe(divider.netlist.text);
  expect(bench.getCircuit()).toEqual(divider);
  undo("y");
  expect(text().value).toContain("R1 r1_a r1_b 5");
  expect(bench.getCircuit().kind).toBe("schematic");
});

const logic: SchematicDocument = {
  ...drawing,
  title: "Logic",
  components: ["inverter", "module"].map((kind, index) => ({
    ...{ id: kind, kind: kind as "inverter" | "module", name: `N${index + 1}`, at: { x: 0, y: 6 * index } },
    ...{ rotation: 0, mirrored: false, values: {} },
  })),
};

test("the modules of a drawing are files of its netlist, and not of the circuit", () => {
  bench.open({ kind: "schematic", schematic: logic, files: { "extra.lib": "* mine" } });
  expect(Object.keys(bench.getNetlist().files).sort()).toEqual(["counter.v", "extra.lib", "gates.v"]);
  expect(bench.getCircuit()).toMatchObject({ kind: "schematic", files: { "extra.lib": "* mine" } });
  expect(bench.getCircuit()).not.toHaveProperty(["files", "gates.v"]);
  // A drawing without them takes them away again.
  bench.open({ kind: "schematic", schematic: drawing });
  expect(bench.getNetlist().files).toEqual({});
});

test("an edit of a module counts as one of the netlist until it is undone or replaced", () => {
  bench.open({ kind: "schematic", schematic: logic });
  const { text: before, files } = bench.getNetlist();
  const edit = (source: string) => {
    // The plain editor has no field for files.
    Object.assign(files, { "counter.v": source });
    type(before);
  };
  const source = files["counter.v"] ?? "";
  edit("module counter(input clk); endmodule");
  expect(bench.hasEdits()).toBe(true);
  expect(part("netlist").textContent).toContain("Edited by hand");
  edit(source);
  expect(bench.hasEdits()).toBe(false);
  edit("module counter(input clk); endmodule");
  press("Use the drawing", part("netlist"));
  expect(bench.getNetlist().files["counter.v"]).toContain("Counts the rising edges");
  expect(bench.hasEdits()).toBe(false);
});

test("a netlist with an error leaves the drawing as it is", async () => {
  const place = { file: null, from: 0, to: 1, line: 3, column: 1 };
  const wrong: Diagnostic = { severity: "error", code: "E0601", message: "no such model", hint: null, place };
  drawn = { document: null, diagnostics: [wrong] };
  bench.open({ kind: "schematic", schematic: drawing });
  type("Mine\nR1 a 0 5\nD1 a 0 none\n.op\n");
  press("Draw it", part("schematic"));
  await settle();
  expect(bench.getCircuit().schematic).toEqual(drawing);
  expect(text().value).toContain("D1 a 0 none");
  expect(part("netlist").textContent).toContain("Not drawn, because of an error in line 3: no such model");
  expect(part("readings-pane").textContent).toContain("no such model");
  expect(status).toEqual({ state: "error", text: "1 error" });
});

test("the focus stays at the notes when their buttons go away", async () => {
  drawn = { document: null, diagnostics: [{ severity: "error", code: "E1190", message: "no", hint: null, place: null }] };
  bench.open(divider);
  const button = () => [...part("netlist").querySelectorAll("button")].find((one) => one.textContent === "Draw it");
  button()?.focus();
  button()?.click();
  const note = part("netlist").querySelector(".workbench-note");
  expect(document.activeElement).toBe(note);
  await settle();
  expect(document.activeElement).toBe(note);
  drawn = { document: other, isChange: false, notes: [] };
  button()?.click();
  await settle();
  expect(document.activeElement).toBe(part("schematic").querySelector(".workbench-note"));
  // Whoever went on to something else stays there.
  undo();
  button()?.click();
  text().focus();
  await settle();
  expect(document.activeElement).toBe(text());
});

test("a drawing of a netlist that changed meanwhile is not used", async () => {
  drawn = { document: other, isChange: false, notes: [] };
  bench.open(divider);
  press("Draw it", part("netlist"));
  type("Newer");
  await settle();
  expect(text().value).toBe("Newer");
  expect(bench.getCircuit().schematic).toBeUndefined();
});

/** What the last simulation was asked for. */
const asked = () => simulator.run.mock.lastCall?.[0] as { currents?: boolean };
const currentsButton = () =>
  element.querySelector('[aria-label="Show currents"]') as HTMLButtonElement;

test("the simulator gives currents only for a drawing that shows them", async () => {
  bench.open({ kind: "schematic", schematic: drawing }, { run: true });
  expect(asked().currents).toBe(true);
  currentsButton().click();
  bench.run();
  expect(asked().currents).toBe(false);
  bench.open(divider, { run: true });
  expect(asked().currents).toBe(false);
  expect(part("schematic").textContent).toContain("does not come from this drawing");
});

test("turning the currents on runs the circuit once more if they are missing", async () => {
  answer = { ...(await loadFixture("rc-step")), status: "done" };
  bench.open({ kind: "schematic", schematic: drawing });
  currentsButton().click();
  bench.run();
  await pause();
  const runs = simulator.run.mock.calls.length;
  currentsButton().click();
  expect(simulator.run.mock.calls.length).toBe(runs + 1);
  expect(asked().currents).toBe(true);
  // This simulator never gives any, and is not asked over and over.
  currentsButton().click();
  currentsButton().click();
  await pause();
  expect(simulator.run.mock.calls.length).toBe(runs + 1);
});

test("a long simulation does not run again by itself for the currents", async () => {
  answer = { ...(await loadFixture("rc-step")), status: "done" };
  bench.open({ kind: "schematic", schematic: drawing });
  currentsButton().click();
  isSlow = true;
  bench.run();
  await vi.advanceTimersByTimeAsync(3000);
  finish();
  await pause();
  const runs = simulator.run.mock.calls.length;
  currentsButton().click();
  await pause();
  expect(simulator.run.mock.calls.length).toBe(runs);
  expect(part("sch-flow-bar").textContent).toContain("Run the circuit to see them");
});

test("the drawing no longer says that the netlist is another one when it is not", async () => {
  bench.open({ kind: "schematic", schematic: drawing });
  bench.setLive(false);
  const own = text().value;
  type(`${own}* mine`);
  expect(part("sch-flow-bar").textContent).toContain("does not come from this drawing");
  type(own);
  expect(part("sch-flow-bar").textContent).not.toContain("does not come from this drawing");
  type(`${own}* mine`);
  press("Use the drawing");
  expect(part("sch-flow-bar").textContent).toContain("Run the circuit to see its currents.");
});

/** A slider for the only part, in the hand. */
async function takeSlider(): Promise<(position: number) => void> {
  bench.open({
    kind: "schematic",
    schematic: { ...drawing, sliders: [{ component: "a", key: "value", low: 100, high: 10e3, log: true, step: 0 }] },
  });
  bench.run();
  await pause();
  const range = part("sliders-pane").querySelector<HTMLInputElement>("input[type=range]")!;
  return (position) => {
    range.value = String(position);
    range.dispatchEvent(new Event("input"));
  };
}
const letGo = () => part("sliders-pane").querySelector("input[type=range]")?.dispatchEvent(new Event("change"));
const lastText = () => simulator.run.mock.lastCall?.[0].netlist.text;

test("the circuit runs while a slider moves, and the last value arrives", async () => {
  const slide = await takeSlider();
  vi.clearAllMocks();
  const states: string[] = [];
  bench.on("status", ({ state }) => states.push(state));
  isSlow = true;
  slide(150);
  for (const position of [160, 170, 200]) slide(position);
  expect(simulator.run).toHaveBeenCalledTimes(1);
  finish();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  expect(lastText()).toContain("10k");
  expect(states).toEqual([]);
  finish();
  letGo();
  // The answer of these tests is a failure.
  expect(states).toEqual(["error"]);
  await pause();
  expect(simulator.run).toHaveBeenCalledTimes(2);
  // Nothing was under way when another simulation began.
  expect(text().value).toContain("10k");
});

test("a slider starts nothing while the circuit runs only by hand", async () => {
  const slide = await takeSlider();
  bench.setLive(false);
  vi.clearAllMocks();
  slide(0);
  letGo();
  await pause();
  expect(simulator.run).not.toHaveBeenCalled();
  expect(text().value).toContain("100");
});

test("a slow circuit waits until the slider is let go", async () => {
  const slide = await takeSlider();
  isSlow = true;
  slide(10);
  await vi.advanceTimersByTimeAsync(1000);
  slide(20);
  expect(part("sliders-pane").textContent).toContain("when you let the slider go");
  finish();
  vi.clearAllMocks();
  slide(200);
  expect(simulator.run).not.toHaveBeenCalled();
  letGo();
  expect(lastText()).toContain("10k");
});
