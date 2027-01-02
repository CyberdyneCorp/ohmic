import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { SchematicHandle, SimulationResult } from "../../contracts";
import { mountSchematic } from "../index";
import { DOWN, ground, part, voltage } from "../examples/draw";
import { drawing } from "../model/testing";

const loop = drawing(
  [
    part("voltage-source", "V1", 0, 0, {}),
    part("resistor", "R1", 6, 0),
    part("resistor", "R2", 16, 0, {}, DOWN),
    ground(0, 4),
    voltage(12, 0),
  ],
  [
    [0, 0, 6, 0],
    [10, 0, 16, 0],
    [0, 4, 16, 4],
  ],
);

const wave = (name: string, unit: string, real: number[]) => ({
  ...{ name, unit, quantity: "other" as const, imaginary: null, requested: false },
  real: Float64Array.from(real),
});

/** A current of 1 mA that turns around, for 10 ms. */
function result(name: "tran" | "op" | "ac", run = 1): SimulationResult {
  const times = name === "tran" ? [0, 5e-3, 10e-3] : [0];
  const terminals = ["v1", "r1", "r2"].flatMap((element) => [0, 1].map((index) => ({ element, index })));
  const row = (current: number) => [-current, current, current, -current, current, -current];
  return {
    ...{ run, status: "done", message: null, title: "", diagnostics: [], notes: [], analyses: [{ name }] },
    progress: { fraction: 1, point: 0, analysis: 0, fallback: null },
    points: [{ index: 0, label: "", values: [], error: null, analyses: [] }],
    sets: [
      {
        ...{ id: 0, point: 0, analysis: 0, name, outer: [], length: times.length, complete: true },
        scale: name === "op" ? null : wave("time", "s", times),
        waves: [wave("v(r1_b)", "V", times.map((time) => 2 + 1000 * time))],
      },
    ],
    currents:
      name === "ac"
        ? []
        : [{ table: 0, terminals, times: Float64Array.from(times), values: Float32Array.from(times.flatMap((_, at) => row((1 - at) * 1e-3))) }],
  };
}

let element: HTMLElement;
let editor: SchematicHandle;
let times: (number | null)[];
/** The frames that the page asks for, by their numbers. */
let frames: Map<number, FrameRequestCallback>;
let now: number;
let reducesMotion: boolean;

const find = <E extends HTMLElement>(selector: string) => element.querySelector(selector) as E;
const bar = () => find(".sch-flow-bar");
const toggle = () => find<HTMLButtonElement>('[aria-label="Show currents"]');
const click = (label: string) => find<HTMLButtonElement>(`[aria-label="${label}"]`).click();
const key = (name: string) =>
  find(".sch-canvas").dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
const time = () => times.at(-1) ?? NaN;

/** Lets frames pass. */
function pass(count: number, milliseconds = 20): void {
  for (let frame = 0; frame < count; frame++) {
    now += milliseconds;
    const due = [...frames.values()];
    frames.clear();
    for (const one of due) one(now);
  }
}

function mount(): void {
  element = document.createElement("div");
  document.body.append(element);
  editor = mountSchematic(element, { document: loop });
  times = [];
  editor.on("time", ({ time }) => times.push(time));
  pass(2);
}

function unmount(): void {
  editor.destroy();
  element.remove();
}

beforeEach(() => {
  localStorage.clear();
  [frames, now, reducesMotion] = [new Map(), 1000, false];
  let count = 0;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frames.set(++count, callback);
    return count;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
  vi.stubGlobal("matchMedia", (query: string) => {
    return Object.assign(new EventTarget(), { matches: query.includes("reduced") && reducesMotion });
  });
  mount();
});

afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

