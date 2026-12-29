import { beforeEach, expect, test, vi } from "vitest";
import type { Circuit, WorkbenchEvents, WorkbenchHandle } from "../../contracts";
import { emptySchematic } from "../../contracts";
import { Emitter } from "../../emitter";
import { findDeck } from "../../examples/decks";
import { loadFixture } from "../../fixtures";
import { SCHEMATIC_EXAMPLES } from "../../schematic";
import { SimulatorView } from "./index";
import { INITIAL_LAYOUT, parseLayout, toggle, tracks } from "./layout";
import { checkCircuit, decodeCircuit, encodeCircuit, HANDED_OVER, isSmall, MOST_LINK, packCircuit } from "./link";
import { createMenu } from "./menu";
import { Panes } from "./panes";

const netlist: Circuit = { kind: "netlist", netlist: { text: "Grüße\nR1 a 0 1k\n", files: { "a.inc": "x" } } };
const rcCircuit = SCHEMATIC_EXAMPLES[0]?.document ?? emptySchematic();
const schematic: Circuit = { kind: "schematic", schematic: rcCircuit, files: { "a.inc": "x" } };
const both: Circuit = { ...netlist, schematic: rcCircuit };

beforeEach(() => {
  localStorage.clear();
  document.body.replaceChildren();
});

test("circuits survive a link", async () => {
  for (const circuit of [netlist, schematic, both]) {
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
  expect(await packCircuit(bomb)).toBeNull();
});

test("only what has the form of a circuit is accepted", () => {
  const [component] = rcCircuit.components;
  const changed = (more: object) => ({ kind: "schematic", schematic: { ...rcCircuit, ...more } });
  expect(checkCircuit(changed({}))).not.toBeNull();
  for (const wrong of [
    null,
    { kind: "netlist", netlist: { text: 1, files: {} } },
    changed({ version: 9 }),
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

test("a link leaves out the drawing, or gives up, when it would be too long", async () => {
  // Digits that do not repeat hardly become smaller.
  const noise = (length: number) => Array.from({ length }, (_, i) => Math.sin(i).toString(36).slice(3, 9)).join("");
  const large: Circuit = { ...both, schematic: { ...rcCircuit, directives: noise(3000) } };
  const text = (await packCircuit(large)) ?? "";
  expect(text.length).toBeLessThanOrEqual(MOST_LINK);
  expect(await decodeCircuit(text)).toEqual(netlist);
  expect(await packCircuit({ kind: "netlist", netlist: { text: noise(3000), files: {} } })).toBeNull();
  expect(await decodeCircuit((await packCircuit({ ...both, isEdited: true })) ?? "")).toEqual(both);
});

test("examples have addresses, but scripts have none", () => {
  expect(findDeck("amplifiers/cascode")?.text).toContain("ascode");
  expect(findDeck("amplifiers/cascode")?.files).toEqual({});
  expect(findDeck("varistor")?.files["varistor.va"]).toContain("module varistor(p, n);");
  expect(findDeck("sar_converter")?.files["sar_converter.v"]).toContain("module sar ");
  expect(findDeck("script_load_sweep")).toBeNull();
  expect(findDeck("../Cargo")).toBeNull();
  expect(SCHEMATIC_EXAMPLES.filter(({ id }) => findDeck(id) !== null)).toEqual([]);
});

test("the panes follow the circuit until somebody arranges them", () => {
  const panes = new Panes();
  const closed = () =>
    [...panes.element.querySelectorAll<HTMLElement>(".pane-closed")].map(({ dataset }) => dataset["pane"]);
  vi.stubGlobal("innerHeight", 900);
  panes.favour("schematic");
  expect(closed()).toEqual(["netlist"]);
  panes.favour("netlist");
  expect(closed()).toEqual(["schematic"]);
  vi.stubGlobal("innerHeight", 640);
  panes.favour("schematic");
  expect(closed()).toEqual(["netlist", "readings"]);
  vi.stubGlobal("innerHeight", 900);
  panes.favour("netlist");
  panes.element.querySelector<HTMLElement>("#pane-schematic-title")?.click();
  panes.favour("schematic");
  expect(closed()).toEqual([]);
  vi.unstubAllGlobals();
  panes.destroy();
});

function fakeBench({ hasEdits = false } = {}) {
  const events = new Emitter<WorkbenchEvents>();
  const bench = {
    on: events.on.bind(events),
    open: vi.fn(),
    run: vi.fn(),
    hasEdits: () => hasEdits,
    setLive: vi.fn(),
    stop: vi.fn(),
    destroy: vi.fn(),
    getCircuit: () => netlist,
    getNetlist: () => ({ text: "", files: {} }),
  } satisfies WorkbenchHandle;
  return { bench, events };
}

test("only a small circuit from a link runs, and not for ever", async () => {
  const { bench } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: await encodeCircuit(netlist) }));
  expect(bench.open).toHaveBeenCalledExactlyOnceWith(netlist, { run: true, atMost: 10_000 });
  await view.follow(new URLSearchParams());
  expect(bench.open).toHaveBeenCalledTimes(1);
  const large: Circuit = { kind: "netlist", netlist: { text: "* note\n".repeat(2000), files: {} } };
  expect(isSmall(large)).toBe(false);
  await view.follow(new URLSearchParams({ circuit: await encodeCircuit(large) }));
  expect(bench.open).toHaveBeenLastCalledWith(large, { run: false });
  view.destroy();
});

test("a circuit from the documentation is taken once, whatever its size", async () => {
  const { bench } = fakeBench();
  const view = new SimulatorView(async () => bench);
  const large: Circuit = { kind: "netlist", netlist: { text: "* note\n".repeat(200_000), files: {} } };
  localStorage.setItem(`ohmic.${HANDED_OVER}`, JSON.stringify(large));
  await view.follow(new URLSearchParams({ [HANDED_OVER]: "" }));
  expect(bench.open).toHaveBeenCalledExactlyOnceWith(large, { run: false });
  expect(localStorage.getItem(`ohmic.${HANDED_OVER}`)).toBeNull();
  await view.follow(new URLSearchParams({ [HANDED_OVER]: "" }));
  expect(bench.open).toHaveBeenCalledTimes(1);
  expect(view.element.querySelector(".tools-notice")?.textContent).toContain("no longer there");
  view.destroy();
});

test("the last circuit comes back, and a broken link says so", async () => {
  localStorage.setItem("ohmic.circuit", JSON.stringify(netlist));
  const { bench, events } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: "abc" }));
  expect(bench.open).toHaveBeenCalledExactlyOnceWith(netlist, { run: false });
  const button = view.element.querySelector(".button-run");
  events.emit("status", { state: "running", text: "Running" });
  expect(button?.textContent).toBe("Stop");
  view.destroy();
});

