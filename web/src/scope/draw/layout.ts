/** Where things lie on the screen, in CSS pixels. */

import type { Pane, Plot } from "../views/plot";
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
  height: number;
}

/** Puts entries behind each other and starts a new line when one is full. */
export function legendLayout(plot: Plot, width: number): Legend {
  let [x, y] = [0, 0];
  const values = plot.kind === "lines" ? 12 * plot.panes.length : 0;
  const places = plot.legend.map(({ text, name }) => {
    // Room for values in place of the usual text, so that nothing moves then.
    const length = Math.max(text.length, name.length + values);
    const size = (length + 1) * CHARACTER + 16;
    if (x > 0 && x + size > width) [x, y] = [0, y + LINE];
    const place = { x, y };
    x += size;
    return place;
  });
  return { places, height: places.length > 0 ? y + LINE : 0 };
}

export interface Layout {
  legend: Legend;
  /** Around all panes. */
  area: Rect;
  panes: Rect[];
}

export function layoutOf(plot: Plot, width: number, height: number): Layout {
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
  return { legend, area, panes };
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
