import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ScopeHandle, SimulationResult } from "../contracts";
import { type FixtureName, loadFixture } from "../fixtures";
import { csvOf } from "./export";
import { mountScope } from "./index";
import { type State, type ViewName } from "./model/state";
import { resultOf, sceneFrom, seconds, wave } from "./testing";
import { parseNumber } from "./model/number";
import { reading } from "./ui/tables";
import { plotOf } from "./views";

let element: HTMLElement;
let scope: ScopeHandle;
let shown: string[][];

beforeEach(() => {
  vi.useFakeTimers();
  element = document.createElement("div");
  document.body.append(element);
  scope = mountScope(element, {});
  shown = [];
  scope.on("signals", (event) => shown.push(event.shown));
});

afterEach(() => {
  scope.destroy();
  expect(element.childElementCount).toBe(0);
  element.remove();
  vi.useRealTimers();
});

const settle = () => vi.advanceTimersByTime(500);
const text = () => element.textContent ?? "";
const button = (name: string, nth = 0) => {
  const all = [...element.querySelectorAll("button")].filter(
    (button) => (button.getAttribute("aria-label") ?? button.textContent) === name,
  );
  if (!all[nth]) throw new Error(`no button ${name}`);
  return all[nth];
};
const select = (label: string, value: string) => {
  const field = [...element.querySelectorAll("label")].find(
    (field) => field.querySelector("span")?.textContent === label,
  );
  const control = field?.querySelector("select");
  if (!control) throw new Error(`no choice ${label}`);
  control.value = value;
  control.dispatchEvent(new Event("change"));
};
const knob = (label: string) => element.querySelector(`[role=slider][aria-label="${label}"]`)!;
const key = (target: Element, name: string) =>
  target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }));

test("nothing to show is said", () => {
  settle();
  expect(text()).toContain("Run a circuit");
});

test("signals on the screen are told once when they change", async () => {
  const result = await loadFixture("step-sweep");
  scope.setResult({ ...result, status: "running" });
  scope.setResult(result);
  expect(shown).toEqual([["v(in)", "v(out)"]]);
  scope.showSignal("I(V1)");
  expect(shown.at(-1)).toEqual(["v(in)", "v(out)", "i(v1)"]);
  scope.showSignal("v(nowhere)");
  expect(shown).toHaveLength(2);
  element.querySelector<HTMLElement>(".scope-channel-name")!.click();
  expect(shown.at(-1)).toEqual(["v(out)", "i(v1)"]);
  scope.setResult(null);
  expect(shown.at(-1)).toEqual([]);
});

test("a new run keeps channels, views and knobs that still fit", async () => {
  scope.setResult(await loadFixture("rc-step"));
  key(knob("Scale per division of v(out)"), "ArrowUp");
  expect(knob("Scale per division of v(out)").getAttribute("aria-valuetext")).toBe("500 mV");
  button("Remove v(in)").click();
  scope.setResult({ ...(await loadFixture("rc-step")), run: 2 });
  expect(shown.at(-1)).toEqual(["v(out)"]);
  expect(knob("Scale per division of v(out)").getAttribute("aria-valuetext")).toBe("500 mV");
  scope.setResult({ ...(await loadFixture("distortion")), run: 3 });
  expect(shown.at(-1)).toEqual(["v(b)", "v(c)"]);
});

test("measurements appear once the picture is still", async () => {
  scope.setResult(await loadFixture("rectifier"));
  expect(text()).not.toContain("Peak to peak");
  settle();
  expect(text()).toContain("50.00 Hz");
  button("Cursors").click();
  settle();
  expect(text()).toContain("Measured between the cursors");
  expect(text()).toContain("1 / Δt");
});

test("the spectrum shows purity and how good the samples are", async () => {
  scope.setResult(await loadFixture("distortion"));
  button("Spectrum").click();
  settle();
  for (const part of ["THD+N", "SINAD", "SFDR", "Highest lines", "2 periods", "an error of about"]) {
    expect(text()).toContain(part);
  }
  select("Window", "blackman-harris");
  settle();
  expect(text()).toContain("needs at least 8 periods");
});

test("maths channels are added with a sign and a unit", async () => {
  scope.setResult(await loadFixture("rc-step"));
  button("Add").click();
  expect(shown.at(-1)).toEqual(["v(in)", "v(out)", "v(in) − v(out)"]);
  button("Add").click();
  expect(shown.at(-1)).toHaveLength(3);
  select("Maths", "derivative");
  select("A", "v(out)");
  button("Add").click();
  expect(shown.at(-1)!.at(-1)).toBe("d v(out) / dt");
  settle();
  expect(text()).toContain("V/s");
});

