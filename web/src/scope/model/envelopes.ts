/** Complex values over time, as the tables `env` and `envharm` have them: a screen over time shows real ones. */

import type { Waveform, WaveformSet } from "../../contracts";

/** The same set must give the same parts, because curves are kept by their set. */
const known = new WeakMap<WaveformSet, WaveformSet>();

/**
 * Replaces each complex signal over time by its size, and by both of its parts unless there is one
 * curve for each harmonic. The names are those of SPICE: `vm(out)`, `vr(out)` and `vi(out)`.
 */
export function partsOverTime(set: WaveformSet): WaveformSet {
  if (set.scale?.quantity !== "time" || !set.waves.some(({ imaginary }) => imaginary)) return set;
  let parts = known.get(set);
  if (!parts) {
    const isWhole = set.outer.length === 0;
    parts = { ...set, waves: set.waves.flatMap((wave) => partsOf(wave, isWhole)) };
    known.set(set, parts);
  }
  return parts;
}

function partsOf(wave: Waveform, isWhole: boolean): Waveform[] {
  const { imaginary, real } = wave;
  if (!imaginary) return [wave];
  const part = (letter: string, values: Float64Array): Waveform => ({
    ...wave,
    name: /^[vi]\(/.test(wave.name) ? wave.name.replace("(", `${letter}(`) : `${letter}(${wave.name})`,
    real: values,
    imaginary: null,
  });
  const size = part("m", real.map((value, row) => Math.hypot(value, imaginary[row] ?? 0)));
  return isWhole ? [size, part("r", real), part("i", imaginary)] : [size];
}
