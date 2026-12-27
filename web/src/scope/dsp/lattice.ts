/** Finds the grid that scattered points were taken from, with the places that are empty. */

import { fromPolar, type Point, toPolar } from "./smith";

/** Equal steps. */
export interface Steps {
  first: number;
  step: number;
  count: number;
}

export interface Lattice {
  /** Whether `u` is the magnitude and `v` the angle in degrees, or the real and imaginary part. */
  polar: boolean;
  u: Steps;
  v: Steps;
  /** Whether the last angle is next to the first one. */
  closed: boolean;
  /** The number of the point at each place, `v` fastest, or -1 where there is none. */
  points: Int32Array;
}

/** Shares of a step by which a value may miss its place. */
const OFF = 1e-3;
/** Values closer than this are the same. */
const SAME = 1e-7;
/** Degrees between neighbours beyond which nothing is known of what lies between them. */
const WIDEST = 120;
const MOST_PLACES = 1e6;
/** Up to this many times closer, lines are looked for that have no point at all. */
const MOST_FINER = 4;

/** How many times closer the lines are than those with points. */
interface Finer {
  u: number;
  v: number;
}

function divided<Kind extends Steps & { closed?: boolean }>(steps: Kind, by: number): Kind {
  const { step, count, closed } = steps;
  return { ...steps, step: step / by, count: closed ? count * by : (count - 1) * by + 1 };
}

function distinct(values: number[], same: number): number[] {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted.filter((value, i) => i === 0 || value - sorted[i - 1]! > same);
}

/** The steps through rising values, some of which may be missing. */
function stepsThrough(values: number[]): Steps | null {
  const [first = 0] = values;
  if (values.length < 2) return values.length === 1 ? { first, step: 1, count: 1 } : null;
  const size = values[values.length - 1]! - first;
  const least = values.slice(1).reduce((least, value, i) => Math.min(least, value - values[i]!), Infinity);
  const count = Math.round(size / least);
  const step = size / count;
  const fits = values.every((value) => {
    const place = (value - first) / step;
    return Math.abs(place - Math.round(place)) < OFF;
  });
  return fits ? { first, step, count: count + 1 } : null;
}

/** The same around a circle: finds where the angles begin. */
function anglesThrough(degrees: number[]): (Steps & { closed: boolean }) | null {
  const turned = degrees.map((angle) => {
    const positive = ((angle % 360) + 360) % 360;
    return 360 - positive < 360 * SAME ? 0 : positive;
  });
  const angles = distinct(turned, 360 * SAME);
  const gaps = angles.map((angle, i) => (i === 0 ? angle + 360 - angles[angles.length - 1]! : angle - angles[i - 1]!));
  // Between the end and the start, the gap may be larger or smaller than a step.
  for (const gap of [Math.max(...gaps), Math.min(...gaps)]) {
    const start = gaps.indexOf(gap);
    const steps = stepsThrough([...angles.slice(start), ...angles.slice(0, start).map((angle) => angle + 360)]);
    if (!steps) continue;
    // Up to two angles that are missing at the seam belong to a full turn.
    const around = Math.round(360 / steps.step);
    const isWhole = Math.abs(around * steps.step - 360) < OFF * steps.step;
    const closed = isWhole && around > 2 && around - steps.count <= 2;
    return { ...steps, count: closed ? around : steps.count, closed };
  }
  return null;
}

function rectangular(places: Point[], finer: Finer): Lattice | null {
  const across = stepsThrough(distinct(places.map(({ re }) => re), SAME));
  const down = stepsThrough(distinct(places.map(({ im }) => im), SAME));
  if (!across || !down) return null;
  const [u, v] = [divided(across, finer.u), divided(down, finer.v)];
  if (u.count * v.count > MOST_PLACES) return null;
  const points = new Int32Array(u.count * v.count).fill(-1);
  places.forEach(({ re, im }, point) => {
    points[nearest(u, re) * v.count + nearest(v, im)] = point;
  });
  return { polar: false, u, v, closed: false, points };
}

function polar(places: Point[], finer: Finer): Lattice | null {
  const all = places.map(toPolar);
  const sizes = stepsThrough(distinct(all.map(({ magnitude }) => magnitude), SAME));
  const around = all.filter(({ magnitude }) => magnitude > SAME);
  const angles = anglesThrough(around.map(({ degrees }) => degrees));
  if (!sizes || !angles) return null;
  const [u, v] = [divided(sizes, finer.u), divided(angles, finer.v)];
  if (u.count * v.count > MOST_PLACES || (v.count > 1 && v.step > WIDEST)) return null;
  const points = new Int32Array(u.count * v.count).fill(-1);
  all.forEach(({ magnitude, degrees }, point) => {
    // The center has every angle.
    if (magnitude <= SAME) points.fill(point, 0, v.count);
    else points[nearest(u, magnitude) * v.count + (nearest(v, angleFrom(v, degrees)) % v.count)] = point;
  });
  return { polar: true, u, v, closed: v.closed, points };
}

