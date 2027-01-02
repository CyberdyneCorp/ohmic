/** Results as JSON files, which have no NaN and no typed arrays. */

import type { SimulationResult, Waveform, WaveformSet } from "../contracts";

type StoredWaveform = Omit<Waveform, "real" | "imaginary"> & {
  real: (number | null)[];
  imaginary: (number | null)[] | null;
};

type StoredSet = Omit<WaveformSet, "scale" | "outer" | "waves"> & {
  scale: StoredWaveform | null;
  outer: StoredWaveform[];
  waves: StoredWaveform[];
};

export type StoredResult = Omit<SimulationResult, "sets" | "currents" | "notes"> & { sets: StoredSet[] };

const column = (values: (number | null)[]) => Float64Array.from(values, (value) => value ?? NaN);

function waveform(stored: StoredWaveform): Waveform {
  const { real, imaginary } = stored;
  return { ...stored, real: column(real), imaginary: imaginary && column(imaginary) };
}

export function restore(stored: StoredResult): SimulationResult {
  const sets = stored.sets.map((set) => ({
    ...set,
    scale: set.scale && waveform(set.scale),
    outer: set.outer.map(waveform),
    waves: set.waves.map(waveform),
  }));
  return { ...stored, sets, currents: [], notes: [] };
}