test("the trigger works by keys", async () => {
  scope.setResult(await loadFixture("rectifier"));
  // Until it is on, its other controls leave their room to the screen.
  expect(knob("Level")).toBeNull();
  button("On").focus();
  button("On").click();
  expect(document.activeElement).toBe(button("On"));
  expect(knob("Edge number").getAttribute("aria-valuetext")).toBe("1 of 4");
  key(knob("Edge number"), "ArrowRight");
  expect(knob("Edge number").getAttribute("aria-valuetext")).toBe("2 of 4");
});

test("the focus stays on a control that is made again", async () => {
  scope.setResult(await loadFixture("rc-step"));
  button("Spectrum").focus();
  button("Spectrum").click();
  expect(document.activeElement).toBe(button("Spectrum"));
});

test("one step always stays, and the measured one can be chosen", async () => {
  scope.setResult(await loadFixture("step-sweep"));
  for (const name of ["r=500", "r=1e3", "r=2e3"]) button(name).click();
  expect(button("r=2e3").getAttribute("aria-pressed")).toBe("true");
  settle();
  expect(text()).toContain("Values are those of the step r=2e3");
  select("Measured step", "0");
  expect(button("r=500").getAttribute("aria-pressed")).toBe("true");
});

test("tables without an axis show their values, complex ones too", async () => {
  scope.setResult(await loadFixture("noise"));
  button("Integrated noise").click();
  settle();
  expect(text()).toContain("2.036 µV");
  const pole = wave("pole(1)", [-1e3], { imaginary: Float64Array.of(-2e3), unit: "" });
  const result = resultOf("pz", seconds([0]), [pole]);
  scope.setResult({ ...result, sets: result.sets.map((set) => ({ ...set, scale: null })) });
  settle();
  expect(text()).toContain("−1.000 k − 2.000 kj");
});

test("an operating point is left to the results beside the scope", async () => {
  const point = resultOf("op", seconds([0]), [wave("v(a)", [5])]);
  const sets = point.sets.map((set) => ({ ...set, scale: null }));
  scope.setResult({ ...point, sets });
  settle();
  expect(text()).toContain("Its values are under Results");
  expect(element.querySelector("table")).toBeNull();
  const both = await loadFixture("rc-step");
  scope.setResult({ ...both, sets: [...sets, ...both.sets] });
  settle();
  expect(text()).not.toContain("Operating point");
});

test("names from a netlist are text", () => {
  const name = "v(<img src=x onerror=alert(1)>)";
  scope.setResult(resultOf("tran", seconds([0, 1, 2]), [wave(name, [0, 1, 0])]));
  settle();
  expect(element.querySelector("img")).toBeNull();
  expect(text()).toContain(name);
});

async function csv(name: FixtureName | SimulationResult, view: ViewName, state: Partial<State> = {}) {
  const scene = sceneFrom(typeof name === "string" ? await loadFixture(name) : name, { ...state, view });
  return csvOf(plotOf(scene)!, scene.table).trimEnd().split("\n");
}

test("CSV files hold every point with units and steps", async () => {
  const time = await csv("step-sweep", "time");
  expect(time[0]).toBe("step,Time (s),v(in) (V),v(out) (V)");
  expect(time).toHaveLength(1 + 3 * 230);
  expect(time[1]).toMatch(/^r=500,0,0,/);
  const bode = await csv("amplifier", "bode", { table: "ac" });
  expect(bode[0]).toBe("Frequency (Hz),v(out) magnitude (dBV),v(out) phase (°)");
  const spectrum = await csv("distortion", "spectrum");
  expect(spectrum[0]).toBe("Frequency (Hz),v(b) (dBV),v(c) (dBV)");
  const nyquist = await csv("amplifier", "nyquist", { table: "ac" });
  expect(nyquist[0]).toBe("frequency (Hz),Real part for v(out) (V),v(out) (V)");
  const odd = resultOf("tran", seconds([0, 1]), [wave('v("a,b")', [NaN, 1])]);
  expect(await csv(odd, "time")).toEqual(['Time (s),"v(""a,b"") (V)"', "0,", "1,1"]);
  const image = await csv("rectifier", "spectrogram");
  expect(image[0]).toMatch(/^Time \(s\),0 Hz \(dBV\),/);
});

