/**
 * Real results of the simulator, for building and testing the parts of the page
 * without it. `npm run fixtures` makes them again from the decks that
 * `tests/wasm/fixtures.test.ts` names. Numbers have 9 digits.
 */

import type { CheckReport, SimulationResult, Waveform, WaveformSet } from "../contracts";

/** The files of the results. They are loaded only when asked for. */
const RESULTS = {
  /** `.tran` of a charging capacitor, with measurements. */
  "rc-step": () => import("./rc-step.json"),
  /** `.tran` of a rectifier: steps of very different length. */
  rectifier: () => import("./rectifier.json"),
  /** `.tran` of a distorted sine, with `.four`. */
  distortion: () => import("./distortion.json"),
  /** `.op` and `.ac` of a bipolar amplifier. */
  amplifier: () => import("./amplifier.json"),
  /** `.ac` with a narrow peak on a linear scale. */
  resonance: () => import("./resonance.json"),
  /** `.noise`, which gives two tables. */
  noise: () => import("./noise.json"),
  /** `.dc` with an outer sweep: the curves of a transistor. */
  "transistor-curves": () => import("./transistor-curves.json"),
  /** `.tran` and `.ac` at the three points of a `.step`. */
  "step-sweep": () => import("./step-sweep.json"),
  /** Voltage sources that contradict each other. */
  failed: () => import("./failed.json"),
};

export type FixtureName = keyof typeof RESULTS;

export const FIXTURE_NAMES = Object.keys(RESULTS) as FixtureName[];

type StoredWaveform = Omit<Waveform, "real" | "imaginary"> & {
  real: (number | null)[];
  imaginary: (number | null)[] | null;
};

/** JSON has no NaN, so it is stored as `null`. */
const column = (values: (number | null)[]) => Float64Array.from(values, (value) => value ?? NaN);

function waveform(stored: StoredWaveform): Waveform {
  const { real, imaginary } = stored;
  return { ...stored, real: column(real), imaginary: imaginary && column(imaginary) };
}

type StoredSet = Omit<WaveformSet, "scale" | "outer" | "waves"> & {
  scale: StoredWaveform | null;
  outer: StoredWaveform[];
  waves: StoredWaveform[];
};

export type StoredResult = Omit<SimulationResult, "sets"> & { sets: StoredSet[] };

export async function loadFixture(name: FixtureName): Promise<SimulationResult> {
  const stored = (await RESULTS[name]()).default as unknown as StoredResult;
  const sets = stored.sets.map((set) => ({
    ...set,
    scale: set.scale && waveform(set.scale),
    outer: set.outer.map(waveform),
    waves: set.waves.map(waveform),
  }));
  return { ...stored, sets };
}

/** A netlist with mistakes, one of them in an included file, and its report. */
export async function loadReportFixture(): Promise<{
  netlist: { text: string; files: Record<string, string> };
  report: CheckReport;
}> {
  return (await import("./report.json")).default as Awaited<ReturnType<typeof loadReportFixture>>;
}
