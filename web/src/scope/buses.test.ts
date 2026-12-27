import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ScopeHandle, SimulationResult } from "../contracts";
import { piecesOf } from "./draw/digital";
import { bitTrace, type BusTrace, busTrace, type Radix, writeStates } from "./dsp/states";
import { csvOf } from "./export";
import { mountScope } from "./index";
import { bitName, parseBus } from "./model/bus";
import { bitGain, type Channel, firstChannels, withAutomaticGains } from "./model/channels";
import { tablesOf } from "./model/curves";
import { resultOf, sceneFrom, seconds, wave } from "./testing";
import { contentOf, vcdOf } from "./vcd";
import { plotOf } from "./views";
import type { LinesPlot } from "./views/plot";

const floats = (...values: number[]) => Float64Array.from(values);
const bytes = (states: string) => Uint8Array.from(states, (state) => state.charCodeAt(0));
const list = (trace: BusTrace) =>
  Array.from(trace.times, (time, index) => [time, String.fromCharCode(...trace.value(index))]);

const X = floats(0, 1, 1, 2, 2, 4);
const digital = (values: number[], openings: number[] = []) =>
  bitTrace(X, { values: floats(...values), threshold: null, openings: floats(...openings) });

// The same table and values as in the tests of `crates/ohmic-results/src/states.rs`.
test("bits change at their own times and make numbers", () => {
  const q1 = digital([0.5, 0.5, 0.5, 0.5, 1, 1], [0, 2]);
  const q0 = digital([0, 0, 1, 1, 1, 1], [3.5]);
  expect(list(busTrace([q1, q0]))).toEqual([[0, "z0"], [1, "z1"], [2, "11"], [3.5, "1z"]]);
  const at = [-1, 0, 0.9, 1, 9].map((time) => busTrace([q1, q0]).at(time));
  expect(at).toEqual([-1, 0, 0, 1, 3]);
});

test("bits on analog nodes change where they cross the threshold", () => {
  const analog = (values: number[], threshold: number) =>
    bitTrace(X, { values: floats(...values), threshold, openings: null });
  const [a1, a0] = [analog([0, 0, 0, 0, 0, 4], 2), analog([0, 4, 4, 4, 4, 4], 2)];
  expect(list(busTrace([a1, a0]))).toEqual([[0, "00"], [0.5, "01"], [3, "11"]]);
  expect(analog([0, 4, 4, 4, 4, 4], 1).times[1]).toBe(0.25);
});

// The same as in `crates/ohmic-results/src/bus.rs`.
test("numbers in every radix", () => {
  const all = (states: string) =>
    (["hexadecimal", "unsigned", "signed", "binary"] as Radix[]).map((radix) => writeStates(bytes(states), radix));
  expect(all("11111010")).toEqual(["fa", "250", "-6", "11111010"]);
  expect(all("101010")).toEqual(["2a", "42", "-22", "101010"]);
  expect(all("1000")).toEqual(["8", "8", "-8", "1000"]);
  expect(all("0000")).toEqual(["0", "0", "0", "0000"]);
  expect(all("xx1x0101")).toEqual(["X5", "X", "X", "xx1x0101"]);
  expect(all("zzzz1z01")).toEqual(["zZ", "Z", "Z", "zzzz1z01"]);
  expect(all("zzzzz")).toEqual(["zz", "z", "z", "zzzzz"]);
  expect(all(`1${"0".repeat(100)}`)[2]).toBe("-1267650600228229401496703205376");
});

