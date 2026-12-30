import { expect, test } from "vitest";
import { loadRecording } from "../records";
import { limitsOf, OPAMPS, roundUp, TIMERS } from "./chips";

test("the width of a picture has a simple value", () => {
  expect([1, 1.01, 2.1, 5.2, 9.9].map(roundUp)).toEqual([1, 2, 5, 10, 10]);
  expect(roundUp(3.1e-5)).toBe(5e-5);
});

test("the smallest limit counts", () => {
  // Gain, slew rate, gbw, amplitude and frequency
  expect(limitsOf([2, 0.5e6, 1e6, 5, 20e3]).peak).toBeCloseTo(6.25);
  expect(limitsOf([2, 20e6, 1e6, 5, 500e3]).peak).toBeCloseTo(10 / Math.SQRT2);
  expect(limitsOf([10, 20e6, 1e6, 5, 1e3]).peak).toBe(13);
});

test.each([
  [[2, 0.5e6, 1e6, 5, 20e3], "The slew rate limits"],
  [[2, 0.5e6, 1e6, 0.02, 500e3], "The bandwidth limits"],
  [[10, 20e6, 1e6, 5, 1e3], "The supply limits"],
  // A triangle would have a peak of 250 V.
  [[50, 1e6, 10e6, 5, 1e3], "The supply limits"],
  [[2, 0.5e6, 1e6, 1, 1e3], "Nothing limits"],
])("the remark for %j", async (values, start) => {
  expect(OPAMPS[0]?.remark(values, await loadRecording("opamp-sine"))).toMatch(new RegExp(`^${start}`));
});

test("a netlist has the values of its knobs", () => {
  const [astable, oneShot] = TIMERS;
  expect(astable?.deck([4.7e3, 22e3, 10e-9, 12])).toMatch(/Ra .* 4.7k\nRb .* 22k\nCtime .* 10n\n/);
  expect(oneShot?.deck([33e3, 47e-9, 5])).toMatch(/R1 .* 33k\nCtime .* 47n\n/);
});
