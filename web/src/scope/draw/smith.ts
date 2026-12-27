/** Draws Smith charts. */

import { type Point, reflectionOf } from "../dsp/smith";
import type { ContourSet, Peak, SmithPlot, Trace } from "../views/plot";
import { CHARACTER, label, type Layout, planeScale, type Rect } from "./layout";
import { plate, within, write } from "./pen";
import { type Theme, traceColour } from "./theme";

/** What moves with the pointer or the marker. */
export interface ChartOverlay {
  /** A place that is read. */
  place?: Point | null;
  /** The marker, which stays. */
  marker?: Point | null;
  /** Below the chart: the reflection coefficient and the impedance of the place. */
  notes?: string[];
}

type Scale = (value: number) => number;

interface Chart {
  context: CanvasRenderingContext2D;
  theme: Theme;
  area: Rect;
  x: Scale;
  y: Scale;
  /** Pixels from the middle to the rim. */
  radius: number;
  /** Texts that others must not cover. */
  taken: Rect[];
  /** Places that have a text already. */
  named: { text: string; x: number; y: number }[];
}

/** Multiples of the reference with a circle: always, and with enough room. */
const COARSE = [0.2, 0.5, 1, 2, 5];
const FINE = [0.1, 0.2, 0.3, 0.5, 0.7, 1, 1.5, 2, 3, 5, 10, 20];
const ENOUGH = 450;
const TURN = 2 * Math.PI;

export function paintSmith(
  context: CanvasRenderingContext2D,
  theme: Theme,
  plot: SmithPlot,
  { area, notes }: Layout,
  overlay: ChartOverlay,
  curve: (trace: Trace, x: Scale, y: Scale) => void,
): void {
  const [across, down] = planeScale(plot, area);
  const [x, y] = [across.at, down.at];
  const chart: Chart = { context, theme, area, x, y, radius: x(1) - x(0), taken: [], named: [] };
  within(context, area, () => {
    const values = chart.radius > ENOUGH ? FINE : COARSE;
    grid(chart, values);
    points(chart, plot);
    for (const set of plot.sets) lines(chart, set);
    for (const trace of plot.traces) curve(trace, x, y);
    for (const peak of plot.peaks) symbol(chart, peak);
    if (overlay.marker) marker(chart, overlay.marker);
    // The best values are the most important texts, so they get their places first.
    for (const peak of plot.peaks.toReversed()) peakText(chart, peak);
    for (const set of plot.sets) levelTexts(chart, set);
    gridTexts(chart, plot.reference, values);
    if (overlay.place) cross(chart, overlay.place);
  });
  const { reference } = plot;
  const middle = reference === null ? "Middle: z0 of the port" : `Middle: ${label(reference, "Ω")}`;
  context.fillStyle = theme.soft;
  (overlay.notes?.length ? overlay.notes : [middle]).forEach((text, line) => {
    write(context, text, notes.x, notes.y + 18 * line);
  });
}

// The chart itself

function grid({ context, theme, x, y, radius }: Chart, values: number[]): void {
  const circle = (re: number, im: number, size: number) => {
    context.moveTo(x(re) + size * radius, y(im));
    context.arc(x(re), y(im), size * radius, 0, TURN);
  };
  context.save();
  context.lineWidth = 1;
  context.strokeStyle = theme.axis;
  context.beginPath();
  circle(0, 0, 1);
  context.stroke();
  context.clip();
  context.strokeStyle = theme.grid;
  context.beginPath();
  for (const value of values) {
    circle(value / (1 + value), 0, 1 / (1 + value));
    circle(1, 1 / value, 1 / value);
    circle(1, -1 / value, 1 / value);
  }
  context.stroke();
  context.strokeStyle = theme.axis;
  context.beginPath();
  context.moveTo(x(-1), y(0));
  context.lineTo(x(1), y(0));
  context.stroke();
  context.restore();
}

