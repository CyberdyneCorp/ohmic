import { describe, expect, test } from "vitest";
import type { TerminalCurrents, WaveformSet } from "../../contracts";
import { type FlowColours, rampOf, voltColour } from "./colours";
import { ratesAround, roundRate, usualRate } from "./rates";
import { Recording } from "./recording";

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

  test("knows whether the currents into some pins cancel", () => {
    expect(recording.isBalanced([1])).toBe(true);
    expect(recording.isBalanced([])).toBe(true);
    expect(recording.isBalanced([0])).toBe(false);
  });

  test("takes voltages near ground for ground", () => {
    const waves = [wave("v(a)", "V", [0, 5, 5, 5]), wave("v(b)", "V", [-7e-8, 0, 0, 0])];
    const { volts } = new Recording(from, { ...set, waves }, { pins: [], nodes: ["a", "b"] });
    expect(volts).toEqual([0, 5]);
  });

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
