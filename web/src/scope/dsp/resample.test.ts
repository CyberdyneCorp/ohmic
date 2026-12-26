import { expect, test } from "vitest";
import { qualityOf } from "./quality";
import { resample, resamplingError } from "./resample";
import { spectrumOf } from "./spectrum";
import { evenly, rms, sine, unevenTimes } from "./testing";

/** The RMS of what resampling gets wrong. */
function miss(x: Float64Array, of: (t: number) => number, [from, to] = [0, 10]): number {
  const size = 8192;
  const samples = resample(x, x.map(of), from, to, size);
  const exact = evenly(size, (to - from) / size, (t) => of(from + t));
  return rms(exact.map((value, i) => samples[i]! - value));
}

test.each([20, 50, 200])("a sine with %d points in a period stays within the stated error", (n) => {
  const x = Float64Array.from({ length: 10 * n + 1 }, (_, i) => i / n);
  // Without the first and the last interval.
  const samples = resample(x, x.map(sine(1, 1)), 1, 9, 8192);
  const exact = evenly(8192, 8 / 8192, sine(1, 1));
  const worst = samples.reduce((most, v, i) => Math.max(most, Math.abs(v - exact[i]!)), 0);
  expect(worst).toBeLessThan(36.5 / n ** 4);
});

test("uneven steps are measured no worse than the estimate says", () => {
  for (const count of [300, 1000, 5000]) {
    const x = unevenTimes(count, 10);
    const signal = (t: number) => sine(1, 1)(t) + sine(0.2, 3)(t);
    const estimate = resamplingError(x, x.map(signal), 0, 10);
    const error = miss(x, signal);
    expect(error).toBeLessThan(estimate);
    expect(estimate).toBeLessThan(20 * error);
  }
});

test("more points help with the fourth power", () => {
  const inside: [number, number] = [1, 9];
  const [few, many] = [1001, 2001].map((n) => miss(unevenTimes(n, 10), sine(1, 1), inside));
  const ratio = few! / many!;
  expect(ratio).toBeGreaterThan(10);
});

test("steep edges between long steps do not ring", () => {
  // A pulse with 1 ns edges, given only by its corners and a few other points.
  const x = Float64Array.of(0, 5e-6, 1e-5, 1e-5 + 1e-9, 2e-5, 2e-5 + 1e-9, 3e-5, 4e-5);
  const y = Float64Array.of(0, 0, 0, 1, 1, 0, 0, 0);
  const samples = resample(x, y, 0, 4e-5, 65536);
  expect(samples.every((value) => value >= -1e-12 && value <= 1 + 1e-12)).toBe(true);
});

test("outside the points, the ends go on; one point is a constant", () => {
  const line = resample(Float64Array.of(1, 2), Float64Array.of(3, 4), 0, 4, 8);
  expect([...line]).toEqual([3, 3, 3, 3.5, 4, 4, 4, 4]);
  expect([...resample(Float64Array.of(1), Float64Array.of(3), 0, 4, 2)]).toEqual([3, 3]);
});

test("a distortion of 0.1 % survives uneven steps", () => {
  const x = unevenTimes(4000, 0.01);
  const y = x.map((t) => sine(1, 1000)(t) + sine(1e-3, 2000)(t));
  const samples = resample(x, y, 0, 0.01, 2 ** 14);
  const spectrum = spectrumOf(samples, 0.01 / 2 ** 14, "blackman-harris");
  const { quality } = qualityOf(spectrum, { harmonics: 10 });
  expect(quality!.thd).toBeCloseTo(1e-3, 6);
});