/** Resistances along the middle, reactances along the rim. */
function gridTexts(chart: Chart, reference: number | null, values: number[]): void {
  const { theme } = chart;
  const text = (value: number) => (reference === null ? String(value) : label(value * reference, ""));
  const put = (value: string, { re, im }: Point, shift: Point) => {
    const at = { x: chart.x(re) + shift.re, y: chart.y(im) + shift.im };
    place(chart, value, [at], theme.soft);
  };
  for (const value of values) {
    put(text(value), reflectionOf(value, 0, 1), { re: 0, im: 9 });
    for (const sign of [1, -1]) {
      const at = reflectionOf(0, sign * value, 1);
      // A little inside of the rim, where the chart always is.
      put(`${sign < 0 ? "−" : ""}j${text(value)}`, at, { re: -20 * at.re, im: 12 * at.im });
    }
  }
}

// What was simulated

function points({ context, theme, x, y, taken }: Chart, plot: SmithPlot): void {
  context.fillStyle = theme.soft;
  context.beginPath();
  for (const { re, im } of plot.points) {
    context.moveTo(x(re) + 1.5, y(im));
    context.arc(x(re), y(im), 1.5, 0, TURN);
  }
  context.fill();
  context.strokeStyle = theme.cursor;
  context.lineWidth = 1.5;
  context.beginPath();
  for (const { re, im } of plot.holes) {
    const [left, top] = [x(re), y(im)];
    context.moveTo(left - 4, top - 4);
    context.lineTo(left + 4, top + 4);
    context.moveTo(left - 4, top + 4);
    context.lineTo(left + 4, top - 4);
    taken.push({ left: left - 4, top: top - 4, width: 8, height: 8 });
  }
  context.stroke();
}

/** From bright at the highest level to dim at the lowest one. */
const toneOf = (index: number, count: number) => 1 - (0.7 * index) / Math.max(1, count - 1);

function lines({ context, theme, x, y }: Chart, { channel, dashed, contours }: ContourSet): void {
  context.setLineDash(dashed ? [7, 4] : []);
  context.lineWidth = 1.75;
  contours.forEach(({ lines }, index) => {
    context.strokeStyle = traceColour(theme, channel, toneOf(index, contours.length), index === 0);
    context.beginPath();
    for (const line of lines) {
      line.x.forEach((re, i) => {
        if (i === 0) context.moveTo(x(re), y(line.y[i]!));
        else context.lineTo(x(re), y(line.y[i]!));
      });
    }
    context.stroke();
  });
  context.setLineDash([]);
}

/** Pixels that a line needs for a label. */
const LONG = 70;
const TRIES = 16;

/** One label for each level, on its longest line, where nothing else is in the way. */
function levelTexts(chart: Chart, { channel, contours }: ContourSet): void {
  const { x, y, theme } = chart;
  for (const { level, lines } of contours) {
    const longest = lines
      .map((line) => ({ line, length: lengthOf(line.x, line.y) * chart.radius }))
      .reduce((a, b) => (b.length > a.length ? b : a), { line: null as (typeof lines)[number] | null, length: LONG });
    const { line } = longest;
    if (!line) continue;
    const count = line.x.length;
    const spots = Array.from({ length: TRIES }, (_, i) => {
      const at = Math.floor(((i + 0.5) / TRIES) * count);
      return { x: x(line.x[at]!), y: y(line.y[at]!) };
    });
    place(chart, label(level, "dB"), spots, theme.channels[channel] ?? theme.ink);
  }
}

function lengthOf(x: Float64Array, y: Float64Array): number {
  let length = 0;
  for (let i = 1; i < x.length; i++) length += Math.hypot(x[i]! - x[i - 1]!, y[i]! - y[i - 1]!);
  return length;
}

