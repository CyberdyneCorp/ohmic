/**
 * Fewer points for drawing, without losing any peak: every column of pixels
 * keeps its first, lowest, highest and last point. A tree of extremes makes
 * the time depend on the width of the screen and hardly on the points.
 */

import { indexAt } from "./crossings";

const FACTOR = 8;

interface Level {
  low: Float64Array;
  high: Float64Array;
}

/** Finds the extremes of any range of a list quickly. NaN is left out. */
export class Extremes {
  readonly #values: Float64Array;
  /** Each level holds the extremes of `FACTOR` entries of the one below. */
  readonly #levels: Level[] = [];

  constructor(values: Float64Array) {
    this.#values = values;
    let below: Level = { low: values, high: values };
    while (below.low.length > FACTOR) {
      const size = Math.ceil(below.low.length / FACTOR);
      const level = { low: new Float64Array(size), high: new Float64Array(size) };
      for (let i = 0; i < size; i++) {
        let [low, high] = [Infinity, -Infinity];
        const end = Math.min(below.low.length, (i + 1) * FACTOR);
        for (let k = i * FACTOR; k < end; k++) {
          if (below.low[k]! < low) low = below.low[k]!;
          if (below.high[k]! > high) high = below.high[k]!;
        }
        level.low[i] = low;
        level.high[i] = high;
      }
      this.#levels.push(level);
      below = level;
    }
  }

  /** The lowest and highest value from `from` up to, but without, `to`. */
  of(from: number, to: number): [low: number, high: number] {
    let [low, high] = [Infinity, -Infinity];
    let [first, end] = [from, to];
    let level: Level = { low: this.#values, high: this.#values };
    const take = (k: number) => {
      if (level.low[k]! < low) low = level.low[k]!;
      if (level.high[k]! > high) high = level.high[k]!;
    };
    for (let depth = 0; first < end; depth++) {
      const next = this.#levels[depth];
      while (first < end && (first % FACTOR !== 0 || !next)) take(first++);
      while (end > first && end % FACTOR !== 0) take(--end);
      if (!next) break;
      [first, end] = [first / FACTOR, end / FACTOR];
      level = next;
    }
    return [low, high];
  }
}

const trees = new WeakMap<Float64Array, Extremes>();

export function extremesOf(values: Float64Array): Extremes {
  const known = trees.get(values);
  if (known) return known;
  const tree = new Extremes(values);
  trees.set(values, tree);
  return tree;
}

/** The columns of a screen: where each begins on the axis, and one end more. */
export type ColumnEdges = Float64Array;

/**
 * The points to draw, as x, y, x, y and so on. `x` rises from `first` up to, but
 * without, `last`. The points beside the screen are kept for the lines that
 * leave it.
 */
export function thin(
  x: Float64Array,
  y: Float64Array,
  edges: ColumnEdges,
  first = 0,
  last = x.length,
): Float64Array {
  const from = Math.max(first, indexAt(x, edges[0]!, first, last) - 1);
  const to = Math.min(last, indexAt(x, edges[edges.length - 1]!, first, last) + 1);
  const columns = edges.length - 1;
  if (to - from <= 4 * columns) {
    const all = new Float64Array(Math.max(0, 2 * (to - from)));
    for (let i = from; i < to; i++) {
      all[2 * (i - from)] = x[i]!;
      all[2 * (i - from) + 1] = y[i]!;
    }
    return all;
  }
  const tree = extremesOf(y);
  const kept = new Float64Array(8 * (columns + 2));
  let size = 0;
  const keep = (at: number, value: number) => {
    kept[size++] = at;
    kept[size++] = value;
  };
  let start = from;
  for (let column = 0; column < columns; column++) {
    const end = column === columns - 1 ? to : indexAt(x, edges[column + 1]!, start, to);
    if (end === start) continue;
    keep(x[start]!, y[start]!);
    const [low, high] = tree.of(start, end);
    if (low <= high && end - start > 1) {
      const middle = x[(start + end) >> 1]!;
      keep(middle, low);
      keep(middle, high);
    }
    if (end - start > 1) keep(x[end - 1]!, y[end - 1]!);
    start = end;
  }
  return kept.slice(0, size);
}
