import { expect, test } from "vitest";
import { loadRecording } from "../records";
import { BUCKS, currentRipple, fourDivisions, limits, loopOf, partsOf, voltageRipple } from "./buck";

const [load, period, loop] = BUCKS;
const START = load!.knobs.map(({ value }) => value);
const [LOAD, KD, DEAD, INDUCTOR, CAPACITOR] = [0, 3, 4, 5, 6];

test("the formulas have the values of the converter by hand", () => {
  const parts = partsOf(START);
  // 3.3 V · 7.25 µs / 47 µH
  expect(currentRipple(parts)).toBeCloseTo(0.509, 3);
  // 0.509 A · 20 mΩ, and 0.9 mV of the capacitor
  expect(voltageRipple(parts)).toBeCloseTo(11.11e-3, 5);
  // So much capacitance that only its resistance counts
  expect(voltageRipple(partsOf(START.with(CAPACITOR, 470e-6)))).toBeCloseTo(0.509 * 0.02, 5);
  expect(loopOf(parts).crossover / 5070).toBeCloseTo(1, 2);
  expect(loopOf(parts).margin).toBeCloseTo(68.9, 0);
});

test("a delay costs phase, and the derivative part gives it", () => {
  const { crossover, margin } = loopOf(partsOf(START));
  const late = loopOf(partsOf(START.with(DEAD, 1e-6)));
  expect(late.crossover).toBe(crossover);
  expect(margin - late.margin).toBeCloseTo(360 * crossover * 0.8e-6, 6);
  expect(loopOf(partsOf(START.with(KD, 0))).margin).toBeCloseTo(-31, 0);
});

test("the recordings agree with the formulas", async () => {
  for (const demo of BUCKS) {
    const result = await loadRecording(demo.id);
    for (const { what, expected, found } of demo.compare(result, START)) {
      // The estimate of the dip leaves out that the loop reacts before the end.
      expect(Math.abs(found / expected - 1), `${demo.id}: ${what}`).toBeLessThan(what.startsWith("Dip") ? 0.35 : 0.1);
    }
  }
});

test("the pictures begin before the step and at a pulse", async () => {
  const step = load!.picture(await loadRecording("buck-load"), START);
  expect(step.traces.map(({ name }) => name)).toEqual(["output", "inductor", "load"]);
  expect(step.x.from).toBeCloseTo(-100e-6, 9);
  expect(step.y.from).toBeLessThan(2.94);
  const { traces } = period!.picture(await loadRecording("buck-period"), START);
  const [upper] = traces;
  const first = Array.from(upper!.y).findIndex((value, index) => (upper!.x[index] ?? 0) > 0 && value > 0.5);
  expect((upper!.x[first] ?? NaN) * 1e6).toBeCloseTo(2, 1);
});

test("the axis of the current has whole divisions around all of it", () => {
  expect(fourDivisions([-0.17, 2.78], "A")).toEqual({ from: -1, to: 3, unit: "A" });
  expect(fourDivisions([-0.9, 3.05], "A")).toEqual({ from: -2, to: 6, unit: "A" });
  expect(fourDivisions([0.2, 1.9], "A")).toEqual({ from: 0, to: 2, unit: "A" });
});

test("limits look between two times only", () => {
  const time = Float64Array.of(0, 1, 2, 3);
  expect(limits(time, Float64Array.of(9, 1, 2, -9), 1, 2)).toEqual([1, 2]);
});

test("the remark says what is wrong, and what to turn", async () => {
  const result = await loadRecording("buck-load");
  const remark = (values: number[]) => load!.remark(values, result);
  expect(remark(START)).toMatch(/^The output goes from 2\.9\d V to 3\.6\d V\. The loop comes to rest/);
  expect(remark(START.with(KD, 0))).toMatch(/below zero.* More KD .* The output goes/);
  expect(remark(START.with(KD, 0.25))).toMatch(/^Little phase margin/);
  expect(remark(START.with(DEAD, 0))).toMatch(/^No dead time/);
  // The margin falls with KD here: it is -11 degrees with 1.5, and 14 degrees with 1.
  const fast = START.with(DEAD, 1e-6).with(INDUCTOR, 22e-6).with(CAPACITOR, 47e-6);
  expect(loopOf(partsOf(fast.with(KD, 1))).margin).toBeGreaterThan(loopOf(partsOf(fast.with(KD, 1.5))).margin);
  expect(remark(fast.with(KD, 1.5))).toMatch(/^KD is so large.* Less KD calms it\. The output goes/);
  expect(loop!.remark(START, result)).toMatch(/^Averaged/);
});

test("the netlist has the values of the knobs", () => {
  const deck = load!.deck(START.with(LOAD, 3).with(DEAD, 0));
  expect(deck).toMatch(/pulse\(0\.5 3 1\.5m /);
  expect(deck).toMatch(/t_dead=0\n/);
  expect(deck).toMatch(/t_delay=2\.75u/);
  expect(loop!.deck(START)).not.toMatch(/buck_fast/);
});