describe("playing", () => {
  test("runs through the time of the analysis, and starts again", () => {
    editor.showCurrents(result("tran"));
    pass(51);
    // 10 ms in 10 s.
    expect(time()).toBeCloseTo(1e-3, 5);
    expect(find(".sch-flow-time").textContent).toBe("1.00 ms");
    pass(460);
    expect(time()).toBeLessThan(0.4e-3);
    click("Repeat");
    pass(600);
    expect(time()).toBe(10e-3);
    expect(frames.size).toBe(0);
    click("Play");
    pass(2);
    expect(time()).toBeLessThan(0.1e-3);
  });

  test("no frame is asked for while it is paused, off, or shows nothing", () => {
    expect(frames.size).toBe(0);
    editor.showCurrents(result("tran"));
    pass(5);
    expect(frames.size).toBe(1);
    click("Pause");
    pass(2);
    expect(frames.size).toBe(0);
    click("Play");
    expect(frames.size).toBe(1);
    toggle().click();
    pass(2);
    expect(frames.size).toBe(0);
    expect(time()).toBeNaN();
    toggle().click();
    pass(3);
    expect(frames.size).toBe(1);
    editor.showCurrents(null);
    pass(2);
    expect(frames.size).toBe(0);
  });

  test("rests while the page is hidden, and does not jump afterwards", () => {
    editor.showCurrents(result("tran"));
    pass(5);
    const before = time();
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(frames.size).toBe(0);
    now += 5000;
    visibility.mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    pass(2);
    expect(time() - before).toBeLessThan(0.05e-3);
    visibility.mockRestore();
  });

  test("the slider and the rate lead through time", () => {
    editor.showCurrents(result("tran"));
    click("Pause");
    const slider = find<HTMLInputElement>(".sch-flow-slider");
    slider.value = "500";
    slider.dispatchEvent(new Event("input"));
    expect(time()).toBeCloseTo(5e-3);
    expect(slider.getAttribute("aria-valuetext")).toBe("5.00 ms");
    // The probe shows the voltage at this time.
    pass(2);
    expect(find('[data-signal="v(r1_b)"]').textContent).toBe("7.00 V");
    const rate = find<HTMLSelectElement>(".sch-flow-rate");
    rate.value = "0.0001";
    rate.dispatchEvent(new Event("change"));
    click("Play");
    pass(51);
    expect(time()).toBeCloseTo(5.1e-3, 5);
  });

  test("an operating point is steady and has no time", () => {
    editor.showCurrents(result("op"));
    pass(5);
    expect(bar().dataset["state"]).toBe("steady");
    expect(frames.size).toBe(1);
    expect(times.filter((one) => one !== null)).toEqual([]);
  });
});

describe("what it shows", () => {
  test("says why there is nothing", () => {
    expect(bar().hidden).toBe(true);
    expect(toggle().title).toContain("Run the circuit to see its currents.");
    editor.showCurrents(result("ac"));
    expect(bar().textContent).toContain(".ac has no currents to show. Add .tran or .op.");
    expect(toggle().title).toContain(".ac has no currents");
    editor.showCurrents(null, "Because.");
    expect(bar().textContent).toContain("Because.");
    editor.setDocument(loop);
    expect(bar().hidden).toBe(true);
  });

  test("says at which nodes it does not know the currents", () => {
    const whole = result("tran");
    editor.showCurrents(whole);
    expect(find(".sch-flow-warning").textContent).toBe("");
    // At the node between the resistors, half of the current goes somewhere else.
    const [currents] = whole.currents;
    const values = currents!.values.map((value, at) => (at % 6 === 4 ? value / 2 : value));
    editor.showCurrents({ ...whole, currents: [{ ...currents!, values }] });
    expect(find(".sch-flow-warning").textContent).toContain("No charges at r1_b: not all currents there are known");
  });

  test("ends when a value changes, and goes on when parts only move", () => {
    editor.showCurrents(result("tran"));
    pass(20);
    const before = time();
    key(".");
    key("ArrowDown");
    pass(3);
    expect(time()).toBeGreaterThan(before);
    const field = find<HTMLInputElement>('[name="value"]');
    field.value = "7";
    field.dispatchEvent(new Event("input"));
    pass(3);
    expect(time()).toBeNaN();
    // The next result goes on from the same time.
    editor.showCurrents(result("tran", 2));
    pass(2);
    expect(time()).toBeGreaterThan(before);
  });
});

describe("the button", () => {
  test("is remembered, and has a key", () => {
    expect(editor.wantsCurrents()).toBe(true);
    const wanted: boolean[] = [];
    editor.on("currents", (event) => wanted.push(event.wanted));
    key("c");
    expect(wanted).toEqual([false]);
    expect(toggle().getAttribute("aria-pressed")).toBe("false");
    expect(bar().hidden).toBe(true);
    unmount();
    mount();
    expect(editor.wantsCurrents()).toBe(false);
    toggle().click();
    expect(editor.wantsCurrents()).toBe(true);
  });

  test("is off for people who want less motion, and then starts still", () => {
    unmount();
    reducesMotion = true;
    mount();
    expect(editor.wantsCurrents()).toBe(false);
    toggle().click();
    editor.showCurrents(result("tran"));
    pass(5);
    expect(time()).toBe(0);
    expect(frames.size).toBe(0);
    click("Play");
    pass(5);
    expect(time()).toBeGreaterThan(0);
  });
});
