/** Where a waveform passes a level. */

export interface Crossings {
  rising: number[];
  falling: number[];
}

/**
 * The places where straight lines between the points cross `level`. A crossing
 * counts once the waveform goes `band` beyond the level, so that noise and
 * ringing around it count once.
 */
export function crossings(
  x: Float64Array,
  y: Float64Array,
  level: number,
  band: number,
): Crossings {
  const found: Crossings = { rising: [], falling: [] };
  // Above or below, once it is known; and the crossing that waits for the band.
  let side = 0;
  let waiting = NaN;
  for (let i = 0; i < y.length; i++) {
    const value = y[i]! - level;
    const before = i > 0 ? y[i - 1]! - level : value;
    if (i > 0 && before < 0 !== value < 0) {
      waiting = x[i - 1]! + ((x[i]! - x[i - 1]!) * before) / (before - value);
    }
    const next = value >= band ? 1 : value <= -band ? -1 : side;
    if (next !== side && side !== 0) {
      const list = next > 0 ? found.rising : found.falling;
      if (Number.isFinite(waiting)) list.push(waiting);
    }
    side = next;
  }
  return found;
}

/** The index of the first point at or after `at`, or the length. */
export function indexAt(x: Float64Array, at: number, from = 0, to = x.length): number {
  let [low, high] = [from, to];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (x[middle]! < at) low = middle + 1;
    else high = middle;
  }
  return low;
}

/** The value on the straight line between the points around `at`; NaN outside. */
export function valueAt(
  x: Float64Array,
  y: Float64Array,
  at: number,
  from = 0,
  to = x.length,
): number {
  const right = indexAt(x, at, from, to);
  if (right >= to) return NaN;
  if (x[right] === at) return y[right]!;
  if (right <= from) return NaN;
  const [left, step] = [right - 1, x[right]! - x[right - 1]!];
  return y[left]! + ((y[right]! - y[left]!) * (at - x[left]!)) / step;
}

export interface Piece {
  x: Float64Array;
  y: Float64Array;
}

/** The part from `from` to `to`, with interpolated points at both ends. */
export function cut(x: Float64Array, y: Float64Array, from: number, to: number): Piece {
  const length = x.length;
  if (length === 0 || (from <= x[0]! && to >= x[length - 1]!)) return { x, y };
  const first = indexAt(x, from);
  const last = Math.max(first, indexAt(x, to));
  // Without an end point when it would repeat a point or lie outside.
  const head = first > 0 && first < length && x[first] !== from ? 1 : 0;
  const tail = last < length && last > 0 ? 1 : 0;
  const size = head + last - first + tail;
  const piece = { x: new Float64Array(size), y: new Float64Array(size) };
  piece.x.set(x.subarray(first, last), head);
  piece.y.set(y.subarray(first, last), head);
  if (head) [piece.x[0], piece.y[0]] = [from, valueAt(x, y, from)];
  if (tail) [piece.x[size - 1], piece.y[size - 1]] = [to, valueAt(x, y, to)];
  return piece;
}