const nearest = ({ first, step }: Steps, value: number) => Math.round((value - first) / step);

/** The same angle within a turn from the first one on. */
function angleFrom({ first, step }: Steps, degrees: number): number {
  const beyond = (((degrees - first) % 360) + 360) % 360;
  return first + (beyond > 360 - OFF * step ? beyond - 360 : beyond);
}

/**
 * The grid with fewer empty places, or `null` when the points are on none.
 *
 * `numbers` are those of the points in the order of the whole grid, `v` fastest, and `failed` tells how many
 * points are missing. They show lines of the grid on which no point was solved.
 */
export function latticeOf(places: Point[], numbers?: ArrayLike<number>, failed = 0): Lattice | null {
  const [square, round] = [rectangular(places, { u: 1, v: 1 }), polar(places, { u: 1, v: 1 })];
  const isRound = round !== null && !(square && square.points.length <= round.points.length);
  const widest = isRound ? round : square;
  if (!widest || !numbers || failed === 0) return widest;
  const finer = (u: number, v: number) => (isRound ? polar : rectangular)(places, { u, v });
  const v = finerAlong(widest, numbers);
  const start = finer(1, v);
  const between = numbers[places.length - 1]! - numbers[0]! + 1 - places.length;
  if (!start || start.u.count === 1 || start.v.count === 1) return start;
  if (between <= emptyPlaces(start).length) return start;
  // As many lines as the missing numbers can fill. Those before the first point and after the last one are not
  // among them, so a corner may be missing from the count.
  const more = Array.from({ length: MOST_FINER - 1 }, (_, i) => finer(i + 2, v)).filter((lattice) => lattice !== null);
  const fits = (most: number) => (lattice: Lattice) => emptyPlaces(lattice).length <= most;
  return more.findLast(fits(between)) ?? more.find(fits(failed)) ?? start;
}

/** How many steps of the grid lie between points that seem to be neighbours on a line. */
function finerAlong({ points, v }: Lattice, numbers: ArrayLike<number>): number {
  let least = Infinity;
  points.forEach((point, at) => {
    const next = (at + 1) % v.count === 0 ? -1 : points[at + 1]!;
    // The center is one point for all angles.
    if (point < 0 || next < 0 || next === point) return;
    least = Math.min(least, Math.abs(numbers[next]! - numbers[point]!));
  });
  return Number.isFinite(least) ? least : 1;
}

/** Where a place in steps from the first corner lies on the chart. */
export function placeAt({ polar, u, v }: Lattice, i: number, j: number): Point {
  const [a, b] = [u.first + i * u.step, v.first + j * v.step];
  return polar ? fromPolar(a, b) : { re: a, im: b };
}

/** The steps from the first corner to a place on the chart. */
export function stepsTo({ polar, u, v }: Lattice, place: Point): { i: number; j: number } {
  if (!polar) return { i: (place.re - u.first) / u.step, j: (place.im - v.first) / v.step };
  const { magnitude, degrees } = toPolar(place);
  return { i: (magnitude - u.first) / u.step, j: (angleFrom(v, degrees) - v.first) / v.step };
}

/** Whether any four neighbours of the grid all have a point. Lines need them around. */
export function hasCell({ points, u, v, closed }: Lattice): boolean {
  const has = (i: number, j: number) => i < u.count && (closed || j < v.count) && points[i * v.count + (j % v.count)]! >= 0;
  return points.some((_, at) => {
    const [i, j] = [Math.floor(at / v.count), at % v.count];
    return has(i, j) && has(i, j + 1) && has(i + 1, j) && has(i + 1, j + 1);
  });
}

/** Places on the chart where the grid has no point. */
export function emptyPlaces(lattice: Lattice): Point[] {
  const { points, v } = lattice;
  const places: Point[] = [];
  points.forEach((point, index) => {
    if (point >= 0) return;
    const place = placeAt(lattice, Math.floor(index / v.count), index % v.count);
    if (Math.hypot(place.re, place.im) <= 1 + SAME) places.push(place);
  });
  return places;
}
