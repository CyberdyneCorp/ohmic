import { describe, expect, test } from "vitest";
import type { TerminalCurrents, WaveformSet } from "../../contracts";
import { type FlowColours, rampOf, voltColour } from "./colours";
import { Row, speedOf } from "./motion";
import { ratesAround, roundRate, usualRate } from "./rates";
import { Recording } from "./recording";
import type { Track } from "./tracks";

/** A square of 4 by 4 steps. */
const square: Track = {
  path: [
    { x: 0, y: 0 },
    { x: 4, y: 0 },
    { x: 4, y: 4 },
    { x: 0, y: 4 },
    { x: 0, y: 0 },
  ],
  length: 16,
  isClosed: true,
  gaps: [],
  weights: new Map(),
};
const open: Track = { ...square, isClosed: false };

type Dot = [x: number, y: number, size: number];
const dots = (row: Row): Dot[] => {
  const found: Dot[] = [];
  row.place((x, y, size) => found.push([x, y, size]));
  return found;
};
/** How far along the square a place is. */
const along = ([x, y]: Dot): number => (y === 0 ? x : x === 4 ? 4 + y : y === 4 ? 12 - x : 16 - y);

describe("charges", () => {
  test("keep the same distance along the track, also round corners", () => {
    const row = new Row(square);
    for (let frame = 0; frame < 100; frame++) {
      row.move(0.137);
      const places = dots(row).map(along).sort((a, b) => a - b);
      expect(places).toHaveLength(row.count);
      const gaps = places.map((place, at) => (places[(at + 1) % places.length]! - place + 16) % 16);
      for (const gap of gaps) expect(gap).toBeCloseTo(row.spacing, 6);
    }
  });

  test("never jump, whatever the speed does", () => {
    const row = new Row(square);
    let before = dots(row).map(along);
    for (const by of [0.3, -0.5, 0, 0.9, -0.9, 0.01, 0.6]) {
      row.move(by);
      const now = dots(row).map(along);
      for (const place of now) {
        const nearest = Math.min(...before.map((one) => Math.abs(((place - one + 24) % 16) - 8)));
        expect(nearest).toBeLessThanOrEqual(Math.abs(by) + 1e-9);
      }
      before = now;
    }
  });

  test("grow from nothing and shrink to nothing at ends and gaps", () => {
    const row = new Row({ ...open, gaps: [[5, 5.5]] });
    let last = new Map<number, number>();
    for (let frame = 0; frame < 400; frame++) {
      row.move(0.02);
      const now = new Map(dots(row).map((dot) => [along(dot), dot[2]]));
      for (const [place, size] of now) {
        expect(place > 5 && place < 5.5).toBe(false);
        const [near] = [...last].filter(([one]) => Math.abs(place - one - 0.02) < 1e-6);
        if (frame === 0) continue;
        // In one frame the size changes a little only.
        expect(Math.abs(size - (near?.[1] ?? 0))).toBeLessThan(0.05);
      }
      last = now;
    }
  });
});

describe("speed", () => {
  test("a base current still creeps beside the current of a supply", () => {
    const [base, supply] = [speedOf(1e-6, 1, 0.2), speedOf(1, 1, 0.2)];
    expect(base).toBeGreaterThan(0.2);
    expect(supply / base).toBeGreaterThan(10);
    expect(speedOf(-1, 1, 0.2)).toBe(-supply);
  });

  test("grows with the current and stays below what an eye can follow", () => {
    for (const power of [0.2, 0.5, 1]) {
      const speeds = [0, 1e-9, 1e-7, 1e-5, 1e-3, 0.1, 1].map((share) => speedOf(share, 1, power));
      expect([...speeds].sort((a, b) => a - b)).toEqual(speeds);
      // Less than half of a spacing in a frame, or they would seem to go back.
      expect(speedOf(1e9, 1, power) / 60).toBeLessThan(0.5);
    }
    expect(speedOf(0.25, 1, 1)).toBeCloseTo(speedOf(1, 1, 1) / 4);
    expect(speedOf(1, 0, 0.2)).toBe(0);
  });
});

