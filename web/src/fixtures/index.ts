/**
 * Real results of the simulator, for building and testing the parts of the page
 * without it. `npm run fixtures` makes them again from the decks that
 * `tests/wasm/fixtures.test.ts` names. Numbers have 9 digits.
 */

import type { CheckReport, SimulationResult } from "../contracts";
import { restore, type StoredResult } from "./stored";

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
  /** `.loadpull` of a bipolar amplifier on a rectangular grid, which gives two tables. */
  "load-pull": () => import("./load-pull.json"),
  /** `.loadpull` on a polar grid up to the rim, at three steps. Some points did not converge. */
  "load-pull-steps": () => import("./load-pull-steps.json"),
  /** `.sp` of a filter with two ports. */
  ports: () => import("./ports.json"),
  /** Voltage sources that contradict each other. */
  failed: () => import("./failed.json"),
};

export type FixtureName = keyof typeof RESULTS;

export const FIXTURE_NAMES = Object.keys(RESULTS) as FixtureName[];

export async function loadFixture(name: FixtureName): Promise<SimulationResult> {
  return restore((await RESULTS[name]()).default as unknown as StoredResult);
}

/** A netlist with mistakes, one of them in an included file, and its report. */
export async function loadReportFixture(): Promise<{
  netlist: { text: string; files: Record<string, string> };
  report: CheckReport;
}> {
  return (await import("./report.json")).default as Awaited<ReturnType<typeof loadReportFixture>>;
}
