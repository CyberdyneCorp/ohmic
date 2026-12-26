/** How a spectrum changes with time. */

import { spectrumOf } from "./spectrum";
import type { WindowName } from "./windows";

export interface Spectrogram {
  /** The middles of the pieces, in the unit of `step`, from the first sample. */
  times: Float64Array;
  binWidth: number;
  /** Bins of every column. */
  bins: number;
  /** Column by column, in decibels over 1 V RMS. */
  levels: Float32Array;
  highest: number;
}

/** Spectra of `size` samples each, at `columns` places from start to end. */
export function spectrogramOf(
  samples: Float64Array,
  step: number,
  { window, size, columns }: { window: WindowName; size: number; columns: number },
): Spectrogram {
  const bins = size / 2 + 1;
  const count = Math.max(1, Math.min(columns, samples.length - size + 1));
  const levels = new Float32Array(count * bins);
  const times = new Float64Array(count);
  let highest = -Infinity;
  let binWidth = 0;
  for (let column = 0; column < count; column++) {
    const start = count > 1 ? Math.round((column * (samples.length - size)) / (count - 1)) : 0;
    times[column] = (start + size / 2) * step;
    const spectrum = spectrumOf(samples.subarray(start, start + size), step, window);
    binWidth = spectrum.binWidth;
    spectrum.power.forEach((power, bin) => {
      const level = 10 * Math.log10(power);
      levels[column * bins + bin] = level;
      if (bin > 0 && level > highest) highest = level;
    });
  }
  return { times, binWidth, bins, levels, highest };
}