test("a text names the bits of a bus", () => {
  const names = ["x1.d1", "x1.d0", "q[0]", "q[1]", "a<1>", "a<0>", "b_4", "b_3", "clk"];
  const signals = names.map((name) => wave(`v(${name})`, []));
  const bits = (text: string) => {
    const bus = parseBus(text, signals);
    return typeof bus === "string" ? bus : bus.bits.map((name) => name.slice(2, -1));
  };
  expect(bits("x1.d[1:0]")).toEqual(["x1.d1", "x1.d0"]);
  expect(parseBus("OUT[1:0]", [wave("v(Out1)", []), wave("v(Out0)", [])])).toMatchObject({ bits: ["v(Out1)", "v(Out0)"] });
  expect(bits("Q[0:1]")).toEqual(["q[0]", "q[1]"]);
  expect(bits("a[1:0]")).toEqual(["a<1>", "a<0>"]);
  expect(bits("b<4:3>")).toEqual(["b_4", "b_3"]);
  const both = parseBus(" both = clk, v(q[0]) @ 1.2", signals);
  expect(both).toMatchObject({ name: "both", range: null, threshold: 1.2, bits: ["v(clk)", "v(q[0])"] });
  if (typeof both !== "string") expect([0, 1].map((place) => bitName(both, place))).toEqual(["both[1]", "both[0]"]);
  for (const [text, part] of [
    ["d[2:0]", "no nodes “d2” to “d0”"],
    ["clk", "several bits"],
    ["a=clk,none", "no node “none”"],
    ["=clk,q[0]", "no name before"],
    ["clk,q[0]@high", "no voltage"],
    ["d[9999999999:0]", "at most 4096"],
    ["", "no node “”"],
  ] as const) {
    expect(bits(text)).toContain(part);
  }
});

test("a million changes are few pieces on the screen, and none is lost", () => {
  const times = Float64Array.from({ length: 1e6 }, (_, index) => index);
  const axis = { low: 0, high: 1e6, log: false, unit: "s", title: "", origin: 0 };
  const screen = { left: 0, right: 1000 };
  expect(piecesOf(times, 1e6, axis, screen)).toEqual([{ from: 0, to: 1000, index: null }]);
  const near = piecesOf(times, 1e6, { ...axis, low: 499_999.5, high: 500_004.5 }, screen);
  expect(near.map(({ index }) => index)).toEqual([499_999, 500_000, 500_001, 500_002, 500_003, 500_004]);
  // A long value after a burst starts where the burst ends.
  const burst = floats(0, 100, 100.1, 100.2, 100.3);
  const pieces = piecesOf(burst, 1000, { ...axis, high: 1000 }, screen);
  expect(pieces.map(({ index }) => index)).toEqual([0, null, 4]);
  expect(pieces[2]!.to).toBe(1000);
  expect(piecesOf(burst, 1000, { ...axis, low: 500, high: 600 }, screen)).toEqual([{ from: 0, to: 1000, index: 4 }]);
});

const LEVEL = { quantity: "logic", unit: "" } as const;

/** A bus of two bits that counts, with its highest bit open from 3 ns on, and a voltage. */
function counter(more: { requested?: boolean } = {}): SimulationResult {
  const time = [0, 1, 1, 2, 2, 3, 4].map((ns) => ns * 1e-9);
  const result = resultOf("tran", seconds(time), [
    wave("v(out)", [0, 1, 1, 2, 2, 3, 4], more),
    wave("v(q1)", [0, 0, 0, 0, 1, 1, 1], { ...LEVEL, openings: floats(3e-9) }),
    wave("v(q0)", [0, 0, 1, 1, 0, 0, 0], LEVEL),
    wave("v(ready)", [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 1], LEVEL),
  ]);
  result.sets[0]!.buses = [{ name: "n1.q", range: [1, 0], bits: ["v(q1)", "v(q0)"] }];
  return result;
}

test("buses of modules come up by themselves, also beside requested signals", () => {
  const names = (result: SimulationResult) => sceneFrom(result).channels.map(({ source }) => source.kind === "maths" ? "" : source.name);
  expect(names(counter())).toEqual(["v(out)", "n1.q", "v(ready)"]);
  expect(names(counter({ requested: true }))).toEqual(["v(out)", "n1.q"]);
});

