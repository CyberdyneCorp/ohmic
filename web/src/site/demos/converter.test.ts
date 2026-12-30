import { expect, test } from "vitest";
import { spectrumOf } from "../../scope/dsp/spectrum";
import { loadRecording } from "../records";
import { CONVERTERS, conversions, cyclesFor, sndrOf, spreadAtMiddle, widthOf } from "./converter";

const [search, stairs, spectrum] = CONVERTERS;
const LINE = 1 / (256 * 600e-9);

test("the codes come from the messages of the bench", async () => {
  const [found, ...others] = conversions(await loadRecording("converter-search"), "RAMP");
  expect(others).toEqual([]);
  // 1 V is 310.3 steps of 3.3 V / 1024.
  expect(found?.input).toBeCloseTo(310.3, 1);
  expect(Math.abs((found?.code ?? 0) - 310)).toBeLessThanOrEqual(1);
});

test("a record has an odd number of whole cycles", () => {
  expect([0, 1, 2.2, 7, 64, 127, 500].map((cycles) => cyclesFor(cycles * LINE))).toEqual([1, 1, 3, 7, 65, 127, 127]);
});

test("the width of a code is its share of the ramp", () => {
  const samples = Array.from({ length: 39 }, (_, index) => ({ input: 0, code: index < 2 ? 1 : 2, error: 0 }));
  expect(widthOf(samples, 1)).toBeCloseTo(1);
  expect(widthOf(samples, 3)).toBe(0);
});

test("the error in the middle is that of the largest weight and all others", () => {
  // 0.2 % of 512, and a little more for the other nine weights.
  expect(spreadAtMiddle(0.002)).toBeCloseTo(1.18, 2);
});

test("the ratio of a rounded sine is that of its bits", () => {
  const codes = Float64Array.from({ length: 256 }, (_, n) => Math.floor(512 + 501.76 * Math.sin((2 * Math.PI * 7 * n) / 256)));
  expect(sndrOf(spectrumOf(codes, 1, "rectangular"), 7)).toBeGreaterThan(61);
  expect(sndrOf(spectrumOf(codes, 1, "rectangular"), 7)).toBeLessThan(63);
});

test("the netlists have the values of the knobs", () => {
  expect(search?.deck([1.2, 0.002, 7])).toMatch(/V_FROM=1.2 V_TO=1.2 SIGMA=2m SEED=7\n/);
  expect(stairs?.deck([0, 1])).toContain("V_FROM=1.61777344 V_TO=1.68222656");
  expect(spectrum?.deck([20 * LINE, 0, 1e12])).toMatch(/CYCLES=21 SIGMA=0 R_OFF=1000g\n/);
});

test("the remark names what costs the most bits", async () => {
  const result = await loadRecording("converter-spectrum");
  const remark = (values: number[]) => spectrum?.remark(values, result);
  expect(remark([7 * LINE, 0, 1e12])).toMatch(/^Only the rounding .* 7 whole cycles/);
  expect(remark([7 * LINE, 0.003, 1e12])).toMatch(/^Weights that are off/);
  expect(remark([101 * LINE, 0.003, 1e7])).toMatch(/^The open switch leaks: .* 20 µs/);
});
