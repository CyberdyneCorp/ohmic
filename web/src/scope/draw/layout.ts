/** Where things lie on the screen, in CSS pixels. */

import type { FlatPlot, Pane, Plot } from "../views/plot";
import { ROWS } from "../model/channels";
import { engineering } from "../../units";

export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export const FONT_SIZE = 12;
const LINE = 18;
/** Width of a character of the code font. */
export const CHARACTER = FONT_SIZE * 0.6;
const BETWEEN = 20;

export interface Legend {
  /** One place for each entry. */
  places: { x: number; y: number }[];
  width: number;
  height: number;
}

/** From the start of an entry to its text, with the coloured square between them. */
export const LEGEND_INDENT = 16;

/** Puts entries behind each other and starts a new line when one is full. */
export function legendLayout(plot: Plot, width: number): Legend {
  let [x, y] = [0, 0];
  const isCompared = plot.kind === "lines" && plot.panes.some(({ traces }) => traces.some(({ kept }) => kept !== undefined));
  const readings = isCompared ? 2 : 1;
  const values = readings * (plot.kind === "lines" ? 14 * plot.panes.length : plot.kind === "smith" ? 14 : 0);
  const places = plot.legend.map(({ text, name }) => {
    // Room for values in place of the usual text, so that nothing moves then.
    const length = Math.max(text.length, name.length + values);
    const size = (length + 1) * CHARACTER + LEGEND_INDENT;
    if (x > 0 && x + size > width) [x, y] = [0, y + LINE];
    const place = { x, y };
    x += size;
    return place;
  });
  return { places, width, height: places.length > 0 ? y + LINE : 0 };
}

/** Fits an entry that starts with its name into a width: the middle of the name goes first, not the values. */
export function fitted(text: string, name: string, width: number): string {
  const room = Math.floor(width / CHARACTER);
  if (text.length <= room) return text;
  const values = text.slice(name.length);
  const kept = room - values.length - 1;
  if (kept < 4) return `${text.slice(0, Math.max(0, room - 1))}…`;
  const end = Math.floor(kept / 2);
  return `${name.slice(0, kept - end)}…${name.slice(name.length - end)}${values}`;
}

export interface Layout {
  legend: Legend;
  /** Where the lines of text about a place on a chart begin. */
  notes: { x: number; y: number };
  /** Around all panes. */
  area: Rect;
  panes: Rect[];
}

/** A column for texts beside a round chart, where there is room for one. */
const ASIDE = 262;

function chartLayout(plot: Plot, width: number, height: number): Layout {
  const isWide = width - ASIDE > height;
  const legend = legendLayout(plot, (isWide ? ASIDE : width) - 24);
  const [left, top, foot] = isWide ? [ASIDE, 8, 8] : [12, 14 + legend.height, 2 * LINE + 4];
  const area = {
    left,
    top,
    width: Math.max(10, width - left - 12),
    height: Math.max(10, height - top - foot),
  };
  return { legend, notes: { x: 12, y: height - 1.5 * LINE - 2 }, area, panes: [area] };
}

export function layoutOf(plot: Plot, width: number, height: number): Layout {
  if (plot.kind === "smith") return chartLayout(plot, width, height);
  // The graticule needs no numbers beside it and no title below it.
  const divided = plot.kind === "lines" && plot.panes.every(({ ticks }) => ticks === null);
  const [labels, side, foot] = divided ? [16, 12, 24] : [58, 12, 38];
  const legend = legendLayout(plot, width - 2 * side);
  const area = {
    left: labels,
    top: 8 + legend.height + 6,
    width: Math.max(10, width - labels - side),
    height: Math.max(10, height - legend.height - 14 - foot),
  };
  const count = plot.kind === "lines" ? Math.max(1, plot.panes.length) : 1;
  const each = (area.height - BETWEEN * (count - 1)) / count;
  const panes = Array.from({ length: count }, (_, index) => {
    return { ...area, top: area.top + index * (each + BETWEEN), height: each };
  });
  return { legend, notes: { x: area.left, y: area.top + area.height }, area, panes };
}

/** The place of a value of a trace, from 0 at the bottom of its pane to 1 at the top. */
export function heightOf(pane: Pane, trace: { gain: { perDivision: number; position: number } | null }) {
  const { gain } = trace;
  if (gain) return (value: number) => 0.5 + (value / gain.perDivision + gain.position) / ROWS;
  if (!pane.log) return (value: number) => (value - pane.low) / (pane.high - pane.low);
  const low = Math.log10(pane.low);
  const size = Math.log10(pane.high) - low;
  return (value: number) => (Math.log10(value) - low) / size;
}

/** Labels for round values, short and without repeated rounding errors. */
export function label(value: number, unit: string): string {
  const plain = unit.startsWith("dB") || unit === "°";
  if (Math.abs(value) < 1e-15) return plain || unit.length > 2 ? "0" : `0 ${unit}`.trim();
  if (plain) return String(Number(value.toPrecision(6))).replace("-", "−");
  // Long units would not fit beside the axis. Its title has them.
  const [number = "", prefix = ""] = engineering(value, unit.length > 2 ? "" : unit, 4).split(" ");
  const short = number.includes("e") ? number : String(Number(number));
  return `${short} ${prefix}`.trim().replace("-", "−");
}

/** The scales of a plane. Square ones show more in one direction than asked for. */
export function planeScale({ box, square }: Pick<FlatPlot, "box" | "square">, { left, top, width, height }: Rect) {
  let [across, down] = [box.x, box.y];
  if (square) {
    const unit = Math.max((across[1] - across[0]) / width, (down[1] - down[0]) / height);
    const around = ([low, high]: readonly [number, number], size: number) => {
      const middle = (low + high) / 2;
      return [middle - (unit * size) / 2, middle + (unit * size) / 2] as const;
    };
    [across, down] = [around(across, width), around(down, height)];
  }
  const x = (value: number) => left + (width * (value - across[0])) / (across[1] - across[0]);
  const y = (value: number) => top + height * (1 - (value - down[0]) / (down[1] - down[0]));
  return [
    { at: x, range: across },
    { at: y, range: down },
  ] as const;
}
