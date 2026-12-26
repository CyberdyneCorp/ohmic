/**
 * Equal time steps from the unequal ones of the simulator.
 *
 * Between two points runs the cubic through them and their outer neighbours,
 * whose error on a smooth signal falls with the fourth power of the step h: at
 * most 0.0235 h^4 times the fourth derivative, or 36.5 / n^4 of the amplitude
 * of a sine that has n points in a period. The first and the last interval have
 * a parabola instead. Next to a corner or a sudden change of the step length
 * the curvature of only the smoother side counts, so edges do not ring.
 *
 * Nothing is filtered: what a signal has above half the new sampling rate folds
 * back. For ideal edges that is about 1 / (number of samples) of their height.
 */

/** A curvature that exceeds the one at the other end by more than this may be a corner. */
const CORNER = 8;
/** A neighbour that is this much nearer than the interval is long says little about it. */
const SUDDEN = 4;

/** The points around an interval, which lies between the third and the fourth. */
type Stencil = readonly [number, number, number, number, number, number];

/** The second divided difference of three points: half the curvature. 0 beyond the ends. */
function bend(x: Float64Array, y: Float64Array, a: number, b: number, c: number): number {
  if (a < 0 || c >= x.length) return 0;
  const left = (y[b]! - y[a]!) / (x[b]! - x[a]!);
  const right = (y[c]! - y[b]!) / (x[c]! - x[b]!);
  return (right - left) / (x[c]! - x[a]!);
}

/**
 * Whether `near` is a corner, seen from an interval whose other end has the
 * curvature `other`. Where a smooth curve changes from left to right bends, one
 * end is flat as well, but the curvature goes on growing `beyond` the interval.
 */
const isCorner = (near: number, other: number, beyond: number) =>
  Math.abs(near) > CORNER * Math.abs(other) && beyond / near < 0.5;

/** The value at `at`, between the points `c` and `d`. */
function between(
  x: Float64Array,
  y: Float64Array,
  [a, b, c, d, e, f]: Stencil,
  at: number,
): number {
  const step = x[d]! - x[c]!;
  if (!(step > 0)) return y[d]!;
  const line = y[c]! + ((y[d]! - y[c]!) * (at - x[c]!)) / step;
  const hasLeft = b >= 0 && step <= SUDDEN * (x[c]! - x[b]!);
  const hasRight = e < x.length && step <= SUDDEN * (x[e]! - x[d]!);
  const left = hasLeft ? bend(x, y, b, c, d) : 0;
  const right = hasRight ? bend(x, y, c, d, e) : 0;
  const goodLeft = hasLeft && !isCorner(left, right, bend(x, y, a, b, c));
  const goodRight = hasRight && !isCorner(right, left, bend(x, y, d, e, f));
  const product = (at - x[c]!) * (at - x[d]!);
  if (!goodLeft) return goodRight ? line + product * right : line;
  if (!goodRight) return line + product * left;
  const share = (at - x[b]!) / (x[e]! - x[b]!);
  return line + product * (left + (right - left) * share);
}

/** `size` equal steps from `from` up to, but without, `to`. */
export function resample(
  x: Float64Array,
  y: Float64Array,
  from: number,
  to: number,
  size: number,
): Float64Array {
  const samples = new Float64Array(size);
  const step = (to - from) / size;
  const last = x.length - 1;
  let left = 0;
  for (let i = 0; i < size; i++) {
    const at = from + i * step;
    while (left < last - 1 && x[left + 1]! <= at) left++;
    if (at <= x[0]! || last < 1) samples[i] = y[0] ?? NaN;
    else if (at >= x[last]!) samples[i] = y[last]!;
    else samples[i] = between(x, y, [left - 2, left - 1, left, left + 1, left + 2, left + 3], at);
  }
  return samples;
}

/**
 * An estimate of the RMS error of `resample`: every point is predicted from its
 * neighbours, and the misses are divided by four. A left-out point doubles the
 * step, which makes the error of the cubic seven times as large and that of a
 * straight line four times, so smooth signals do better than the estimate.
 */
export function resamplingError(x: Float64Array, y: Float64Array, from: number, to: number): number {
  let [sum, time] = [0, 0];
  // Some of the points are enough for an estimate when there are very many.
  const stride = Math.ceil(x.length / 100_000);
  for (let i = 1; i < x.length - 1; i += stride) {
    if (x[i]! <= from || x[i]! >= to) continue;
    const miss = between(x, y, [i - 3, i - 2, i - 1, i + 1, i + 2, i + 3], x[i]!) - y[i]!;
    const weight = (x[i + 1]! - x[i - 1]!) / 2;
    sum += miss * miss * weight;
    time += weight;
  }
  return time > 0 ? Math.sqrt(sum / time) / 4 : 0;
}
