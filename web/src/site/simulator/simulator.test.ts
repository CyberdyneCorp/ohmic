import { beforeEach, expect, test, vi } from "vitest";
import type { Circuit, WorkbenchEvents, WorkbenchHandle } from "../../contracts";
import { Emitter } from "../../emitter";
import { EXAMPLES } from "./examples";
import { SimulatorView } from "./index";
import { INITIAL_LAYOUT, parseLayout, toggle, tracks } from "./layout";
import { checkCircuit, decodeCircuit, encodeCircuit } from "./link";
import { Panes } from "./panes";
import { rcCircuit } from "./start";

const netlist: Circuit = { kind: "netlist", netlist: { text: "Grüße\nR1 a 0 1k\n", files: { "a.inc": "x" } } };
const schematic: Circuit = { kind: "schematic", schematic: rcCircuit };

beforeEach(() => {
  localStorage.clear();
  document.body.replaceChildren();
});

test("circuits survive a link", async () => {
  for (const circuit of [netlist, schematic]) {
    const text = await encodeCircuit(circuit);
    expect(text).toMatch(/^[\w-]+$/);
    expect(await decodeCircuit(text)).toEqual(circuit);
  }
});

test("links that are cut off, foreign or too large are refused", async () => {
  const text = await encodeCircuit(netlist);
  for (const wrong of ["", "a", "a%%%", text.slice(0, -9), `b${text.slice(1)}`]) {
    expect(await decodeCircuit(wrong)).toBeNull();
  }
  const bomb: Circuit = { kind: "netlist", netlist: { text: "a".repeat(2_000_000), files: {} } };
  expect(await decodeCircuit(await encodeCircuit(bomb))).toBeNull();
});

test("only what has the form of a circuit is accepted", () => {
  const [component] = rcCircuit.components;
  const changed = (more: object) => ({ kind: "schematic", schematic: { ...rcCircuit, ...more } });
  expect(checkCircuit(changed({}))).not.toBeNull();
  for (const wrong of [
    null,
    { kind: "netlist", netlist: { text: 1, files: {} } },
    changed({ version: 2 }),
    changed({ components: [{ ...component, kind: "toString" }] }),
    changed({ components: [{ ...component, rotation: 45 }] }),
    changed({ wires: [{ id: "w", from: { x: 0.5, y: 0 }, to: { x: 1, y: 0 } }] }),
  ]) {
    expect(checkCircuit(wrong)).toBeNull();
  }
});

test("closed panes leave their room to the others", () => {
  const one = toggle(INITIAL_LAYOUT, "schematic");
  expect(tracks(one).rows[0]).toMatch(/^auto auto minmax/);
  const both = toggle(one, "netlist");
  expect(tracks(both).strips).toEqual([true, false]);
  expect(tracks(both).columns).toMatch(/^auto auto minmax/);
  expect(toggle(toggle(both, "netlist"), "schematic")).toEqual(INITIAL_LAYOUT);
});

test("a saved layout is checked", () => {
  expect(parseLayout(JSON.parse(JSON.stringify(INITIAL_LAYOUT)))).toEqual(INITIAL_LAYOUT);
  expect(parseLayout({ columns: 0.5, rows: [0.5], collapsed: [] })).toBeNull();
  expect(parseLayout({ columns: 0.01, rows: [0.5, 0.5], collapsed: ["other"] })).toMatchObject({
    columns: 0.15,
    collapsed: [],
  });
});

test("splitters move by keyboard, and the layout is kept", () => {
  const panes = new Panes();
  document.body.append(panes.element);
  const splitter = panes.element.querySelector('[aria-orientation="vertical"]') as HTMLElement;
  splitter.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight" }));
  expect(splitter.getAttribute("aria-valuenow")).toBe("48");
  panes.destroy();
  const again = new Panes();
  expect(again.element.querySelector('[aria-orientation="vertical"]')?.getAttribute("aria-valuenow")).toBe("48");
  again.destroy();
});

test("the examples of the repository are offered, but no scripts", () => {
  expect(EXAMPLES.length).toBeGreaterThan(25);
  expect(EXAMPLES.map(({ name }) => name)).toContain("amplifiers/cascode");
  expect(EXAMPLES.map(({ name }) => name)).not.toContain("script_load_sweep");
});

function fakeBench() {
  const events = new Emitter<WorkbenchEvents>();
  const bench = {
    on: events.on.bind(events),
    open: vi.fn(),
    run: vi.fn(),
    stop: vi.fn(),
    destroy: vi.fn(),
    getCircuit: () => netlist,
    getNetlist: () => ({ text: "", files: {} }),
  } satisfies WorkbenchHandle;
  return { bench, events };
}

test("a circuit from a link opens but does not run", async () => {
  const { bench } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: await encodeCircuit(netlist) }));
  expect(bench.open).toHaveBeenCalledExactlyOnceWith(netlist);
  expect(bench.run).not.toHaveBeenCalled();
  await view.follow(new URLSearchParams());
  expect(bench.open).toHaveBeenCalledTimes(1);
  view.destroy();
});

test("the last circuit comes back, and a broken link says so", async () => {
  localStorage.setItem("ohmic.circuit", JSON.stringify(netlist));
  const { bench, events } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: "abc" }));
  expect(bench.open).toHaveBeenCalledExactlyOnceWith(netlist);
  const button = view.element.querySelector(".button-run");
  events.emit("running", true);
  expect(button?.textContent).toBe("Stop");
  view.destroy();
});

test("a bench that cannot be loaded gives a message", async () => {
  const view = new SimulatorView(() => Promise.reject(new Error("offline")));
  await new Promise((done) => setTimeout(done));
  expect(view.element.querySelector("[role=status]")?.textContent).toContain("could not be loaded");
});