test("a result without waveforms opens its pane, unless the circuit ran by itself", async () => {
  vi.stubGlobal("matchMedia", (media: string) => Object.assign(new EventTarget(), { matches: true, media }));
  const { bench, events } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: "abc" }));
  const title = view.element.querySelector<HTMLElement>("#pane-readings-title");
  const isOpen = () => title?.getAttribute("aria-expanded");
  if (isOpen() === "true") title?.click();
  const result = { ...(await loadFixture("failed")), sets: [] };
  events.emit("result", result);
  expect(isOpen()).toBe("false");
  events.emit("run", null);
  events.emit("result", result);
  expect(isOpen()).toBe("true");
  view.destroy();
  vi.unstubAllGlobals();
});

test("an edit ends the promise to show a result, and Run right after it gives it again", async () => {
  vi.stubGlobal("matchMedia", (media: string) => Object.assign(new EventTarget(), { matches: true, media }));
  const { bench, events } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ circuit: "abc" }));
  const title = view.element.querySelector<HTMLElement>("#pane-readings-title");
  const isOpen = () => title?.getAttribute("aria-expanded");
  if (isOpen() === "true") title?.click();
  const result = { ...(await loadFixture("failed")), sets: [] };
  events.emit("run", null);
  // Also one without a key, as by voice. The result is then that of the run that begins by itself.
  events.emit("change", netlist);
  events.emit("result", result);
  expect(isOpen()).toBe("false");
  events.emit("change", netlist);
  events.emit("run", null);
  events.emit("result", result);
  expect(isOpen()).toBe("true");
  view.destroy();
  vi.unstubAllGlobals();
});

