import { describe, expect, test } from "vitest";
import { realTransform, transform } from "./fft";
import { qualityOf } from "./quality";
import { spectrogramOf } from "./spectrogram";
import { bandPower, densities, lineAt, peaksOf, spectrumOf } from "./spectrum";
import { evenly, noise, rms, sine } from "./testing";
import { coherentGain, lineShape, noiseBandwidth, windowSamples, type WindowName } from "./windows";

const WINDOWS: WindowName[] = ["rectangular", "hann", "hamming", "blackman-harris", "flat-top"];
const SIZE = 4096;
/** One second of samples, so that bins are 1 Hz apart. */
const STEP = 1 / SIZE;
const dB = (ratio: number) => 20 * Math.log10(ratio);

test("the transform equals the sum that defines it", () => {
  for (const size of [2, 4, 16, 64]) {
    const samples = noise(size, 1, size);
    const { real, imaginary } = realTransform(samples);
    for (let k = 0; k <= size / 2; k++) {
      let [re, im] = [0, 0];
      samples.forEach((value, n) => {
        re += value * Math.cos((2 * Math.PI * k * n) / size);
        im -= value * Math.sin((2 * Math.PI * k * n) / size);
      });
      expect(real[k]).toBeCloseTo(re, 10);
      expect(imaginary[k]).toBeCloseTo(im, 10);
    }
  }
});

test("only powers of two can be transformed", () => {
  expect(() => transform({ real: new Float64Array(6), imaginary: new Float64Array(6) })).toThrow();
});

describe.each(WINDOWS)("%s window", (window) => {
  test("its gain, noise bandwidth and line shape are those of its samples", () => {
    const samples = windowSamples(window, 1024);
    const sum = samples.reduce((total, w) => total + w, 0);
    const squares = samples.reduce((total, w) => total + w * w, 0);
    expect(sum / 1024).toBeCloseTo(coherentGain(window), 12);
    expect((1024 * squares) / sum ** 2).toBeCloseTo(noiseBandwidth(window), 12);
    let [re, im] = [0, 0];
    samples.forEach((w, n) => {
      re += w * Math.cos((2 * Math.PI * 0.3 * n) / 1024);
      im += w * Math.sin((2 * Math.PI * 0.3 * n) / 1024);
    });
    expect(Math.hypot(re, im) / sum).toBeCloseTo(lineShape(window, 0.3), 5);
  });

  test("a sine on a bin has its RMS value", () => {
    const spectrum = spectrumOf(evenly(SIZE, STEP, sine(3, 100, 0.4)), STEP, window);
    expect(Math.sqrt(spectrum.power[100]!)).toBeCloseTo(3 / Math.SQRT2, 9);
    const line = lineAt(spectrum, 100);
    expect(line.frequency).toBeCloseTo(100, 6);
    expect(line.level).toBeCloseTo(3 / Math.SQRT2, 9);
  });

  test.each([100.1, 100.25, 100.5, 100.8])("a sine at %f bins is found exactly", (frequency) => {
    const spectrum = spectrumOf(evenly(SIZE, STEP, sine(1, frequency, 1)), STEP, window);
    const [line] = peaksOf(spectrum, 1);
    // The image at the negative frequency reaches this far.
    const digits = { rectangular: 1.8, hamming: 3, "flat-top": 3 }[window as string] ?? 4;
    expect(line!.frequency).toBeCloseTo(frequency, digits);
    expect(line!.level).toBeCloseTo(Math.SQRT1_2, digits);
  });

  test("white noise has its density, whatever the window", () => {
    const samples = noise(2 ** 18, 0.5);
    const step = 1e-6;
    const spectrum = spectrumOf(samples, step, window, 64);
    const density = densities(spectrum);
    const mean = density.slice(5, -5).reduce((sum, d) => sum + d, 0) / (density.length - 10);
    // All of the noise lies below half the sampling rate.
    const exact = rms(samples) ** 2 / (0.5 / step);
    expect(mean / exact).toBeCloseTo(1, 1.7);
  });
});

test("Parseval: the bins of a rectangular window hold the whole mean square", () => {
  const samples = noise(1024, 1).map((value) => value + 0.7);
  const { power } = spectrumOf(samples, 1, "rectangular");
  expect(power.reduce((sum, value) => sum + value, 0)).toBeCloseTo(rms(samples) ** 2, 10);
});

test.each(WINDOWS)("Parseval: with a %s window, a sine keeps its mean square", (window) => {
  const spectrum = spectrumOf(evenly(SIZE, STEP, sine(2, 500)), STEP, window);
  expect(bandPower(spectrum, 1, SIZE / 2)).toBeCloseTo(2, 9);
});

test("the mean is bin zero and does not leak", () => {
  const { power } = spectrumOf(evenly(SIZE, STEP, () => 5), STEP, "hann");
  expect(power[0]).toBeCloseTo(25, 10);
  expect(power[1]).toBeLessThan(1e-25);
});

test("two tones that differ by 100 dB are both right", () => {
  const signal = (t: number) => sine(1, 400.3)(t) + sine(1e-5, 700.6)(t);
  const spectrum = spectrumOf(evenly(SIZE, STEP, signal), STEP, "blackman-harris");
  const weak = lineAt(spectrum, 701);
  expect(weak.frequency).toBeCloseTo(700.6, 1);
  expect(dB(weak.level * Math.SQRT2)).toBeCloseTo(-100, 1);
  expect(peaksOf(spectrum, 5).map(({ bin }) => bin)).toEqual([400, 701]);
});