/** Writes a text at the first of some spots that is free, or not at all. */
function place(chart: Chart, text: string, spots: { x: number; y: number }[], colour: string): void {
  const { context, theme, area, taken } = chart;
  const width = text.length * CHARACTER + 6;
  for (const { x, y } of spots) {
    const rect = { left: x - width / 2, top: y - 8, width, height: 16 };
    const inside =
      rect.left >= area.left &&
      rect.top >= area.top &&
      rect.left + width <= area.left + area.width &&
      rect.top + 16 <= area.top + area.height;
    if (!inside || taken.some((other) => overlap(rect, other))) continue;
    taken.push(rect);
    plate(context, theme, text, x, y, colour, "center");
    return;
  }
}

const overlap = (a: Rect, b: Rect) =>
  a.left < b.left + b.width && b.left < a.left + a.width && a.top < b.top + b.height && b.top < a.top + a.height;

// Places

const SIZE = { strong: 6, other: 4 };

/** A full diamond and an open square, which can be told apart when one lies on the other. */
function symbol({ context, theme, x, y, taken }: Chart, { shape, channel, place, strong }: Peak): void {
  const [left, top] = [x(place.re), y(place.im)];
  const size = strong ? SIZE.strong : SIZE.other;
  const colour = traceColour(theme, channel, 1, strong);
  context.fillStyle = context.strokeStyle = colour;
  context.lineWidth = 2;
  context.beginPath();
  if (shape === "square") {
    context.rect(left - size, top - size, 2 * size, 2 * size);
    context.stroke();
  } else if (shape === "dot") {
    context.arc(left, top, size, 0, TURN);
    context.fill();
  } else {
    context.moveTo(left, top - size);
    context.lineTo(left + size, top);
    context.lineTo(left, top + size);
    context.lineTo(left - size, top);
    context.fill();
  }
  taken.push({ left: left - size, top: top - size, width: 2 * size, height: 2 * size });
}

/** Pixels within which two symbols of a step need only one text. */
const TOGETHER = 20;

/** Beside the symbol, on the side that is free. */
function peakText(chart: Chart, { channel, place: at, text, strong }: Peak): void {
  const { x, y, theme, named } = chart;
  const [left, top] = [x(at.re), y(at.im)];
  const isNamed = named.some((other) => other.text === text && Math.hypot(other.x - left, other.y - top) < TOGETHER);
  if (!text || isNamed) return;
  named.push({ text, x: left, y: top });
  const aside = (text.length * CHARACTER) / 2 + 18;
  const spots = [
    { x: left + aside, y: top },
    { x: left - aside, y: top },
    { x: left, y: top - 23 },
    { x: left, y: top + 23 },
    { x: left + aside, y: top - 23 },
    { x: left + aside, y: top + 23 },
    { x: left - aside, y: top - 23 },
    { x: left - aside, y: top + 23 },
  ];
  place(chart, text, spots, strong ? (theme.channels[channel] ?? theme.ink) : theme.soft);
}

function marker({ context, theme, x, y, taken }: Chart, { re, im }: Point): void {
  const [left, top] = [x(re), y(im)];
  context.strokeStyle = theme.cursor;
  context.lineWidth = 2;
  context.beginPath();
  context.arc(left, top, 8, 0, TURN);
  for (const [a, b] of [[1, 0], [-1, 0], [0, 1], [0, -1]] as const) {
    context.moveTo(left + 4 * a, top + 4 * b);
    context.lineTo(left + 13 * a, top + 13 * b);
  }
  context.stroke();
  taken.push({ left: left - 13, top: top - 13, width: 26, height: 26 });
}

function cross({ context, theme, x, y, area }: Chart, { re, im }: Point): void {
  context.globalAlpha = 0.5;
  context.strokeStyle = theme.soft;
  context.lineWidth = 1;
  context.beginPath();
  context.moveTo(x(re), area.top);
  context.lineTo(x(re), area.top + area.height);
  context.moveTo(area.left, y(im));
  context.lineTo(area.left + area.width, y(im));
  context.stroke();
  context.globalAlpha = 1;
}
