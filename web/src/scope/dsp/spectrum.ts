/** Spectra with levels that are right for sines and for noise. */

import { realTransform } from "./fft";
import { coherentGain, lineShape, noiseBandwidth, windowSamples, type WindowName } from "./windows";

export interface Spectrum {
  window: WindowName;
  /** Hertz from one bin to the next. */
  binWidth: number;
  /**
   * What each bin holds, as the mean square of a sine on that bin. Its root is
   * an RMS value. Bin 0 holds the square of the mean value.
   */
  power: Float64Array;
  /** Spectra that were averaged, from pieces that overlap by half. */
  averages: number;
}

/**
 * The spectrum of equally spaced samples. The mean, weighted by the
 * window, is taken away first, so that it does not leak into the bins beside zero.
 * `samples.length` is a power of two, and so is `segments`: the number of
 * pieces side by side, between which others are added that overlap by half.
 */
export function spectrumOf(
  samples: Float64Array,
  step: number,
  window: WindowName,
  segments = 1,
): Spectrum {
  const size = samples.length / segments;
  const weights = windowSamples(window, size);
  const total = size * coherentGain(window);
  const power = new Float64Array(size / 2 + 1);
  const averages = 2 * segments - 1;
  const piece = new Float64Array(size);
  for (let n = 0; n < averages; n++) {
    const start = (n * size) / 2;
    let mean = 0;
    for (let i = 0; i < size; i++) mean += samples[start + i]! * weights[i]!;
    mean /= total;
    for (let i = 0; i < size; i++) piece[i] = (samples[start + i]! - mean) * weights[i]!;
    const { real, imaginary } = realTransform(piece);
    const before = power[0]!;
    for (let k = 0; k < power.length; k++) power[k]! += real[k]! ** 2 + imaginary[k]! ** 2;
    power[0] = before + (mean * total) ** 2;
  }
  const scale = 1 / (averages * total ** 2);
  // Every bin but the outer two stands for a positive and a negative frequency.
  for (let k = 0; k < power.length; k++) power[k]! *= k === 0 || k === size / 2 ? scale : 2 * scale;
  return { window, binWidth: 1 / (size * step), power, averages };
}

/** The mean square of what lies between two bins, both included, noise or lines. */
export function bandPower({ power, window }: Spectrum, first: number, last: number): number {
  let sum = 0;
  for (let k = Math.max(first, 1); k <= Math.min(last, power.length - 1); k++) sum += power[k]!;
  return sum / noiseBandwidth(window);
}

/** Mean square per hertz, by bin. */
export function densities({ power, window, binWidth }: Spectrum): Float64Array {
  const width = noiseBandwidth(window) * binWidth;
  return power.map((value) => value / width);
}

/** A sine in a spectrum. */
export interface Line {
  bin: number;
  frequency: number;
  /** The RMS value. */
  level: number;
}

/**
 * The sine that makes the peak at `bin`. Its place between the bins follows from
 * the levels beside the peak and the known shape of a line, which also tells
 * how much the peak lost. That is exact for a sine far from others.
 */
export function lineAt({ power, window, binWidth }: Spectrum, bin: number): Line {
  const height = power[bin] ?? 0;
  const [left, right] = [bin > 1 ? power[bin - 1]! : 0, power[bin + 1] ?? 0];
  const ratio = height > 0 ? Math.sqrt(Math.max(left, right) / height) : 0;
  let [low, high] = [0, 0.5];
  for (let step = 0; step < 40; step++) {
    const middle = (low + high) / 2;
    if (lineShape(window, 1 - middle) < ratio * lineShape(window, middle)) low = middle;
    else high = middle;
  }
  const offset = right > left ? low : -low;
  const level = Math.sqrt(height) / lineShape(window, offset);
  return { bin, frequency: (bin + offset) * binWidth, level };
}

/**
 * The highest local maxima, highest first, no lower than `floor` of the highest
 * in RMS. Ripples that the window makes beside higher lines are left out.
 */
export function peaksOf(spectrum: Spectrum, count: number, floor = 1e-6): Line[] {
  const { power, window } = spectrum;
  const reach = Math.max(1, Math.round(noiseBandwidth(window)));
  const highest = power.reduce((most, value, k) => (k > 0 && value > most ? value : most), 0);
  const found: number[] = [];
  for (let k = 1; k < power.length - 1; k++) {
    const value = power[k]!;
    if (value <= highest * floor * floor || value === 0) continue;
    let top = true;
    for (let i = Math.max(1, k - reach); top && i <= k + reach; i++) {
      const other = power[i] ?? 0;
      top = i < k ? other < value : other <= value;
    }
    if (top) found.push(k);
  }
  found.sort((a, b) => power[b]! - power[a]!);
  const lines: Line[] = [];
  for (const bin of found) {
    if (lines.length === count) break;
    const ripple = lines.reduce(
      (sum, { frequency, level }) =>
        sum + level * lineShape(window, bin - frequency / spectrum.binWidth),
      0,
    );
    if (Math.sqrt(power[bin]!) > 2 * ripple) lines.push(lineAt(spectrum, bin));
  }
  return lines;
}