describe("rates", () => {
  test("are round, and slower for many cycles", () => {
    expect(roundRate(0.00017)).toBe(0.0002);
    expect(roundRate(8e-4)).toBe(1e-3);
    expect(usualRate(10e-3, 0)).toBe(1e-3);
    expect(usualRate(10e-3, 10)).toBe(5e-4);
    expect(usualRate(10e-3, 1e6)).toBe(1e-4);
  });

  test("go in both directions from the usual one", () => {
    for (const usual of [1e-3, 2e-6, 0.5]) {
      const rates = ratesAround(usual);
      expect(rates).toContain(usual);
      expect(rates[0]).toBeLessThan(usual / 100);
      expect(rates.at(-1)).toBeGreaterThan(usual);
    }
  });
});

describe("a recording", () => {
  const wave = (name: string, unit: string, real: number[]) => ({
    ...{ name, unit, quantity: "other" as const, imaginary: null, requested: false },
    real: Float64Array.from(real),
  });
  const set: WaveformSet = {
    ...{ id: 0, point: 0, analysis: 0, name: "tran", outer: [], length: 4, complete: true },
    scale: wave("time", "s", [0, 1, 1.5, 4]),
    waves: [wave("v(a)", "V", [0, 10, 10, 20]), wave("i(v1)", "A", [0, 1, 1, 0])],
  };
  // Fewer times than rows, as in a long analysis.
  const from: TerminalCurrents = {
    table: 0,
    terminals: [
      { element: "r1", index: 0 },
      { element: "r1", index: 1 },
    ],
    times: Float64Array.from([0, 1, 4]),
    values: Float32Array.from([0, 0, 2, -2, 5, -5]),
  };
  const recording = new Recording(from, set, { pins: [[["r1", 0]], [["r1", 0], ["r1", 1]], [["x", 0]]], nodes: ["0", "a"] });

  test("follows straight lines between steps of any length", () => {
    recording.read(0.5);
    expect([...recording.currents]).toEqual([1, 0, 0]);
    expect([...recording.voltages]).toEqual([0, 5]);
    recording.read(2.5);
    expect(recording.currents[0]).toBeCloseTo(3.5);
    expect(recording.voltages[1]).toBeCloseTo(14);
    expect(recording.valueOf("v(a)")?.value).toBeCloseTo(14);
    expect(recording.valueOf("v(b)")).toBeNull();
    recording.read(99);
    expect(recording.currents[0]).toBe(5);
    recording.read(-1);
    expect(recording.currents[0]).toBe(0);
  });

  test("short peaks change neither the scale of currents nor that of voltages", () => {
    const times = [0, 1, 1.0001, 1.0002, 2];
    const spiky = new Recording(
      { ...from, times: Float64Array.from(times), values: Float32Array.from([1, 0, 1, 0, 1000, 0, 1, 0, 1, 0]) },
      { ...set, length: 5, scale: wave("time", "s", times), waves: [wave("v(a)", "V", [5, 5, 500, 5, 5])] },
      { pins: [[["r1", 0]]], nodes: ["a"] },
    );
    expect(spiky.reference).toBeLessThan(10);
    expect(spiky.volts).toEqual([0, 5]);
  });

  test("counts the swings of the largest current", () => {
    const count = 400;
    const times = Float64Array.from({ length: count }, (_, at) => at / count);
    const values = Float32Array.from(times, (time) => Math.sin(2 * Math.PI * 7 * time));
    const swing = new Recording(
      { table: 0, terminals: [{ element: "r1", index: 0 }], times, values },
      set,
      { pins: [[["r1", 0]]], nodes: [] },
    );
    expect(swing.cycles).toBeGreaterThanOrEqual(6);
    expect(swing.cycles).toBeLessThanOrEqual(7);
  });
});

test("colours go from one side of ground to the other", () => {
  const colours: FlowColours = {
    below: [0, 0, 200],
    zero: [100, 100, 100],
    above: [200, 80, 0],
    charge: "",
    edge: "",
  };
  expect(voltColour(colours, 0, 5)).toBe("rgb(100 100 100)");
  expect(voltColour(colours, 5, 5)).toBe("rgb(200 80 0)");
  expect(voltColour(colours, -5, 5)).toBe("rgb(0 0 200)");
  expect(voltColour(colours, 1, 0)).toBe("rgb(100 100 100)");
  const ramp = rampOf(colours, [-5, 5]);
  expect([ramp[0], ramp[8], ramp[16]]).toEqual(["rgb(0 0 200)", "rgb(100 100 100)", "rgb(200 80 0)"]);
});