test("averages keep the level of a sine and smooth noise", () => {
  const samples = evenly(2 ** 16, STEP, sine(1, 256)).map((v, i) => v + quiet[i]!);
  const once = spectrumOf(samples, STEP, "hann", 1);
  const often = spectrumOf(samples, STEP, "hann", 16);
  expect(often.averages).toBe(31);
  expect(Math.sqrt(often.power[Math.round(256 / often.binWidth)]!)).toBeCloseTo(Math.SQRT1_2, 3);
  const spread = (values: Float64Array) => {
    const some = values.slice(300, 900);
    const mean = some.reduce((sum, v) => sum + v, 0) / some.length;
    return rms(some.map((v) => v - mean)) / mean;
  };
  expect(spread(densities(once))).toBeGreaterThan(3 * spread(densities(often)));
});
const quiet = noise(2 ** 16, 0.01);

describe("quality", () => {
  const harmonic = (levels: number[]) => (t: number) =>
    levels.reduce((sum, level, index) => sum + sine(level, 50 * (index + 1), index)(t), 0.3);

  test.each(WINDOWS)("a known distortion is measured with a %s window", (window) => {
    const spectrum = spectrumOf(evenly(SIZE, STEP, harmonic([1, 0.03, 0.04])), STEP, window);
    const { quality } = qualityOf(spectrum, { harmonics: 10 });
    expect(quality!.thd).toBeCloseTo(0.05, 9);
    expect(quality!.thdNoise).toBeCloseTo(0.05, 9);
    expect(quality!.sinad).toBeCloseTo(-dB(0.05), 6);
    expect(quality!.sfdr).toBeCloseTo(-dB(0.04), 6);
    expect(quality!.harmonics[1]!.level).toBeCloseTo(0.04 / Math.SQRT2, 9);
    expect(quality!.harmonics).toHaveLength(9);
    expect(quality!.snr).toBeGreaterThan(200);
  });

  test("noise counts in SNR, SINAD and THD+N but not in SFDR", () => {
    const hiss = noise(2 ** 16, 1e-3);
    const samples = evenly(2 ** 16, 1, sine(Math.SQRT2, 1001 / 2 ** 16)).map((v, i) => v + hiss[i]!);
    const { quality } = qualityOf(spectrumOf(samples, 1, "blackman-harris"), { harmonics: 5 });
    expect(quality!.snr).toBeCloseTo(60, 0.5);
    expect(quality!.sinad).toBeCloseTo(60, 0.5);
    expect(quality!.thdNoise).toBeCloseTo(1e-3, 4);
    expect(quality!.sfdr).toBeGreaterThan(80);
  });

  test("a square wave has the odd harmonics 1 / n", () => {
    // Samples between the edges; 2^14 of them in each of 4 periods.
    const samples = evenly(2 ** 16, 2 ** -14, (t) => ((t + 2 ** -15) % 1 < 0.5 ? 1 : -1));
    const spectrum = spectrumOf(samples, 2 ** -14, "rectangular");
    for (const order of [1, 3, 5, 21]) {
      const level = Math.sqrt(2 * spectrum.power[4 * order]!);
      expect(level / (4 / (Math.PI * order))).toBeCloseTo(1, 5);
    }
    expect(spectrum.power[8]).toBeLessThan(1e-20);
    const { quality } = qualityOf(spectrum, { harmonics: 7 });
    expect(quality!.thd).toBeCloseTo(Math.hypot(1 / 3, 1 / 5, 1 / 7), 5);
  });

  test("a chosen fundamental may be lower than the highest line", () => {
    const spectrum = spectrumOf(evenly(SIZE, STEP, harmonic([0.1, 1])), STEP, "hann");
    expect(qualityOf(spectrum, { harmonics: 5 }).quality!.fundamental.bin).toBe(100);
    const chosen = qualityOf(spectrum, { harmonics: 5, fundamental: 50 });
    expect(chosen.quality!.fundamental.bin).toBe(50);
    expect(chosen.quality!.thd).toBeCloseTo(10, 6);
  });

  test("too few periods and silence are problems, not numbers", () => {
    const few = spectrumOf(evenly(SIZE, STEP, sine(1, 3)), STEP, "blackman-harris");
    expect(qualityOf(few, { harmonics: 5 }).problem).toContain("8 periods");
    const silent = spectrumOf(new Float64Array(64), 1, "hann");
    expect(qualityOf(silent, { harmonics: 5 }).problem).toContain("no line");
  });
});

test("a spectrogram follows a tone that changes", () => {
  const samples = evenly(8192, 1 / 8192, (t) => sine(1, t < 0.5 ? 512 : 2048)(t));
  const { times, bins, binWidth, levels, highest } = spectrogramOf(samples, 1 / 8192, {
    window: "hann",
    size: 256,
    columns: 64,
  });
  expect(times).toHaveLength(64);
  const peak = (column: number) => {
    const part = levels.subarray(column * bins, (column + 1) * bins);
    return part.indexOf(Math.max(...part)) * binWidth;
  };
  expect([peak(0), peak(20), peak(50), peak(63)]).toEqual([512, 512, 2048, 2048]);
  expect(highest).toBeCloseTo(-3.0103, 2);
});