test("the first example does not lead away from a tab that somebody chose while it was loading", async () => {
  vi.stubGlobal("matchMedia", (media: string) => Object.assign(new EventTarget(), { matches: false, media }));
  for (const hasChosen of [false, true]) {
    localStorage.clear();
    const { bench, events } = fakeBench();
    let connect = () => {};
    const view = new SimulatorView((panes) => {
      // As the workbench does, which shows what it opens.
      bench.open.mockImplementation(() => {
        panes.show("schematic");
        events.emit("run", null);
      });
      return new Promise((resolve) => (connect = () => resolve(bench)));
    });
    const followed = view.follow(new URLSearchParams());
    const tab = [...view.element.querySelectorAll<HTMLElement>("[role=tab]")].find(({ textContent }) => textContent === "Netlist");
    if (hasChosen) {
      tab?.dispatchEvent(new Event("pointerdown", { bubbles: true }));
      tab?.click();
    }
    connect();
    await followed;
    expect(bench.open).toHaveBeenCalledTimes(1);
    const selected = view.element.querySelector("[role=tab][aria-selected=true]");
    expect(selected?.textContent).toBe(hasChosen ? "Netlist" : "Oscilloscope");
    view.destroy();
  }
  vi.unstubAllGlobals();
});

test("the first example does not replace what somebody already wrote", async () => {
  localStorage.clear();
  const { bench } = fakeBench({ hasEdits: true });
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams());
  expect(bench.open).not.toHaveBeenCalled();
  const opened = view.open(schematic);
  await vi.waitFor(() => expect(document.querySelector("body > dialog")).not.toBeNull());
  document.querySelector<HTMLElement>("body > dialog button")?.click();
  await opened;
  view.destroy();
});

test("a change is kept when the page is left before the pause is over", async () => {
  const { bench, events } = fakeBench();
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ example: "divider" }));
  events.emit("change", schematic);
  expect(localStorage.getItem("ohmic.circuit")).toContain('"kind":"netlist"');
  dispatchEvent(new Event("pagehide"));
  expect(JSON.parse(localStorage.getItem("ohmic.circuit") ?? "")).toEqual(schematic);
  view.destroy();
});

test("edits by hand are only replaced after a question", async () => {
  const { bench } = fakeBench({ hasEdits: true });
  const view = new SimulatorView(async () => bench);
  await view.follow(new URLSearchParams({ example: "divider" }));
  expect(bench.open).toHaveBeenCalledTimes(1);
  const answer = async (name: string) => {
    const opened = view.open(schematic);
    await vi.waitFor(() => expect(document.querySelector("body > dialog")).not.toBeNull());
    const buttons = [...document.querySelectorAll<HTMLElement>("body > dialog button")];
    buttons.find(({ textContent }) => textContent === name)?.click();
    await opened;
  };
  await answer("Keep my netlist");
  expect(bench.open).toHaveBeenCalledTimes(1);
  await answer("Open the other circuit");
  expect(bench.open).toHaveBeenLastCalledWith(schematic, { run: true });
  view.destroy();
});

test("a bench that cannot be loaded gives a message", async () => {
  const view = new SimulatorView(() => Promise.reject(new Error("offline")));
  await new Promise((done) => setTimeout(done));
  expect(view.element.querySelector(".tools-notice")?.textContent).toContain("could not be downloaded");
});

test("the menu closes after a command, with Escape and beside it, but not after a switch", () => {
  const command = Object.assign(document.createElement("button"), { type: "button" });
  const box = Object.assign(document.createElement("input"), { type: "checkbox" });
  const menu = createMenu(command, box);
  document.body.append(menu);
  const more = menu.querySelector<HTMLButtonElement>(".tools-more")!;
  const isOpen = () => more.getAttribute("aria-expanded") === "true";
  more.click();
  box.click();
  expect(isOpen()).toBe(true);
  command.focus();
  command.click();
  expect([isOpen(), document.activeElement === more]).toEqual([false, true]);
  more.click();
  box.focus();
  box.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  expect([isOpen(), document.activeElement === more]).toEqual([false, true]);
  more.click();
  document.body.dispatchEvent(new Event("pointerdown", { bubbles: true }));
  expect(isOpen()).toBe(false);
  menu.remove();
});
