/** Buses and digital signals: values one after the other, with their text where it fits. */

import { indexAt } from "../dsp/crossings";
import { OPEN, UNKNOWN, writeStates, ZERO } from "../dsp/states";
import { type Axis, shareAt } from "../model/axis";
import type { Trace } from "../views/plot";
import { CHARACTER } from "./layout";
import { plate, write } from "./pen";
import { type Theme, traceColour } from "./theme";

/** Where a signal lies on the screen: `low` is the height of a 0 and `high` that of a 1. */
export interface Lane {
  left: number;
  right: number;
  low: number;
  high: number;
}

/** Pixels in which the edges of a bus cross. */
const SLOPE = 3;
/** Values that take fewer pixels are drawn as a block. */
const NARROW = 3;
/** The least height of a lane for a text. */
const TEXT_HEIGHT = 10;

/** A stretch of the screen with one value, or with too many of them to tell apart. */
export interface Piece {
  from: number;
  to: number;
  /** The number of the value, or `null` for many. */
  index: number | null;
}

/**
 * What to draw between two places. The time depends on the width and hardly on the number of
 * values, since narrow ones are skipped by searching.
 */
export function piecesOf(times: Float64Array, end: number, axis: Axis, { left, right }: Pick<Lane, "left" | "right">): Piece[] {
  const width = right - left;
  const x = (time: number) => left + width * shareAt(axis, time);
  const timeAt = (place: number) => axis.low + ((axis.high - axis.low) * (place - left)) / width;
  const pieces: Piece[] = [];
  const last = Math.min(right, x(end));
  let index = Math.max(0, indexAt(times, axis.low) - (times[indexAt(times, axis.low)] === axis.low ? 0 : 1));
  while (index < times.length) {
    const from = Math.max(left, x(times[index]!));
    if (from > last) break;
    const to = index + 1 < times.length ? Math.min(last, x(times[index + 1]!)) : last;
    if (to - from >= NARROW || to === last) {
      pieces.push({ from, to, index });
      index++;
      continue;
    }
    const next = Math.max(index + 1, indexAt(times, timeAt(from + NARROW), index + 1));
    const stop = Math.min(last, next < times.length ? x(times[next]!) : last);
    const before = pieces[pieces.length - 1];
    // The last of the narrow ones may be a long one, which begins here.
    const begin = next - 1 > index && stop - x(times[next - 1]!) >= NARROW ? next - 1 : next;
    const until = begin === next ? stop : x(times[begin]!);
    if (before?.index === null) before.to = until;
    else pieces.push({ from, to: until, index: null });
    index = begin;
  }
  return pieces;
}

export function paintDigital(
  context: CanvasRenderingContext2D,
  theme: Theme,
  trace: Trace,
  axis: Axis,
  lane: Lane,
  stroke: (path: Path2D) => void,
): void {
  const { states, radix, bit } = trace.digital!;
  const end = trace.x[trace.x.length - 1] ?? 0;
  const pieces = piecesOf(states.times, end, axis, lane);
  const isBus = states.width > 1;
  const colour = traceColour(theme, trace.channel, trace.tone, trace.strong);
  const block = (from: number, to: number, alpha: number) => {
    context.globalAlpha = alpha;
    context.fillStyle = colour;
    context.fillRect(from, lane.high, Math.max(1, to - from), lane.low - lane.high);
    context.globalAlpha = 1;
  };
  const outline = new Path2D();
  const middle = (lane.low + lane.high) / 2;
  /** Where the line of the piece before ended, for one bit. */
  let height: number | null = null;
  for (const { from, to, index } of pieces) {
    if (index === null) {
      block(from, to, 0.55);
      height = null;
      continue;
    }
    const value = states.value(index);
    if (value.includes(UNKNOWN)) block(from, to, 0.28);
    if (isBus) hexagon(outline, from, to, value.every((state) => state === OPEN), lane);
    else height = level(outline, from, to, value[0]!, lane, height);
  }
  stroke(outline);
  if (lane.low - lane.high < TEXT_HEIGHT) return;
  context.fillStyle = theme.ink;
  for (const { from, to, index } of pieces) {
    if (index === null) continue;
    const value = states.value(index);
    const plain = !isBus && value[0] !== UNKNOWN && value[0] !== OPEN;
    const text = plain ? "" : writeStates(value, radix);
    if (text !== "" && text.length * CHARACTER + 2 * SLOPE + 2 <= to - from) {
      const isOpen = value.every((state) => state === OPEN);
      // The line of an open signal goes through the middle, where the text is.
      if (isOpen) plate(context, theme, text, (from + to) / 2, middle, theme.ink, "center");
      else write(context, text, (from + to) / 2, middle, "center");
    }
  }
  if (bit) plate(context, theme, bit, lane.left + 5, middle, theme.soft);
}

function hexagon(path: Path2D, from: number, to: number, isOpen: boolean, { low, high }: Lane): void {
  const middle = (low + high) / 2;
  if (isOpen) {
    path.moveTo(from, middle);
    path.lineTo(to, middle);
    return;
  }
  const slope = Math.min(SLOPE, (to - from) / 2);
  path.moveTo(from, middle);
  path.lineTo(from + slope, high);
  path.lineTo(to - slope, high);
  path.lineTo(to, middle);
  path.lineTo(to - slope, low);
  path.lineTo(from + slope, low);
  path.closePath();
}

/** The line of one bit. An unknown one has both levels, an open one is in the middle. */
function level(path: Path2D, from: number, to: number, state: number, { low, high }: Lane, before: number | null): number | null {
  if (state === UNKNOWN) {
    path.rect(from, high, to - from, low - high);
    return null;
  }
  const height = state === OPEN ? (low + high) / 2 : state === ZERO ? low : high;
  if (before === null) path.moveTo(from, height);
  else path.lineTo(from, height);
  path.lineTo(to, height);
  return height;
}
