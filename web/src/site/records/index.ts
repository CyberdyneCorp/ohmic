/**
 * Results that the simulator computed earlier, for the time before it has
 * loaded and for browsers that cannot run it. `npm run fixtures` makes them
 * again from the decks of the examples; `tests/wasm/recordings.test.ts` checks
 * that they are still what the simulator gives.
 */

import type { AnalysisName, SimulationResult } from "../../contracts";
import { restore, type StoredResult } from "../../fixtures/stored";

export type RecordingName =
  | "ringing"
  | "clipping"
  | "astable"
  | `analysis-${AnalysisName}`
  | `curves-${"npn" | "njf" | "nmos" | "zener"}`
  | "sweep"
  | "inverter"
  | "mixed"
  | "ports"
  | "timer-astable"
  | "timer-oneshot"
  | "opamp-sine"
  | `converter-${"search" | "stairs" | "spectrum"}`
  | "pll-step"
  | `buck-${"load" | "period" | "loop"}`
  | `check-${"divider" | "step" | "resonance" | "poles" | "ports" | "noise" | "distortion"}`;

const FILES = import.meta.glob<{ default: unknown }>("./*.json");

export async function loadRecording(name: RecordingName): Promise<SimulationResult> {
  const file = await FILES[`./${name}.json`]?.();
  if (!file) throw new Error(`there is no recording ${name}`);
  return restore(file.default as StoredResult);
}
