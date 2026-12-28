/** Takes a number out of a result. */

import type { SimulationResult } from "../../contracts";

/**
 * Finds what a comment in a lesson names:
 *
 * - `after`: a measurement
 * - `op v(out)`: a value of a table with one row, such as `op`, `tf` or `pz`
 * - `thd v(out)`: the distortion that `.four` found
 *
 * A last `point 2` chooses another point of a `.step` sweep than the first, which is 0.
 * `size of` before it leaves out the sign.
 */
export function evaluate(result: SimulationResult, query: string): number {
  if (query.startsWith("size of ")) return Math.abs(evaluate(result, query.slice(8)));
  const [, what = "", at = "0"] = /^(.*?)(?: point (\d+))?$/.exec(query) ?? [];
  const point = result.points[Number(at)];
  const [table = "", ...signal] = what.split(" ");
  const name = signal.join(" ").toLowerCase();
  const analyses = point?.analyses ?? [];
  const value =
    name === ""
      ? analyses.flatMap(({ measurements }) => measurements).find((one) => one.name === table.toLowerCase())?.value
      : table === "thd"
        ? (analyses.flatMap(({ fourier }) => fourier).find((one) => one.signal === name)?.distortion ?? NaN) / 100
        : single(result, table, Number(at), name);
  if (value === undefined || value === null || Number.isNaN(value)) throw new Error(`there is no \`${query}\``);
  return value;
}

function single({ sets }: SimulationResult, table: string, point: number, name: string): number | undefined {
  const set = sets.find((set) => set.name === table && set.point === point);
  if (set && set.length > 1) throw new Error(`\`${table}\` has many rows: take the number with .meas`);
  return set?.waves.find((wave) => wave.name === name)?.real[0];
}
