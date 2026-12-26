/** How clean a sine is: distortion, noise and spurious lines. */

import { bandPower, lineAt, type Line, type Spectrum } from "./spectrum";
import { lobeWidth, noiseBandwidth } from "./windows";

export interface Harmonic {
  order: number;
  frequency: number;
  /** The RMS value. */
  level: number;
}

/** Ratios of RMS values, except `snr`, `sinad` and `sfdr`, which are in decibels. */
export interface Quality {
  fundamental: Line;
  /** From the second up to half the sampling rate, or as many as asked for. */
  harmonics: Harmonic[];
  /** Harmonics relative to the fundamental. */
  thd: number;
  /** Everything but the fundamental and the mean, relative to the fundamental. */
  thdNoise: number;
  /** The fundamental over what is neither harmonic nor mean. */
  snr: number;
  /** The fundamental over all the rest: `thdNoise` in decibels, with the sign changed. */
  sinad: number;
  /** The fundamental over the next highest line, harmonic or not. */
  sfdr: number;
}

export type QualityResult = { quality: Quality; problem: null } | { quality: null; problem: string };

export interface QualityOptions {
  /** The highest order that counts as a harmonic. */
  harmonics: number;
  /** In hertz; the highest line when absent. */
  fundamental?: number | null;
}

const decibels = (ratio: number) => 10 * Math.log10(ratio);

export function qualityOf(spectrum: Spectrum, options: QualityOptions): QualityResult {
  const { power, binWidth, window } = spectrum;
  const lobe = lobeWidth(window);
  const first = highest(power, options.fundamental ? options.fundamental / binWidth : null, lobe);
  if (first === null) return { quality: null, problem: "There is no line in this range." };
  const fundamental = lineAt(spectrum, first);
  const place = fundamental.frequency / binWidth;
  if (place < 2 * lobe - 0.5) {
    const problem = `The range needs at least ${2 * lobe} periods for this window.`;
    return { quality: null, problem };
  }
  const main = bandPower(spectrum, first - lobe, first + lobe);
  const harmonics: Harmonic[] = [];
  let [distortion, taken] = [0, 0];
  for (let order = 2; order <= options.harmonics && order * place < power.length - lobe; order++) {
    const bin = Math.round(order * place);
    const part = bandPower(spectrum, bin - lobe, bin + lobe);
    harmonics.push({ order, frequency: order * fundamental.frequency, level: Math.sqrt(part) });
    distortion += part;
    taken += 2 * lobe + 1;
  }
  const rest = rests(spectrum, first, lobe);
  // Bins under the harmonics hold noise too: as much as the others on average.
  const noiseBins = power.length - 1 - rest.taken - taken;
  const noise = Math.max(rest.sum - distortion, 0) * (1 + taken / Math.max(noiseBins, 1));
  const spur = Math.sqrt(rest.highest);
  return {
    problem: null,
    quality: {
      fundamental,
      harmonics,
      thd: Math.sqrt(distortion / main),
      thdNoise: Math.sqrt(rest.sum / main),
      snr: decibels(main / noise),
      sinad: decibels(main / rest.sum),
      sfdr: 20 * Math.log10(fundamental.level / spur),
    },
  };
}

/** The highest bin, near `wanted` or anywhere above the mean value. */
function highest(power: Float64Array, wanted: number | null, lobe: number): number | null {
  const from = wanted === null ? 1 : Math.max(1, Math.round(wanted) - lobe);
  const to = wanted === null ? power.length - 2 : Math.min(power.length - 2, Math.round(wanted) + lobe);
  let best = -1;
  for (let k = from; k <= to; k++) if (best < 0 || power[k]! > power[best]!) best = k;
  return best >= 0 && power[best]! > 0 ? best : null;
}

/** The sum and the highest bin of everything beside the fundamental. */
function rests({ power, window }: Spectrum, main: number, lobe: number) {
  let [sum, most, taken] = [0, 0, 0];
  for (let k = 1; k < power.length; k++) {
    if (Math.abs(k - main) <= lobe) {
      taken++;
      continue;
    }
    sum += power[k]!;
    most = Math.max(most, power[k]!);
  }
  return { sum: sum / noiseBandwidth(window), highest: most, taken };
}
