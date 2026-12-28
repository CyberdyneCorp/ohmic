/** The range of a slider, and the value at each of its positions. */

import type { SchematicSlider } from "../../contracts";

export type Range = Pick<SchematicSlider, "low" | "high" | "log" | "step">;

/** Positions of a decade, and of a linear scale without a step of its own. */
const FINE = 100;
const MOST_POSITIONS = 100_000;
/** From this ratio of its ends on, a range is one of decades. */
const WIDE = 20;

/** 1, 2 or 5 times a power of ten, not above the value. */
export function roundDown(value: number): number {
  const decade = 10 ** Math.floor(Math.log10(value) + 1e-9);
  const digit = [5, 2, 1].find((one) => one * decade <= value * (1 + 1e-9)) ?? 1;
  return tidy(digit * decade);
}

export const tidy = (value: number): number => Number(value.toPrecision(12));

/** A range from its ends alone: in decades if it is wide, and else with about a hundred round steps. */
export function evenRange(low: number, high: number): Range {
  if (low > 0 && high / low >= WIDE) return { low, high, log: true, step: 0 };
  return { low, high, log: false, step: roundDown((high - low) / 100) };
}

/** What is wrong with a range, or `null`. */
export function mistakeInRange({ low, high, log, step }: Range): string | null {
  if (![low, high, step].every(Number.isFinite)) return "The ends of the range must be numbers";
  if (!(high > low)) return "The end of the range must be above its start";
  if (log && !(low > 0)) return "A logarithmic range starts above 0";
  if (step < 0) return "The step must not be negative";
  if (!log && step > 0 && (high - low) / step > MOST_POSITIONS) return "The step is too small for this range";
  if (!log && step > high - low) return "The step is larger than the range";
  return null;
}

// Positions

const E24 = [1, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2, 2.2, 2.4, 2.7, 3, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1];

/** The preferred values of IEC 60063 in a decade. */
function preferred(count: number): number[] {
  if (24 % count === 0) return E24.filter((_, index) => index % (24 / count) === 0);
  return Array.from({ length: count }, (_, index) => Number((10 ** (index / count)).toPrecision(3)));
}

/** Rows of preferred values that can be chosen. */
export const ROWS = [6, 12, 24, 96] as const;

/** The preferred values within a range, or `null` where there are fewer than two. */
function rowOf({ low, high, log, step }: Range): number[] | null {
  if (!log || step === 0) return null;
  const values: number[] = [];
  const digits = preferred(step);
  for (let decade = Math.floor(Math.log10(low)); decade <= Math.log10(high); decade++) {
    values.push(...digits.map((digit) => Number((digit * 10 ** decade).toPrecision(3))));
  }
  const inside = values.filter((value) => value >= low * (1 - 1e-9) && value <= high * (1 + 1e-9));
  return inside.length > 1 ? inside : null;
}

/** The number of the last position. The first one is 0. */
export function lastPosition(slider: Range): number {
  const row = rowOf(slider);
  if (row) return row.length - 1;
  const { low, high, log, step } = slider;
  if (log) return Math.min(MOST_POSITIONS, Math.max(1, Math.ceil(FINE * Math.log10(high / low) - 1e-9)));
  // The last step may be a shorter one, so that the end can be reached.
  return step > 0 ? Math.max(1, Math.ceil((high - low) / step - 1e-9)) : 2 * FINE;
}

/** Three digits, but the ends as they are. */
export function valueAt(slider: Range, position: number): number {
  const { low, high, log, step } = slider;
  const last = lastPosition(slider);
  const at = Math.min(Math.max(Math.round(position), 0), last);
  const row = rowOf(slider);
  if (row) return row[at] ?? low;
  if (at === 0) return low;
  if (at === last) return high;
  if (log) return Number((low * (high / low) ** (at / last)).toPrecision(3));
  if (step > 0) return tidy(low + at * step);
  return Number((low + ((high - low) * at) / last).toPrecision(3));
}

/** The position that is nearest to a value. */
export function positionOf(slider: Range, value: number): number {
  const { low, high, log, step } = slider;
  const last = lastPosition(slider);
  const row = rowOf(slider);
  if (row) {
    const far = (one: number) => Math.abs(Math.log(one / Math.max(value, Number.MIN_VALUE)));
    return row.reduce((best, one, index) => (far(one) < far(row[best] ?? low) ? index : best), 0);
  }
  if (value <= low) return 0;
  if (value >= high) return last;
  const share = log ? Math.log(value / low) / Math.log(high / low) : (value - low) / (high - low);
  const steps = !log && step > 0 ? (value - low) / step : share * last;
  return Math.min(last, Math.round(steps));
}
