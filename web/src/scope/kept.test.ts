import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ScopeHandle, SimulationResult, Waveform } from "../contracts";
import { csvOf } from "./export";
import { mountScope } from "./index";
import { firstChannels } from "./model/channels";
import { type Kept, keptOf } from "./model/kept";
import { sceneOf, type Scene } from "./model/scene";
import { firstState, type State, type ViewName } from "./model/state";
import { tablesOf } from "./model/curves";
import { hertz, resultOf, seconds, wave } from "./testing";
import { resultsOf } from "./ui/results";
import type { LinesPlot, Plot, Trace } from "./views/plot";
import { plotOf } from "./views";

/** A sine of 1 kHz with its own number of points and length. */
function sine(size: number, points: number, periods: number): SimulationResult {
  const times = Array.from({ length: points + 1 }, (_, index) => (index / points) * periods * 1e-3);
  return resultOf("tran", seconds(times), [wave("v(out)", times.map((time) => size * Math.sin(2000 * Math.PI * time)))]);
}

/** A low-pass filter with its corner at `corner`. */
function response(corner: number): SimulationResult {
  const frequencies = Array.from({ length: 61 }, (_, index) => 10 * 10 ** (index / 15));
  const parts = frequencies.map((f) => ({ re: 1 / (1 + (f / corner) ** 2), im: -(f / corner) / (1 + (f / corner) ** 2) }));
  const imaginary = Float64Array.from(parts, ({ im }) => im);
  return resultOf("ac", hertz(frequencies), [wave("v(out)", parts.map(({ re }) => re), { imaginary })]);
}

const keep = (result: SimulationResult, name = "before"): Kept | null => keptOf(result, name, firstChannels);
function compared(now: SimulationResult, before: SimulationResult, view: ViewName, state: Partial<State> = {}): Scene {
  const scene = sceneOf({ ...firstState(), ...state }, tablesOf(now)[0]!, view, false, { kept: keep(before) });
  return scene!;
}
const lines = (plot: Plot | null): LinesPlot => {
  if (plot?.kind !== "lines") throw new Error("no lines");
  return plot;
};
const tracesOf = (plot: LinesPlot): Trace[] => plot.panes.flatMap(({ traces }) => traces);
const cursorRows = (scene: Scene): string[][] =>
  [...(resultsOf(scene, plotOf(scene)).tables[0]?.querySelectorAll("tbody tr") ?? [])].map((row) =>
    [...row.children].map(({ textContent }) => textContent ?? ""),
  );

test("a kept run of another length lies behind, and the axis shows both", () => {
  const scene = compared(sine(1, 200, 2), sine(4, 77, 5), "time", { cursors: { time: [0.25e-3, 4.25e-3] } });
  const plot = lines(plotOf(scene));
  expect(plot.full).toEqual([0, 5e-3]);
  expect(tracesOf(plot).map(({ kept, strong }) => [kept, strong])).toEqual([["before", false], [undefined, true]]);
  // The scale has room for the larger one.
  expect(scene.channels[0]?.gain.perDivision).toBeGreaterThanOrEqual(1);
  const [, , now, before, difference] = cursorRows(scene);
  expect(now).toEqual(["v(out)", "1.000 V", "–", "–"]);
  expect(before?.[0]).toBe("v(out), before");
  expect(before?.[1]).toMatch(/^3\.9\d+ V|^4\.000 V/);
  expect(difference?.[0]).toBe("v(out), difference");
  expect(difference?.[1]).toMatch(/^−(2\.9|3\.0)/);
});

test("spectra and responses are compared", () => {
  const spectrum = lines(plotOf(compared(sine(1, 400, 5), sine(0.1, 300, 3), "spectrum")));
  const tops = tracesOf(spectrum).map(({ y }) => Math.max(...y));
  expect(tops[1]! - tops[0]!).toBeCloseTo(20, 0);
  const scene = compared(response(1000), response(100), "bode", { cursors: { bode: [100, 1000] } });
  const rows = cursorRows(scene).filter(([name]) => name?.includes("magnitude"));
  expect(rows.map(([name]) => name)).toEqual(["v(out) magnitude", "v(out) magnitude, before", "v(out) magnitude, difference"]);
  expect(rows[1]?.[1]).toBe("−3.01 dBV");
  expect(rows[2]?.[1]).toBe("2.97 dB");
});

test("only the mirror of the present run is drawn in a Nyquist plot", () => {
  const plot = plotOf(compared(response(1000), response(100), "nyquist"));
  if (plot?.kind !== "plane") throw new Error("no plane");
  expect(plot.traces.filter(({ kept }) => kept !== undefined)).toHaveLength(1);
});

test("a file has the kept run after the present one", () => {
  const scene = compared(sine(1, 4, 1), sine(2, 2, 1), "time");
  const text = csvOf(plotOf(scene)!, scene.table).trim().split("\n");
  expect(text[0]).toBe("step,Time (s),v(out) (V)");
  expect(text.map((line) => line.split(",")[0])).toEqual(["step", "now", "now", "now", "now", "now", "before", "before", "before"]);
});

test("the memory for kept curves has a bound", () => {
  const quiet = (name: string): Waveform => wave(name, new Float64Array(101));
  const { sets, ...rest } = sine(1, 100, 1);
  const result = { ...rest, sets: sets.map((set) => ({ ...set, waves: [...set.waves, quiet("v(a)"), quiet("v(b)")] })) };
  const count = (most: number) => {
    const kept = keptOf(result, "x", firstChannels, most);
    return kept && [kept.isPart, kept.tables[0]?.signals.length];
  };
  expect(count(404)).toEqual([false, 3]);
  expect(count(403)).toEqual([true, 1]);
  expect(count(201)).toBeNull();
});

let element: HTMLElement;
let scope: ScopeHandle;

beforeEach(() => {
  vi.useFakeTimers();
  element = document.createElement("div");
  document.body.append(element);
  scope = mountScope(element, {});
});

afterEach(() => {
  scope.destroy();
  element.remove();
  vi.useRealTimers();
});

const press = (name: string) =>
  [...element.querySelectorAll("button")].find(({ textContent }) => textContent === name)?.click();
const kept = () => element.querySelector<HTMLElement>(".scope-kept") as HTMLElement;
const text = () => {
  vi.advanceTimersByTime(500);
  return element.textContent ?? "";
};

test("curves are kept, renamed and dropped", () => {
  scope.setResult(sine(1, 100, 2), "R1 1k");
  expect(kept().hidden).toBe(true);
  press("Keep");
  press("Cursors");
  scope.setResult(sine(2, 150, 2), "R1 2k");
  const field = kept().querySelector("input")!;
  expect(field.value).toBe("R1 1k");
  expect(text()).toContain("v(out), R1 1k");
  field.value = "Light load";
  field.dispatchEvent(new Event("input"));
  expect(text()).toContain("v(out), Light load");
  press("Drop");
  expect(kept().hidden).toBe(true);
  expect(document.activeElement?.textContent).toBe("Keep");
  expect(text()).not.toContain("Light load");
  // Another circuit has nothing to be compared with.
  press("Keep");
  scope.setResult(null);
  scope.setResult(sine(1, 100, 2));
  expect(kept().hidden).toBe(true);
});

test("a run that is under way is not kept", () => {
  scope.setResult({ ...sine(1, 100, 2), status: "running" });
  press("Keep");
  expect(kept().hidden).toBe(true);
  expect(text()).toContain("Wait for the end");
});
