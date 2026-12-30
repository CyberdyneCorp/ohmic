/** Curves of a run that stay behind those of the next ones, to compare them. */

import type { SimulationResult, WaveformSet } from "../../contracts";
import { type Channel } from "./channels";
import { type Curve, type Source, type Table, tablesOf } from "./curves";
import { partsOverTime } from "./envelopes";

/** Numbers that a kept run may have: 32 MB. */
export const MOST_KEPT = 4_000_000;

export interface Kept {
  name: string;
  tables: Table[];
  /** Whether only the channels were kept, because all signals would be too much. */
  isPart: boolean;
}

const sizeOf = ({ length, outer, waves }: WaveformSet): number =>
  waves.reduce((sum, { imaginary }) => sum + (imaginary ? 2 : 1), 1 + outer.length) * length;

const total = (sets: readonly WaveformSet[]): number => sets.reduce((sum, set) => sum + sizeOf(set), 0);

const signalsOf = (source: Source): string[] =>
  source.kind === "signal" ? [source.name] : source.kind === "bus" ? [...source.bits] : [source.a, source.b];

/**
 * All signals of a result, or those of its channels if that is too much; `null` if even those are.
 * Currents of terminals are left out, because only the drawing shows them.
 */
export function keptOf(result: SimulationResult, name: string, channelsOf: (table: Table) => Channel[], most = MOST_KEPT): Kept | null {
  if (total(result.sets) <= most) return { name, tables: tablesOf(result), isPart: false };
  const wanted = new Map<WaveformSet, Set<string>>();
  for (const table of tablesOf(result)) {
    const names = new Set(channelsOf(table).filter(({ on }) => on).flatMap(({ source }) => signalsOf(source)));
    for (const set of table.sets) wanted.set(set, names);
  }
  const sets = result.sets.map(partsOverTime).map((set): WaveformSet => {
    // Copies, because the parts of one block of memory only become free together.
    const waves = set.waves.filter(({ name }) => wanted.get(set)?.has(name));
    return { ...set, waves: waves.map((wave) => ({ ...wave, real: wave.real.slice(), imaginary: wave.imaginary?.slice() ?? null })) };
  });
  if (total(sets) > most) return null;
  return { name, tables: tablesOf({ ...result, sets }), isPart: true };
}

/** The kept curves that belong to those on the screen: of the same steps, or all if the steps are others. */
export function matching(kept: Kept, { key }: Table, curves: readonly Curve[]): Curve[] {
  const all = kept.tables.find((table) => table.key === key)?.curves ?? [];
  const same = all.filter(({ label }) => curves.some((curve) => curve.label === label));
  return same.length > 0 ? same : all;
}
