/** The browser must give the same numbers as the native simulator. */

import { beforeAll, expect, test } from "vitest";
import type { SimulationResult, Waveform, WaveformSet } from "../../src/contracts";
import { buildNative, decks, loadWasm, simulate, simulateNatively } from "./load";

beforeAll(async () => {
  buildNative();
  await loadWasm();
});

/**
 * exp, log and sin differ in the last digit between the two, which moves the
 * steps of a transient analysis a little. So curves are compared, not steps.
 */
const TOLERANCE = 1e-6;
/** `abstol` of the simulator, 1 pA: what it calls the same current. */
const NOISE = 1e-12;

/** Oscillators magnify every difference in time, so their phase drifts. */
const isFreeRunning = (deck: string) => deck.startsWith("oscillators/");

/**
 * With `reltol=1e-5` other steps reach the steep edges of this switch, on
 * which a curve moves far in no time. At 1e-4 both take the same steps, and
 * differ by less than 1e-8.
 */
const isSteep = (deck: string) => deck === "power_switch.cir";

/**
 * An oscillator is found at any moment of its period, so shooting starts its
 * waveform elsewhere. The harmonics have a phase of their own and must agree.
 */
const hasFreePhase = (deck: string, set: string) =>
  deck === "periodic/tuned_oscillator.cir" && set === "pss";
/** Estimates of errors, made of rounding where a result is good. `.meas` compares the rest of these tables. */
const isQuality = (set: string) => ["pssinfo", "hberror", "pnoiseinfo", "loadpullinfo", "envinfo", "pacinfo", "pxfinfo", "losses", "ratings"].includes(set);

function largest(values: Float64Array): number {
  return values.reduce((most, value) => (value === value ? Math.max(most, Math.abs(value)) : most), 0);
}

/** The value of a curve at `x`, on a straight line between its points. */
function reader(scale: Float64Array, values: Float64Array): (x: number) => number {
  let at = 0;
  return (x) => {
    while (at < scale.length - 2 && (scale[at + 1] ?? 0) < x) at += 1;
    const [x0 = 0, x1 = 0] = [scale[at], scale[at + 1]];
    const [y0 = 0, y1 = 0] = [values[at], values[at + 1]];
    return x1 === x0 ? y0 : y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
  };
}

function difference(found: WaveformSet, right: WaveformSet, index: number, part: "real" | "imaginary"): number {
  const [a, b] = [found.waves[index]?.[part], right.waves[index]?.[part]];
  if (!a || !b) return a === b ? 0 : Infinity;
  const sameSteps = found.length === right.length;
  const read = sameSteps || !found.scale ? null : reader(found.scale.real, a);
  const worst = b.reduce((most, value, row) => {
    const other = read ? read(right.scale?.real[row] ?? 0) : (a[row] ?? NaN);
    if (value === other || (Number.isNaN(value) && !Number.isFinite(other))) return most;
    return Math.max(most, Math.abs(value - other));
  }, 0);
  return worst;
}

const shape = (result: SimulationResult) => ({
  status: result.status,
  title: result.title,
  diagnostics: result.diagnostics,
  analyses: result.analyses,
  sets: result.sets.map(({ name, point, waves, complete }) => ({
    name,
    point,
    complete,
    waves: waves.map(({ name, unit, requested }: Waveform) => ({ name, unit, requested })),
  })),
});

test.for(decks())("$name", ({ name, path, text, files }) => {
  const found = simulate(text, { files });
  const right = simulateNatively(path, Object.keys(files));
  expect(shape(found)).toEqual(shape(right));
  found.sets.forEach((set, number) => {
    const other = right.sets[number];
    if (!other || isQuality(set.name) || hasFreePhase(name, set.name)) return;
    if ((isFreeRunning(name) || isSteep(name)) && set.name === "tran") {
      expect(Math.abs(set.length / other.length - 1)).toBeLessThan(0.02);
      return;
    }
    set.waves.forEach((wave, index) => {
      const size = largest(other.waves[index]?.real ?? wave.real);
      for (const part of ["real", "imaginary"] as const) {
        const error = difference(set, other, index, part);
        const allowed = TOLERANCE * size + NOISE;
        expect(error, `${set.name} ${wave.name} ${part}`).toBeLessThanOrEqual(allowed);
      }
    });
  });
  const measured = (result: SimulationResult) =>
    result.points.flatMap((point) => point.analyses.flatMap(({ measurements }) => measurements));
  const expected = measured(right);
  const allowed = isSteep(name) || hasFreePhase(name, "pss") ? 1e-4 : TOLERANCE;
  measured(found).forEach(({ name, value }, index) => {
    const other = expected[index]?.value ?? NaN;
    // Zero may be exact.
    if (value === other) return;
    expect(Math.abs((value ?? NaN) - other) / Math.abs(other), name).toBeLessThan(allowed);
  });
});
