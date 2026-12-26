/** The horizontal axis: what it shows, and how it is moved. */

export type Range = readonly [low: number, high: number];

export interface Axis {
  low: number;
  high: number;
  log: boolean;
  unit: string;
  /** Such as `Frequency`. */
  title: string;
  /** What labels count from: the trigger, or 0. */
  origin: number;
}

const forward = (log: boolean) => (log ? Math.log10 : (value: number) => value);
const backward = (log: boolean) => (log ? (value: number) => 10 ** value : (value: number) => value);

type Scale = Pick<Axis, "low" | "high" | "log">;

/** From 0 at the left end of the axis to 1 at the right end. */
export function shareAt({ low, high, log }: Scale, value: number): number {
  const of = forward(log);
  return (of(value) - of(low)) / (of(high) - of(low));
}

export function valueAtShare({ low, high, log }: Scale, share: number): number {
  const of = forward(log);
  return backward(log)(of(low) + (of(high) - of(low)) * share);
}

/** The smallest part of everything that fills the screen. */
const SMALLEST = 1e-7;

/** Keeps a range useful: neither too small nor beyond everything there is. */
export function limited(range: Range, full: Range, log: boolean): Range {
  const of = forward(log);
  const back = backward(log);
  const [low, high] = [of(range[0]), of(range[1])];
  const [first, last] = [of(full[0]), of(full[1])];
  const all = last - first;
  const size = Math.min(Math.max(high - low, all * SMALLEST), all * 3);
  const middle = (low + high) / 2;
  // A tenth of the screen always shows something.
  const start = Math.min(Math.max(middle - size / 2, first - 0.9 * size), last - 0.1 * size);
  if (!Number.isFinite(start) || !(size > 0)) return full;
  return [back(start), back(start + size)];
}

/** `factor` below 1 shows less. The value at `share` stays where it is. */
export function zoomed(scale: Scale, factor: number, share: number): Range {
  return [
    valueAtShare(scale, share - share * factor),
    valueAtShare(scale, share + (1 - share) * factor),
  ];
}

export const moved = (scale: Scale, shares: number): Range => [
  valueAtShare(scale, shares),
  valueAtShare(scale, 1 + shares),
];