test("the lanes of open buses stay above the voltages and do not touch", () => {
  const bits = Array.from({ length: 8 }, (_, bit) => `v(d${7 - bit})`);
  const levels = bits.map((name, bit) => wave(name, [bit % 2, 1, 0], LEVEL));
  const result = resultOf("tran", seconds([0, 1, 2]), [wave("v(out)", [0, 1, 2]), ...levels]);
  result.sets[0]!.buses = [{ name: "d", range: [7, 0], bits }];
  const [table] = tablesOf(result);
  const channels = firstChannels(table!).map((channel) => ({ ...channel, open: true }));
  const [out, bus] = withAutomaticGains(channels, table!) as [Channel, Channel];
  const lanes = [bus.gain, ...bits.map((_, place) => bitGain(bus, place))];
  const [low, high] = [lanes.map(({ position }) => position), lanes.map(({ position, perDivision }) => position + 1 / perDivision)];
  expect(Math.max(...high)).toBeLessThan(4);
  expect(Math.min(...low)).toBeGreaterThan(2 / out.gain.perDivision + out.gain.position);
  // High enough for a text, where a division has 30 pixels.
  expect((high[0]! - low[0]!) * 30).toBeGreaterThan(10);
  for (let lane = 1; lane < lanes.length; lane++) expect(high[lane]).toBeLessThan(low[lane - 1]!);
});

test("files have the values of a bus", () => {
  const scene = sceneFrom(counter());
  const plot = plotOf(scene) as LinesPlot;
  const rows = csvOf(plot, scene.table).trimEnd().split("\n");
  expect(rows[0]).toBe("Time (s),v(out) (V),n1.q,v(ready)");
  expect(rows.slice(1).map((row) => row.split(",")[2])).toEqual(["0", "0", "1", "1", "2", "Z", "Z"]);
  const text = vcdOf(scene.curve, contentOf(scene)).join("");
  expect(text).toBe(`$version ohmic $end
$timescale 1 fs $end
$scope module circuit $end
$var wire 1 " ready $end
$var real 64 # out $end
$upscope $end
$scope module n1 $end
$var wire 2 ! q [1:0] $end
$upscope $end
$enddefinitions $end
#0
$dumpvars
b0 !
x"
r0 #
$end
#1000000
b1 !
r1 #
#2000000
b10 !
r2 #
#3000000
bz0 !
r3 #
#4000000
1"
r4 #
`);
});

test("the rounding of a solution is no event", () => {
  const values = [2.5, 0.1, 0.1 + 4e-16, 0, 1e-16, 0.1];
  const result = resultOf("tran", seconds([0, 1, 2, 3, 4, 5]), [wave("v(n)", values, { quantity: "number", unit: "" })]);
  const scene = sceneFrom(result);
  const text = vcdOf(scene.curve, contentOf(scene)).join("");
  expect(text.match(/^r.*(?= !)/gm)).toEqual(["r2.5", "r0.1", "r0", "r0.1"]);
});

// The controls

let element: HTMLElement;
let scope: ScopeHandle;

beforeEach(() => {
  vi.useFakeTimers();
  element = document.createElement("div");
  document.body.append(element);
  scope = mountScope(element, {});
  scope.setResult(counter());
});

afterEach(() => {
  scope.destroy();
  element.remove();
  vi.useRealTimers();
});

const labelled = <Kind extends HTMLElement>(label: string) => element.querySelector<Kind>(`[aria-label="${label}"]`)!;
const tables = () => {
  vi.advanceTimersByTime(500);
  return [...element.querySelectorAll("table")].map((table) => [...table.rows].map((row) => [...row.cells].map(({ textContent }) => textContent)));
};

test("a table lists the values of a bus in its radix", () => {
  const values = () => tables().at(-1);
  expect(values()).toEqual([["From", "Value"], ["0 s", "0"], ["1.000 ns", "1"], ["2.000 ns", "2"], ["3.000 ns", "Z"]]);
  const radix = labelled<HTMLSelectElement>("Values of n1.q");
  radix.value = "binary";
  radix.dispatchEvent(new Event("change"));
  expect(values()!.slice(1).map((row) => row[1])).toEqual(["00", "01", "10", "z0"]);
});

