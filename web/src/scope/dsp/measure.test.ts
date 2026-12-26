import { expect, test } from "vitest";
import { crossings, cut, valueAt } from "./crossings";
import { measure, wholePeriods } from "./measure";
import { sine, unevenTimes } from "./testing";

const of = (x: Float64Array, wave: (t: number) => number) => measure({ x, y: x.map(wave) })!;

test("a sine with an offset", () => {
  const found = of(unevenTimes(20001, 1.03), (t) => 2 + sine(3, 10)(t));
  expect(found.minimum).toBeCloseTo(-1, 4);
  expect(found.maximum).toBeCloseTo(5, 4);
  expect(found.peakToPeak).toBeCloseTo(6, 4);
  expect(found.frequency).toBeCloseTo(10, 4);
  expect(found.period).toBeCloseTo(0.1, 6);
  expect(found.duty).toBeCloseTo(0.5, 4);
  // From 10 % to 90 % of a sine: 2 asin(0.8) of 2 pi.
  expect(found.rise).toBeCloseTo((0.1 * Math.asin(0.8)) / Math.PI, 5);
  expect(found.fall).toBeCloseTo((0.1 * Math.asin(0.8)) / Math.PI, 5);
  expect(found.overshoot).toBe(0);
  const whole = of(unevenTimes(20001, 1), (t) => 2 + sine(3, 10)(t));
  expect(whole.mean).toBeCloseTo(2, 4);
  expect(whole.rms).toBeCloseTo(Math.hypot(2, 3 / Math.SQRT2), 4);
});

test("a pulse given by its corners", () => {
  const x = Float64Array.of(0, 1, 1.1, 1.4, 1.5, 2, 2.1, 2.4, 2.5, 3, 3.1, 3.4, 3.5);
  const y = Float64Array.of(0, 0, 5, 5, 0, 0, 5, 5, 0, 0, 5, 5, 0);
  const found = measure({ x, y })!;
  expect(found.period).toBeCloseTo(1, 12);
  expect(found.duty).toBeCloseTo(0.4, 12);
  expect(found.rise).toBeCloseTo(0.08, 12);
  expect(found.fall).toBeCloseTo(0.08, 12);
  // Three plateaus and six edges.
  expect(found.mean).toBeCloseTo((3 * 5 * 0.4) / 3.5, 12);
  expect(found.rms).toBeCloseTo(Math.sqrt((3 * 25 * (0.3 + 0.2 / 3)) / 3.5), 12);
});

test("the rise of an RC filter and the overshoot of a resonance", () => {
  const x = unevenTimes(20001, 40);
  expect(of(x, (t) => 1 - Math.exp(-t)).rise).toBeCloseTo(Math.log(9), 2);
  const damping = 0.3;
  const w = Math.sqrt(1 - damping ** 2);
  const step = (t: number) =>
    1 - Math.exp(-damping * t) * (Math.cos(w * t) + (damping / w) * Math.sin(w * t));
  const { overshoot } = of(unevenTimes(20001, 100), step);
  expect(overshoot).toBeCloseTo(Math.exp((-Math.PI * damping) / w), 2);
});

test("a constant has levels but no frequency", () => {
  const found = of(Float64Array.of(0, 1, 2), () => 5);
  expect(found).toMatchObject({ minimum: 5, maximum: 5, mean: 5, frequency: null, rise: null });
  expect(measure({ x: Float64Array.of(1), y: Float64Array.of(1) })).toBeNull();
});

test("ringing around the level counts once", () => {
  const x = Float64Array.of(0, 1, 2, 3, 4, 5, 6);
  const y = Float64Array.of(-1, 0.05, -0.05, 0.05, 1, 0.5, -1);
  const { rising, falling } = crossings(x, y, 0, 0.1);
  expect(rising).toHaveLength(1);
  expect(falling).toHaveLength(1);
});

test("a part has interpolated ends", () => {
  const [x, y] = [Float64Array.of(0, 1, 2, 3), Float64Array.of(0, 10, 20, 0)];
  expect(cut(x, y, 0.5, 2.5)).toEqual({
    x: Float64Array.of(0.5, 1, 2, 2.5),
    y: Float64Array.of(5, 10, 20, 10),
  });
  expect(cut(x, y, 1, 2)).toEqual({ x: Float64Array.of(1, 2), y: Float64Array.of(10, 20) });
  expect(cut(x, y, 1.2, 1.4).x).toEqual(Float64Array.of(1.2, 1.4));
  expect(cut(x, y, -5, 9).x).toBe(x);
  expect(valueAt(x, y, -1)).toBeNaN();
  expect(valueAt(x, y, 3)).toBe(0);
});

test("whole periods end with the piece", () => {
  const x = unevenTimes(5001, 1.05);
  const { range, count } = wholePeriods({ x, y: x.map(sine(1, 10)) }, null)!;
  const [from, to] = range;
  expect(count).toBe(10);
  expect(to).toBe(1.05);
  expect(from).toBeCloseTo(0.05, 5);
  expect(wholePeriods({ x, y: x.map(() => 1) }, null)).toBeNull();
  expect(wholePeriods({ x, y: x.map(() => 1) }, 2)).toBeNull();
});