test("numbers are read and written", () => {
  expect(["1k", "2.5meg", "3M", "10 kHz", "-1e3", ".5u"].map(parseNumber)).toEqual([
    1e3, 2.5e6, 3e6, 1e4, -1e3, 0.5e-6,
  ]);
  expect(["", "x", "1x2", "1e"].map(parseNumber)).toEqual([null, null, null, null]);
  expect(reading(-0.001, "dB")).toBe("0.00 dB");
  expect(reading(-0.5, "V")).toBe("−500.0 mV");
  expect(reading(-0.05, "dB")).toBe("−0.05 dB");
  expect(reading(-Infinity, "dBV")).toBe("−∞");
  expect(reading(null, "V")).toBe("–");
});

test("the time of the drawing is marked where the axis shows time", async () => {
  // Nothing has a size without a layout.
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(670);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  const context = new Proxy({}, { get: () => () => ({ width: 0, addColorStop() {} }), set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as never);
  vi.stubGlobal("Path2D", class { moveTo() {} lineTo() {} });
  const result = await loadFixture("rc-step");
  scope.setResult(result);
  settle();
  const mark = element.querySelector<HTMLElement>(".scope-now")!;
  expect(mark.hidden).toBe(true);
  const placeAt = (time: number) => {
    scope.showTime(time);
    expect(mark.hidden).toBe(false);
    return Number(/translate\(([\d.]+)px/.exec(mark.style.transform)?.[1]);
  };
  const end = result.sets.find(({ name }) => name === "tran")!.scale!.real.at(-1)!;
  // 58 pixels of labels at one side and 12 at the other, or a graticule of 16 and 12.
  const [first, middle, last] = [placeAt(0), placeAt(end / 2), placeAt(end)];
  expect(middle - first).toBeCloseTo(last - middle, 0);
  expect(last).toBeCloseTo(658, 0);
  scope.showTime(2 * end);
  expect(mark.hidden).toBe(true);
  placeAt(end);
  button("Spectrum").click();
  settle();
  expect(mark.hidden).toBe(true);
  button("Time").click();
  settle();
  expect(mark.hidden).toBe(false);
  scope.showTime(null);
  expect(mark.hidden).toBe(true);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test("a load-pull has its own controls, tables and marker", async () => {
  scope.setResult(await loadFixture("load-pull-steps"));
  settle();
  expect(text()).toContain("Best places");
  expect(text()).toContain("10 of 91 points did not converge");
  expect(text()).toContain("The contours are those of the step vcc=5");
  expect(element.querySelector(".scope-channel")).toBeNull();
  select("Dashed lines", "gain");
  settle();
  expect(text()).toContain("Transducer gain, vcc=7");
  button("Marker").click();
  settle();
  const magnitude = () => knob("Magnitude").getAttribute("aria-valuetext");
  expect(knob("Angle").getAttribute("aria-valuetext")).toMatch(/°$/);
  const before = Number(magnitude());
  key(knob("Magnitude"), "ArrowUp");
  expect(Number(magnitude())).toBeCloseTo(Math.round(before * 100) / 100 + 0.01, 6);
  for (let i = 0; i < 110; i++) key(knob("Magnitude"), "ArrowUp");
  expect(magnitude()).toBe("1.000");
  settle();
  expect(text()).toContain("Reflection coefficient");
  button("Marker").click();
  expect(knob("Magnitude")).toBeNull();
  button("Curves").click();
  expect(element.querySelector(".scope-channel")).not.toBeNull();
});

test("scales that are held only grow", () => {
  const sine = (size: number) => {
    const times = Array.from({ length: 101 }, (_, index) => index / 100);
    return resultOf("tran", seconds(times), [wave("v(a)", times.map((time) => size * Math.sin(6.28 * time)))]);
  };
  const scale = () => knob("Scale per division of v(a)").getAttribute("aria-valuetext");
  scope.setResult(sine(3));
  const before = scale();
  scope.holdScales(true);
  scope.setResult(sine(0.1));
  expect(scale()).toBe(before);
  scope.setResult(sine(30));
  const large = scale();
  expect(large).not.toBe(before);
  scope.setResult(sine(3));
  expect(scale()).toBe(large);
  button("Fit").click();
  expect(scale()).toBe(before);
  scope.setResult(sine(0.1));
  expect(scale()).toBe(before);
  scope.holdScales(false);
  expect(scale()).not.toBe(before);
});
