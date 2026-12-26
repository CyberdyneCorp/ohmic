/** Automatic measurements of a waveform against time. */

import { crossings, type Piece, valueAt } from "./crossings";

/** `null` where a waveform has no such thing, such as the period of a constant. */
export interface Measures {
  minimum: number;
  maximum: number;
  peakToPeak: number;
  mean: number;
  rms: number;
  frequency: number | null;
  period: number | null;
  /** The share of a period above the middle, from 0 to 1. */
  duty: number | null;
  /** From 10 % to 90 % of the first rising edge. */
  rise: number | null;
  /** From 90 % to 10 % of the first falling edge. */
  fall: number | null;
  /** How far the maximum exceeds the settled top, relative to the step; 0 below about 1 %. */
  overshoot: number | null;
}

/** Measures straight lines between the points; time steps may differ. */
export function measure(piece: Piece): Measures | null {
  const { x, y } = piece;
  if (x.length < 2) return null;
  const { minimum, maximum, mean, rms } = totals(piece);
  const extremes = { minimum, maximum, peakToPeak: maximum - minimum, mean, rms };
  const nothing = { frequency: null, period: null, duty: null, rise: null, fall: null, overshoot: null };
  const size = Math.max(Math.abs(minimum), Math.abs(maximum));
  // Below this, a change is rounding or the tolerance of the simulator.
  if (!(maximum - minimum > 1e-7 * size)) return { ...extremes, ...nothing };
  const { base, top } = levels(piece, minimum, maximum);
  const height = top - base;
  const middle = base + height / 2;
  const { rising, falling } = crossings(x, y, middle, height / 10);
  const repeats = rising.length >= falling.length ? rising : falling;
  const count = repeats.length - 1;
  const period = count > 0 ? (repeats[count]! - repeats[0]!) / count : null;
  return {
    ...extremes,
    period,
    frequency: period === null ? null : 1 / period,
    duty: count > 0 ? timeAbove(piece, middle, repeats[0]!, repeats[count]!) : null,
    rise: edge(piece, rising[0], base + 0.1 * height, base + 0.9 * height),
    fall: edge(piece, falling[0], base + 0.9 * height, base + 0.1 * height),
    overshoot: rising.length > 0 ? Math.max(0, (maximum - top) / height) : null,
  };
}

/** Extremes, and the exact integrals of the straight lines. */
function totals({ x, y }: Piece) {
  let [minimum, maximum] = [Infinity, -Infinity];
  let [area, square] = [0, 0];
  for (let i = 0; i < y.length; i++) {
    const value = y[i]!;
    if (value < minimum) minimum = value;
    if (value > maximum) maximum = value;
    if (i === 0) continue;
    const before = y[i - 1]!;
    const step = x[i]! - x[i - 1]!;
    area += (step * (before + value)) / 2;
    square += (step * (before * before + before * value + value * value)) / 3;
  }
  const time = x[x.length - 1]! - x[0]!;
  return { minimum, maximum, mean: area / time, rms: Math.sqrt(square / time) };
}

const BINS = 100;
/** The share of its half in which a waveform must stay near a level for it to be one. */
const SETTLED = 0.4;

/**
 * The levels between which it switches: where it stays most of the time in the
 * lower and the upper half, or the extremes when it stays nowhere, like a sine.
 */
export function levels({ x, y }: Piece, minimum: number, maximum: number) {
  const time = new Float64Array(BINS);
  const area = new Float64Array(BINS);
  const height = maximum - minimum;
  for (let i = 1; i < y.length; i++) {
    const value = (y[i]! + y[i - 1]!) / 2;
    const bin = Math.min(BINS - 1, Math.floor(((value - minimum) / height) * BINS));
    const step = x[i]! - x[i - 1]!;
    time[bin]! += step;
    area[bin]! += step * value;
  }
  const settled = (from: number, to: number, otherwise: number) => {
    let [total, most, best, place] = [0, 0, otherwise, from];
    for (let bin = from; bin < to; bin++) {
      total += time[bin]!;
      const next = bin + 1 < to ? bin + 1 : bin - 1;
      const both = time[bin]! + time[next]!;
      if (both <= most) continue;
      most = both;
      best = (area[bin]! + area[next]!) / both;
      place = bin;
    }
    // A level right beside the extreme is the extreme: it was only approached.
    const beside = otherwise === minimum ? place === 0 : place >= BINS - 2;
    return most >= SETTLED * total && !beside ? best : otherwise;
  };
  return { base: settled(0, BINS / 2, minimum), top: settled(BINS / 2, BINS, maximum) };
}

/** The share of the time from `from` to `to` above `level`. */
function timeAbove({ x, y }: Piece, level: number, from: number, to: number): number {
  let above = 0;
  for (let i = 1; i < y.length; i++) {
    const [left, right] = [Math.max(x[i - 1]!, from), Math.min(x[i]!, to)];
    if (right <= left) continue;
    const slope = (y[i]! - y[i - 1]!) / (x[i]! - x[i - 1]!);
    const a = y[i - 1]! + slope * (left - x[i - 1]!) - level;
    const b = y[i - 1]! + slope * (right - x[i - 1]!) - level;
    if (a >= 0 && b >= 0) above += right - left;
    else if (a > 0 || b > 0) above += ((right - left) * Math.max(a, b)) / Math.abs(a - b);
  }
  return above / (to - from);
}

/** The time from level `start` to level `end` around a crossing of the middle. */
function edge(piece: Piece, at: number | undefined, start: number, end: number): number | null {
  if (at === undefined) return null;
  const { x, y } = piece;
  const up = end > start;
  const beyond = (value: number, level: number) => (up ? value >= level : value <= level);
  let right = 0;
  while (right < x.length && x[right]! < at) right++;
  let left = right - 1;
  while (left >= 0 && beyond(y[left]!, start) && y[left] !== start) left--;
  while (right < x.length && !beyond(y[right]!, end)) right++;
  if (left < 0 || right >= x.length) return null;
  const pass = (index: number, level: number) => {
    const [a, b] = [y[index]!, y[index + 1]!];
    return x[index]! + ((x[index + 1]! - x[index]!) * (level - a)) / (b - a);
  };
  return pass(right - 1, end) - pass(left, start);
}

/** The latest range of whole periods that ends within the piece, for spectra. */
export function wholePeriods(
  piece: Piece,
  period: number | null,
): { range: [from: number, to: number]; count: number } | null {
  const { x, y } = piece;
  const [from, to] = [x[0]!, x[x.length - 1]!];
  const found = period ?? measure(piece)?.period ?? null;
  if (found === null || !(found > 0) || Number.isNaN(valueAt(x, y, to))) return null;
  const count = Math.floor((to - from) / found + 1e-6);
  return count > 0 ? { range: [Math.max(from, to - count * found), to], count } : null;
}
