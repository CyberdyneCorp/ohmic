/** Vertical scales that fit what is on the screen. */

import { indexAt } from "../dsp/crossings";
import { extremesOf } from "../dsp/decimate";
import { linearTicks, logTicks, roundUp } from "../dsp/ticks";
import type { Range } from "./axis";
import type { Scene } from "./scene";

interface Column {
  x: Float64Array;
  y: Float64Array;
}

/** The extremes within a part of the axis. `x` rises. */
export function spanOf(columns: readonly Column[], [from, to]: Range): Range | null {
  let [low, high] = [Infinity, -Infinity];
  for (const { x, y } of columns) {
    // The neighbours count too, because lines to them cross the screen.
    const first = Math.max(0, indexAt(x, from) - 1);
    const last = Math.min(x.length, indexAt(x, to) + 1);
    const [least, most] = extremesOf(y).of(first, last);
    low = Math.min(low, least);
    high = Math.max(high, most);
  }
  return Number.isFinite(low) && Number.isFinite(high) ? [low, high] : null;
}

/** The same for a scale that may be held. */
export function heldSpan({ hold, table, view }: Pick<Scene, "hold" | "table" | "view">, name: string, columns: readonly Column[], part: Range): Range | null {
  const span = spanOf(columns, part);
  return span && hold(`${table.key} ${view} ${name}`, span);
}

export interface Scale {
  low: number;
  high: number;
  ticks: number[];
}

/** Round ends around a range, in steps of `step` or of a round number. */
export function linearScale(range: Range | null, step?: number, count = 5): Scale {
  let [low, high] = range ?? [0, 1];
  if (high - low <= 1e-9 * Math.max(Math.abs(low), Math.abs(high))) {
    const margin = Math.abs(low) / 10 || 1;
    [low, high] = [low - margin, high + margin];
  }
  const unit = step ?? roundUp((high - low) / count);
  // Adding 0 turns -0 into 0.
  const ends: Range = [
    Math.floor(low / unit + 1e-9) * unit + 0,
    Math.ceil(high / unit - 1e-9) * unit + 0,
  ];
  const [first, last] = ends[0] === ends[1] ? [ends[0] - unit, ends[1] + unit] : ends;
  const ticks = step
    ? Array.from({ length: Math.round((last - first) / step) + 1 }, (_, i) => first + i * step)
    : linearTicks(first, last, count);
  return { low: first, high: last, ticks };
}

/** Whole steps of an angle that divide a turn. */
export function phaseScale(range: Range | null): Scale {
  const size = range ? range[1] - range[0] : 90;
  return linearScale(range, [5, 15, 45, 90, 180].find((step) => size <= 6 * step) ?? 360);
}

/** Whole powers of ten around a range of positive values. */
export function logScale(range: Range | null): Scale {
  const high = range && range[1] > 0 ? range[1] : 1;
  const low = range && range[0] > 0 ? range[0] : high / 1000;
  const first = 10 ** Math.floor(Math.log10(low) + 1e-9);
  const last = 10 ** Math.max(Math.ceil(Math.log10(high) - 1e-9), Math.log10(first) + 1);
  return { low: first, high: last, ticks: logTicks(first, last, 6).map(({ value }) => value) };
}
