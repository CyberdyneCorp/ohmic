/**
 * A smooth surface through the values on a grid. Each cell between four known
 * points is a cubic Hermite patch, whose slopes come from the neighbours. A cell
 * that lacks one of its points stays empty, and so do all cells when the points
 * are too few to determine a surface.
 */

import { type Lattice, placeAt, stepsTo } from "./lattice";
import type { Point } from "./smith";

export interface Surface {
  lattice: Lattice;
  /** Whether the points tell enough for values between them. */
  isDetermined: boolean;
  /** The value at a place in steps from the first corner; NaN where nothing is known. */
  at(i: number, j: number): number;
}

/** Distances in steps below which a place is on a point or on the edge. */
const NEAR = 1e-6;

function pointsOf(lattice: Lattice): Point[] {
  const { points, v } = lattice;
  const places = Array.from(points, (point, at) => (point < 0 ? null : placeAt(lattice, Math.floor(at / v.count), at % v.count)));
  return places.filter((place) => place !== null);
}

/** What must be left of a term, on average, when those before it are taken out. All terms are at most 1. */
const INDEPENDENT = 1e-6;

/**
 * Whether the points of a grid determine a surface with a top, `a + b x + c y + d x² + e x y + f y²`. They do not
 * when all lie on one conic, such as a circle or two lines, as any five points do. Adding that conic to the
 * surface then changes no value at the points, but moves the lines between them.
 */
export function isDetermined(lattice: Lattice): boolean {
  const places = pointsOf(lattice);
  const scaled = (values: number[]) => {
    const low = values.reduce((least, value) => Math.min(least, value), Infinity);
    const high = values.reduce((most, value) => Math.max(most, value), -Infinity);
    return values.map((value) => (high > low ? (2 * value - low - high) / (high - low) : 0));
  };
  const [x, y] = [scaled(places.map(({ re }) => re)), scaled(places.map(({ im }) => im))];
  const terms = [x.map(() => 1), x, y, x.map((a) => a * a), x.map((a, i) => a * y[i]!), y.map((b) => b * b)];
  const dot = (a: number[], b: number[]) => a.reduce((sum, value, i) => sum + value * b[i]!, 0);
  // Gram and Schmidt: what each term has beyond those before it.
  const known: number[][] = [];
  for (const term of terms) {
    const rest = known.reduce((rest, one) => {
      const share = dot(rest, one);
      return rest.map((value, i) => value - share * one[i]!);
    }, term);
    const size = Math.sqrt(dot(rest, rest));
    if (!(size > INDEPENDENT * Math.sqrt(places.length))) return false;
    known.push(rest.map((value) => value / size));
  }
  return true;
}

/** The slope in the middle, for one step, from values up to two steps away. */
function slope(at: (offset: number) => number): number {
  const [before, here, after] = [at(-1), at(0), at(1)];
  if (!Number.isNaN(before) && !Number.isNaN(after)) return (after - before) / 2;
  const side = Number.isNaN(after) ? -1 : 1;
  const [near, far] = [at(side), at(2 * side)];
  if (Number.isNaN(near)) return 0;
  // The parabola through three points, or the line through two.
  return side * (Number.isNaN(far) ? near - here : (4 * near - far - 3 * here) / 2);
}

/** From `a` to `b`, with their slopes. */
function hermite(a: number, slopeA: number, b: number, slopeB: number, t: number): number {
  // On a point the other one does not count, even if nothing is known there.
  if (t === 0) return a;
  if (t === 1) return b;
  const [rest, both] = [1 - t, t * (1 - t)];
  return a * rest * rest * (1 + 2 * t) + b * t * t * (3 - 2 * t) + both * (slopeA * rest - slopeB * t);
}

/** `values` has one number for each point; NaN for those without a value. */
export function surfaceOf(lattice: Lattice, values: Float64Array): Surface {
  const { u, v, closed, points } = lattice;
  const width = v.count;
  const nodes = Float64Array.from(points, (point) => values[point] ?? NaN);
  const nodeAt = (grid: Float64Array, i: number, j: number): number => {
    const column = closed ? (j + width) % width : j;
    return i < 0 || i >= u.count || column < 0 || column >= width ? NaN : grid[i * width + column]!;
  };
  const slopes = (grid: Float64Array, down: 0 | 1) =>
    grid.map((value, index) => {
      const [i, j] = [Math.floor(index / width), index % width];
      return Number.isNaN(value) ? NaN : slope((k) => nodeAt(grid, i + k * down, j + k * (1 - down)));
    });
  const [alongU, alongV] = [slopes(nodes, 1), slopes(nodes, 0)];
  const twist = slopes(alongV, 1);
  // Between the points, the surface goes neither above the highest nor below the lowest one.
  const known = nodes.filter((value) => !Number.isNaN(value));
  const low = known.reduce((least, value) => Math.min(least, value), Infinity);
  const high = known.reduce((most, value) => Math.max(most, value), -Infinity);
  const lastColumn = closed ? width : width - 1;
  const isKnown = isDetermined(lattice);

  function at(i: number, j: number): number {
    const [nodeI, nodeJ] = [Math.round(i), Math.round(j)];
    if (Math.abs(i - nodeI) < NEAR && Math.abs(j - nodeJ) < NEAR) return nodeAt(nodes, nodeI, nodeJ);
    if (!isKnown || i < -NEAR || j < -NEAR || i > u.count - 1 + NEAR || j > lastColumn + NEAR) return NaN;
    const row = Math.max(0, Math.min(u.count - 2, Math.floor(i)));
    const column = Math.max(0, Math.min(lastColumn - 1, Math.floor(j)));
    const [s, t] = [i - row, j - column];
    const across = (value: Float64Array, slope: Float64Array, line: number) =>
      hermite(
        nodeAt(value, line, column),
        nodeAt(slope, line, column),
        nodeAt(value, line, column + 1),
        nodeAt(slope, line, column + 1),
        t,
      );
    const value = hermite(
      across(nodes, alongV, row),
      across(alongU, twist, row),
      across(nodes, alongV, row + 1),
      across(alongU, twist, row + 1),
      s,
    );
    return Math.max(low, Math.min(high, value));
  }
  return { lattice, isDetermined: isKnown, at };
}

export function valueOn({ lattice, at }: Surface, place: Point): number {
  const { i, j } = stepsTo(lattice, place);
  return at(i, j);
}
