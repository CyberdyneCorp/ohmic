/** Finds what an example shows in a result. */

import type { SimulationResult, WaveformSet } from "../../contracts";
import type { Axis } from "../controls/axis";
import type { Channel, Trace } from "../controls/tube";

export const NOTHING = new Float64Array();

/** The table of an analysis, such as `tran`, at one point of a sweep. */
export function table(result: SimulationResult, name: string, point = 0): WaveformSet | undefined {
  return result.sets.find((set) => set.name === name && set.point === point);
}

export type Part = "real" | "magnitude" | "decibels";

export function column(set: WaveformSet | undefined, name: string, part: Part = "real"): Float64Array {
  const wave = set?.waves.find((wave) => wave.name === name);
  if (!wave) return NOTHING;
  if (part === "real") return wave.real;
  const { real, imaginary } = wave;
  const size = real.map((value, index) => Math.hypot(value, imaginary?.[index] ?? 0));
  return part === "magnitude" ? size : size.map((value) => 20 * Math.log10(value));
}

export interface TraceOptions {
  part?: Part;
  axis?: Axis;
  band?: [number, number];
  label?: string;
  /** Multiplies the values, such as by -1 for the current out of a supply. */
  scale?: number;
}

export function trace(
  set: WaveformSet | undefined,
  name: string,
  channel: Channel,
  { part = "real", label = name, scale = 1, ...place }: TraceOptions = {},
): Trace {
  const values = column(set, name, part);
  const y = scale === 1 ? values : values.map((value) => value * scale);
  return { name: label, channel, x: set?.scale?.real ?? NOTHING, y, ...place };
}

export function measured(result: SimulationResult, name: string): number {
  const all = result.points.flatMap(({ analyses }) => analyses.flatMap((one) => one.measurements));
  return all.find((measurement) => measurement.name === name)?.value ?? NaN;
}