test("cursors read buses and their bits", () => {
  const bits = labelled<HTMLButtonElement>("Bits of n1.q");
  bits.click();
  expect(bits.getAttribute("aria-pressed")).toBe("true");
  [...element.querySelectorAll("button")].find(({ textContent }) => textContent === "Cursors")!.click();
  // At 1.2 and 2.8 ns.
  const rows = tables()[0]!;
  expect(rows.slice(3)).toEqual([
    ["v(out)", "1.200 V", "2.800 V", "1.600 V"],
    ["n1.q", "1", "2", "1"],
    ["v(ready)", "x", "x", "–"],
    ["n1.q[1]", "0", "1", "1"],
    ["n1.q[0]", "1", "0", "−1"],
  ]);
});

test("a user groups signals, and mistakes are explained", () => {
  const input = [...element.querySelectorAll("label")].find(({ textContent }) => textContent!.startsWith("Bits, the"))!.querySelector("input")!;
  const enter = (text: string) => {
    input.value = text;
    input.dispatchEvent(new Event("input"));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
  };
  enter("nothing[3:0]");
  expect(input.getAttribute("aria-invalid")).toBe("true");
  expect(element.querySelector(".scope-mistake")?.textContent).toContain("no nodes");
  enter("ready=q1,q0");
  expect(element.querySelector(".scope-mistake")?.textContent).toContain("A signal is called “ready” already");
  enter("mine=ready,q0");
  expect(labelled("Values of mine")).not.toBeNull();
  expect(tables().at(-1)!.slice(1).map((row) => row[1])).toEqual(["X", "X", "X", "2"]);
});

test("a bus of voltages can be saved without any digital node", () => {
  scope.setResult(resultOf("tran", seconds([0, 1, 2]), [wave("v(d1)", [0, 5, 5]), wave("v(d0)", [5, 5, 0])]));
  const buttons = () => [...element.querySelectorAll("button")].map(({ textContent }) => textContent);
  expect(buttons()).not.toContain("VCD");
  const input = [...element.querySelectorAll("label")].find(({ textContent }) => textContent!.startsWith("Bits, the"))!.querySelector("input")!;
  input.value = "d[1:0]";
  input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
  expect(buttons()).toContain("VCD");
});

test("the threshold is in the middle of what switches", () => {
  const threshold = (...values: number[][]) => {
    const waves = values.map((bit, place) => wave(`v(d${place})`, bit));
    const [curve] = tablesOf(resultOf("tran", seconds([0, 1]), waves))[0]!.curves;
    return curve!.threshold({ kind: "bus", name: "d", range: null, bits: waves.map(({ name }) => name), threshold: null });
  };
  expect(threshold([0, 5], [5, 5])).toBe(2.5);
  // Emitter-coupled logic is never near 0 V, and noise on a level is no signal.
  expect(threshold([-1.7, -0.9])).toBeCloseTo(-1.3);
  expect(threshold([4.99, 5])).toBe(2.5);
  expect(threshold([-5, -5])).toBe(-2.5);
});

test("other views leave buses out", () => {
  [...element.querySelectorAll("button")].find(({ textContent }) => textContent === "XY")!.click();
  expect(labelled<HTMLSelectElement>("Values of n1.q").disabled).toBe(true);
  expect(() => vi.advanceTimersByTime(500)).not.toThrow();
});

test("knobs say small values without an exponent", () => {
  const values = [...element.querySelectorAll('[role="slider"]')].map((knob) => knob.getAttribute("aria-valuenow")!);
  expect(values.map(Number)).toContain(4e-10);
  expect(values.filter((value) => !/^-?\d+(\.\d+)?$/.test(value))).toEqual([]);
});

test.each([
  [9, "1 fs"],
  [9.1, "10 fs"],
  [91, "100 fs"],
])("a dump of %d s counts in %s", (stop, tick) => {
  const curve = { x: [0, stop], series: new Map() } as unknown as Parameters<typeof vcdOf>[0];
  const text = vcdOf(curve, { buses: [], nodes: [], analog: [] }).join("");
  expect(text).toContain(`$timescale ${tick} $end`);
});
