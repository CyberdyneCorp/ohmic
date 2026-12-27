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

function rectangular(places: Point[]): Lattice | null {
  const u = stepsThrough(distinct(places.map(({ re }) => re), SAME));
  const v = stepsThrough(distinct(places.map(({ im }) => im), SAME));
  if (!u || !v || u.count * v.count > MOST_PLACES) return null;
  const points = new Int32Array(u.count * v.count).fill(-1);
  places.forEach(({ re, im }, point) => {
    points[nearest(u, re) * v.count + nearest(v, im)] = point;
  });
  return { polar: false, u, v, closed: false, points };
}

function polar(places: Point[]): Lattice | null {
  const all = places.map(toPolar);
  const u = stepsThrough(distinct(all.map(({ magnitude }) => magnitude), SAME));
  const around = all.filter(({ magnitude }) => magnitude > SAME);
  const v = anglesThrough(around.map(({ degrees }) => degrees));
  if (!u || !v || u.count * v.count > MOST_PLACES || (v.count > 1 && v.step > WIDEST)) return null;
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

/** The grid with fewer empty places, or `null` when the points are on none. */
export function latticeOf(places: Point[]): Lattice | null {
  const found = [rectangular(places), polar(places)].filter((lattice) => lattice !== null);
  return found.reduce<Lattice | null>(
    (best, next) => (best && best.points.length <= next.points.length ? best : next),
    null,
  );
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
