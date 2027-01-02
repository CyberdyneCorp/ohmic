import { expect, test } from "vitest";
import type { SimulationEvent } from "../contracts";
import { ResultBuilder } from "./result";

const variable = (name: string) =>
  ({ name, quantity: "voltage", unit: "V", requested: false }) as const;

const loaded: SimulationEvent = {
  type: "loaded",
  title: "t",
  diagnostics: [],
  notes: [],
  runnable: true,
  analyses: [{ name: "dc" }, { name: "op" }],
  points: 2,
  signals: [],
  requested: [],
};

const point = (index: number): SimulationEvent => ({
  type: "point",
  index,
  label: `r=${index}`,
  values: [["r", index]],
  diagnostics: [{ severity: "warning", code: "W1", message: "again", hint: null, place: null }],
  error: null,
});

function rows(count: number, from = 0): SimulationEvent {
  const real = Float64Array.from({ length: count }, (_, index) => from + index);
  const columns = [real, real, real].map((values) => ({ real: values.slice(), imaginary: null }));
  return { type: "rows", table: 0, count, columns };
}

const table: SimulationEvent = {
  type: "table",
  table: 0,
  point: 0,
  analysis: 0,
  name: "dc",
  complex: false,
  hasScale: true,
  outerSweeps: 1,
  buses: [],
  variables: ["v-sweep", "sweep(v2)", "v(a)"].map(variable),
};

test("the scale and outer sweeps are apart, and old snapshots stay as they were", () => {
  const builder = new ResultBuilder(7);
  for (const event of [loaded, point(0), table, rows(200)]) builder.add(event);
  const early = builder.snapshot().sets[0];
  for (let piece = 1; piece < 10; piece += 1) builder.add(rows(200, piece * 200));
  const late = builder.snapshot().sets[0];
  expect(late?.scale?.name).toBe("v-sweep");
  expect(late?.outer.map(({ name }) => name)).toEqual(["sweep(v2)"]);
  expect(late?.waves.map(({ name }) => name)).toEqual(["v(a)"]);
  expect([early?.length, early?.waves[0]?.real.length]).toEqual([200, 200]);
  expect(late?.waves[0]?.real.every((value, row) => value === row)).toBe(true);
  expect(late?.length).toBe(2000);
});

test("progress counts points and analyses, and repeated warnings appear once", () => {
  const builder = new ResultBuilder(1);
  for (const event of [loaded, point(0), point(1)]) builder.add(event);
  builder.add({ type: "progress", point: 1, analysis: 0, fraction: 0.5, fallback: "gmin" });
  const { progress, diagnostics, points } = builder.snapshot();
  expect(progress).toEqual({ fraction: 0.625, point: 1, analysis: 0, fallback: "gmin" });
  expect(diagnostics).toHaveLength(1);
  expect(points[1]?.values).toEqual([{ name: "r", value: 1 }]);
});

test("the status follows from the events", () => {
  const invalid = new ResultBuilder(1);
  invalid.add({ ...loaded, runnable: false } as SimulationEvent);
  expect(invalid.finish().status).toBe("invalid");
  const failed = new ResultBuilder(1);
  const end = { point: 0, analysis: 0, measurements: [], fourier: [], diagnostics: [], texts: ["1 V"] };
  for (const event of [loaded, point(0)]) failed.add(event);
  failed.add({ type: "analysis-end", ...end, error: "no convergence" });
  expect(failed.finish().status).toBe("failed");
  expect(failed.finish("stopped").status).toBe("failed");
  expect(failed.snapshot().points[0]?.analyses[0]?.texts).toEqual(["1 V"]);
});
