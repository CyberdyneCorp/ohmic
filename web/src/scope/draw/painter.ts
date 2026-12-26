/** Draws plots on a canvas. */

import { thin } from "../dsp/decimate";
import { linearTicks, logTicks } from "../dsp/ticks";
import { type Axis, shareAt, valueAtShare } from "../model/axis";
import { ROWS } from "../model/channels";
import type { ImagePlot, LinesPlot, Mark, Pane, PlanePlot, Plot, Trace } from "../views/plot";
import { imageOf } from "./image";
import { CHARACTER, FONT_SIZE, heightOf, label, type Layout, layoutOf, type Rect } from "./layout";
import { type Theme, traceColour } from "./theme";

export const COLUMNS = 10;

export interface Size {
  width: number;
  height: number;
  /** Pixels of the device for each CSS pixel. */
  ratio: number;
}

/** What changes while the pointer moves, drawn above the plot. */
export interface Overlay {
  cursors: [number, number] | null;
  /** The place under the pointer on the horizontal axis. */
  hover: number | null;
  /** Texts of the legend in place of the usual ones. */
  legend: string[] | null;
}

export class Painter {
  readonly #context: CanvasRenderingContext2D;
  readonly #theme: Theme;

  constructor(context: CanvasRenderingContext2D, theme: Theme) {
    this.#context = context;
    this.#theme = theme;
  }

  /** Gives the layout, which the pointer needs. */
  paint(plot: Plot, { width, height, ratio }: Size, overlay: Overlay): Layout {
    const context = this.#context;
    const texts = overlay.legend ?? plot.legend.map(({ text }) => text);
    const layout = layoutOf(plot, width, height);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.fillStyle = this.#theme.screen;
    context.fillRect(0, 0, width, height);
    context.font = `${FONT_SIZE}px ${this.#theme.code}`;
    context.lineJoin = "round";
    this.#legend(plot, texts, layout);
    if (plot.kind === "lines") this.#lines(plot, layout, ratio);
    else if (plot.kind === "plane") this.#plane(plot, layout);
    else this.#image(plot, layout);
    if (plot.kind !== "plane") this.#overlay(plot.axis, layout.area, overlay);
    return layout;
  }

  #legend({ legend }: Plot, texts: string[], { legend: { places } }: Layout): void {
    legend.forEach(({ channel }, index) => {
      const { x, y } = places[index] ?? { x: 0, y: 0 };
      this.#context.fillStyle = this.#theme.channels[channel] ?? this.#theme.ink;
      this.#context.fillRect(12 + x, 12 + y, 10, 10);
      this.#text(texts[index] ?? "", 28 + x, 17 + y);
    });
  }

  #text(text: string, x: number, y: number, align: CanvasTextAlign = "left"): void {
    this.#context.textAlign = align;
    this.#context.textBaseline = "middle";
    this.#context.fillText(text, x, y);
  }

  /** Straight lines on whole pixels: x or y, from and to. */
  #rules(colour: string, places: number[], { left, top, width, height }: Rect, upright: boolean) {
    const context = this.#context;
    context.strokeStyle = colour;
    context.lineWidth = 1;
    context.beginPath();
    for (const place of places) {
      const at = Math.round(place) + 0.5;
      if (upright) {
        context.moveTo(at, top);
        context.lineTo(at, top + height);
      } else {
        context.moveTo(left, at);
        context.lineTo(left + width, at);
      }
    }
    context.stroke();
  }

  #within(rect: Rect, draw: () => void): void {
    const context = this.#context;
    context.save();
    context.beginPath();
    context.rect(rect.left, rect.top - 1, rect.width, rect.height + 2);
    context.clip();
    draw();
    context.restore();
  }

  // Curves over an axis

  #lines(plot: LinesPlot, layout: Layout, ratio: number): void {
    const { axis, panes } = plot;
    const divided = panes.every(({ ticks }) => ticks === null);
    panes.forEach((pane, index) => {
      const rect = layout.panes[index]!;
      if (divided) this.#graticule(rect);
      else this.#grid(axis, pane, rect);
    });
    if (divided) this.#divisionLabels(axis, layout.area);
    else this.#axisLabels(axis, layout.area);
    panes.forEach((pane, index) => {
      const rect = layout.panes[index]!;
      this.#within(rect, () => {
        this.#levels(pane, rect);
        for (const trace of pane.traces) this.#trace(trace, pane, axis, rect, ratio);
      });
      this.#marks(pane, axis, rect);
      if (divided) this.#grounds(pane, rect);
    });
    if (plot.trigger) this.#trigger(plot, layout.area);
  }

  #graticule(rect: Rect): void {
    const { left, top, width, height } = rect;
    const across = Array.from({ length: COLUMNS + 1 }, (_, i) => left + (width * i) / COLUMNS);
    const down = Array.from({ length: ROWS + 1 }, (_, i) => top + (height * i) / ROWS);
    this.#rules(this.#theme.grid, across, rect, true);
    this.#rules(this.#theme.grid, down, rect, false);
    // The middle lines have five small ticks in each division.
    const [middleX, middleY] = [left + width / 2, top + height / 2];
    const fine = (count: number, size: number) =>
      Array.from({ length: count * 5 + 1 }, (_, i) => (size * i) / (count * 5));
    const { axis } = this.#theme;
    this.#rules(axis, [middleX], rect, true);
    this.#rules(axis, [middleY], rect, false);
    const flat = { ...rect, top: middleY - 3, height: 7 };
    this.#rules(axis, fine(COLUMNS, width).map((x) => left + x), flat, true);
    const upright = { ...rect, left: middleX - 3, width: 7 };
    this.#rules(axis, fine(ROWS, height).map((y) => top + y), upright, false);
  }

  #divisionLabels(axis: Axis, { left, top, width, height }: Rect): void {
    const every = width < 520 ? 5 : 2;
    this.#context.fillStyle = this.#theme.soft;
    for (let i = 0; i <= COLUMNS; i += every) {
      const value = axis.low + ((axis.high - axis.low) * i) / COLUMNS - axis.origin;
      const align = i === 0 ? "left" : i === COLUMNS ? "right" : "center";
      const small = Math.abs(value) < (axis.high - axis.low) * 1e-9;
      const text = label(small ? 0 : value, axis.unit);
      this.#text(text, left + (width * i) / COLUMNS, top + height + 14, align);
    }
  }

  #grid(axis: Axis, pane: Pane, rect: Rect): void {
    const { minor, major } = axisTicks(axis, rect.width);
    const x = (value: number) => rect.left + rect.width * shareAt(axis, value);
    const { grid, axis: bright, soft } = this.#theme;
    this.#context.globalAlpha = 0.55;
    this.#rules(grid, minor.map(x), rect, true);
    this.#context.globalAlpha = 1;
    this.#rules(grid, major.map(x), rect, true);
    const height = heightOf(pane, { gain: null });
    const y = (value: number) => rect.top + rect.height * (1 - height(value));
    this.#rules(grid, (pane.ticks ?? []).map(y), rect, false);
    this.#rules(bright, [rect.top, rect.top + rect.height], rect, false);
    this.#rules(bright, [rect.left, rect.left + rect.width], rect, true);
    this.#context.fillStyle = soft;
    const room = Math.max(1, Math.ceil(((pane.ticks?.length ?? 0) * 16) / rect.height));
    const decades = pane.log ? (value: number) => Number.isInteger(tidyLog(value)) : () => true;
    (pane.ticks ?? []).filter(decades).forEach((value, index) => {
      if (index % room === 0) this.#text(label(value, pane.unit), rect.left - 6, y(value), "right");
    });
    this.#paneTitle(pane, rect);
  }

  /** At the right, where responses and spectra usually have fallen. */
  #paneTitle({ title, unit }: Pane, { left, top, width }: Rect): void {
    const text = [title, unit && `(${unit})`].filter(Boolean).join(" ");
    this.#plate(text, left + width - 6 - text.length * CHARACTER, top + 13, this.#theme.ink);
  }

  /** Text on the colour of the screen, so that lines do not cross it. */
  #plate(text: string, x: number, y: number, colour: string, align: "left" | "center" = "left") {
    const width = text.length * CHARACTER + 6;
    const left = align === "left" ? x - 3 : x - width / 2;
    this.#context.globalAlpha = 0.8;
    this.#context.fillStyle = this.#theme.screen;
    this.#context.fillRect(left, y - 8, width, 16);
    this.#context.globalAlpha = 1;
    this.#context.fillStyle = colour;
    this.#text(text, x, y, align);
  }

  #axisLabels(axis: Axis, rect: Rect): void {
    const { major } = axisTicks(axis, rect.width);
    const y = rect.top + rect.height;
    this.#context.fillStyle = this.#theme.soft;
    let end = -Infinity;
    for (const value of major) {
      const text = label(value - axis.origin, axis.unit);
      const half = (text.length * CHARACTER) / 2;
      const at = rect.left + rect.width * shareAt(axis, value);
      const x = Math.min(at, rect.left + rect.width + 10 - half);
      if (x - half < end + 8) continue;
      this.#text(text, x, y + 13, "center");
      end = x + half;
    }
    this.#text(axis.title, rect.left + rect.width / 2, y + 29, "center");
  }

  #trace(trace: Trace, pane: Pane, axis: Axis, rect: Rect, ratio: number): void {
    const count = Math.max(2, Math.round(rect.width * ratio));
    const edges = Float64Array.from({ length: count + 1 }, (_, i) => valueAtShare(axis, i / count));
    const points = thin(trace.x, trace.y, edges);
    const height = heightOf(pane, trace);
    const [low, high] = [rect.top - 1e4, rect.top + 1e4];
    const path = new Path2D();
    let open = false;
    for (let i = 0; i < points.length; i += 2) {
      const x = rect.left + rect.width * shareAt(axis, points[i]!);
      const value = points[i + 1]!;
      // A gap for what is no number; a level of minus infinity is below the screen.
      const y = Math.max(low, Math.min(high, rect.top + rect.height * (1 - height(value))));
      if (Number.isNaN(y) || !Number.isFinite(x)) open = false;
      else if (open) path.lineTo(x, y);
      else {
        path.moveTo(x, y);
        open = true;
      }
    }
    this.#stroke(path, trace);
  }

  /** A trace with its glow. */
  #stroke(path: Path2D, { channel, tone, strong, dashed }: Trace): void {
    const context = this.#context;
    context.strokeStyle = traceColour(this.#theme, channel, tone, strong);
    context.setLineDash(dashed ? [5, 5] : []);
    if (strong && !dashed) {
      context.globalAlpha = 0.16;
      context.lineWidth = 7;
      context.stroke(path);
      context.globalAlpha = 1;
    }
    context.lineWidth = strong ? 2 : 1.5;
    context.stroke(path);
    context.setLineDash([]);
  }

  #levels(pane: Pane, rect: Rect): void {
    const context = this.#context;
    const height = heightOf(pane, { gain: null });
    for (const { y, text, channel } of pane.levels) {
      const at = rect.top + rect.height * (1 - height(y));
      context.setLineDash([6, 4]);
      context.strokeStyle = channel === null ? this.#theme.soft : this.#theme.channels[channel]!;
      context.lineWidth = 1;
      context.beginPath();
      context.moveTo(rect.left, at);
      context.lineTo(rect.left + rect.width, at);
      context.stroke();
      context.setLineDash([]);
      context.fillStyle = this.#theme.soft;
      this.#text(text, rect.left + rect.width - 6, at - 9, "right");
    }
  }

  #marks(pane: Pane, axis: Axis, rect: Rect): void {
    const height = heightOf(pane, { gain: null });
    let end = -Infinity;
    for (const mark of [...pane.marks].sort((a, b) => a.x - b.x)) {
      const share = shareAt(axis, mark.x);
      if (!(share >= 0 && share <= 1) || !(height(mark.y) >= 0)) continue;
      const x = rect.left + rect.width * share;
      const level = Math.min(1, height(mark.y));
      const y = Math.max(rect.top + 22, rect.top + rect.height * (1 - level));
      this.#flag(mark, x, y);
      const half = (mark.text.length * CHARACTER) / 2 + 3;
      if (x - half < end) continue;
      const inside = Math.min(Math.max(x, rect.left + half), rect.left + rect.width - half);
      this.#plate(mark.text, inside, y - 16, this.#theme.ink, "center");
      end = inside + half;
    }
  }

  #flag({ channel }: Mark, x: number, y: number): void {
    const context = this.#context;
    context.fillStyle = this.#theme.channels[channel] ?? this.#theme.ink;
    context.beginPath();
    context.moveTo(x, y);
    context.lineTo(x - 4, y - 7);
    context.lineTo(x + 4, y - 7);
    context.fill();
  }

  /** At the left edge: the number of each channel at the height of its zero. */
  #grounds({ traces }: Pane, rect: Rect): void {
    const seen = new Map<number, number>();
    for (const { channel, gain, strong } of traces) {
      if (!gain || !strong || seen.has(channel)) continue;
      const share = Math.max(0, Math.min(1, 0.5 + gain.position / ROWS));
      const y = rect.top + rect.height * (1 - share);
      // Behind each other when several have the same zero.
      const before = [...seen.values()].filter((other) => Math.abs(other - y) < 14).length;
      seen.set(channel, y);
      const x = 1 + 17 * before;
      const context = this.#context;
      context.fillStyle = this.#theme.channels[channel] ?? this.#theme.ink;
      context.beginPath();
      context.moveTo(x, y - 7);
      context.lineTo(x + 9, y - 7);
      context.lineTo(x + 15, y);
      context.lineTo(x + 9, y + 7);
      context.lineTo(x, y + 7);
      context.fill();
      context.fillStyle = this.#theme.screen;
      this.#text(String(channel), x + 2, y);
    }
  }

  #trigger({ trigger, axis }: LinesPlot, rect: Rect): void {
    if (!trigger) return;
    const { channel, level } = trigger;
    const context = this.#context;
    context.fillStyle = this.#theme.channels[channel.id] ?? this.#theme.ink;
    const { perDivision, position } = channel.gain;
    const share = Math.max(0, Math.min(1, 0.5 + (level / perDivision + position) / ROWS));
    const y = rect.top + rect.height * (1 - share);
    const right = rect.left + rect.width;
    context.beginPath();
    context.moveTo(right, y);
    context.lineTo(right + 9, y - 6);
    context.lineTo(right + 9, y + 6);
    context.fill();
    const at = shareAt(axis, axis.origin);
    if (at < 0 || at > 1) return;
    const x = rect.left + rect.width * at;
    context.beginPath();
    context.moveTo(x, rect.top + 1);
    context.lineTo(x - 6, rect.top - 7);
    context.lineTo(x + 6, rect.top - 7);
    context.fill();
  }

  // Curves in a plane

  #plane(plot: PlanePlot, { area }: Layout): void {
    const { xTitle, xUnit, yTitle, yUnit } = plot;
    const [x, y] = planeScale(plot, area);
    const inside = (value: number, [low, high]: readonly [number, number]) =>
      value >= low && value <= high;
    const { grid, axis, soft, ink } = this.#theme;
    const [across, down] = [x.range, y.range];
    const [vertical, horizontal] = [
      linearTicks(across[0], across[1], area.width / 80),
      linearTicks(down[0], down[1], area.height / 50),
    ];
    this.#rules(grid, vertical.map(x.at), area, true);
    this.#rules(grid, horizontal.map(y.at), area, false);
    if (inside(0, across)) this.#rules(axis, [x.at(0)], area, true);
    if (inside(0, down)) this.#rules(axis, [y.at(0)], area, false);
    this.#context.fillStyle = soft;
    const bottom = area.top + area.height;
    for (const value of vertical) {
      const at = x.at(value);
      if (at < area.left + area.width - 16) this.#text(label(value, xUnit), at, bottom + 13, "center");
    }
    for (const value of horizontal) this.#text(label(value, yUnit), area.left - 6, y.at(value), "right");
    this.#text(xTitle, area.left + area.width / 2, bottom + 29, "center");
    this.#within(area, () => {
      if (plot.critical) this.#critical(x.at, y.at);
      for (const trace of plot.traces) this.#curve(trace, x.at, y.at);
    });
    this.#plate(yTitle, area.left + 6, area.top + 13, ink);
  }

  #critical(x: (value: number) => number, y: (value: number) => number): void {
    const context = this.#context;
    context.strokeStyle = this.#theme.soft;
    context.lineWidth = 1;
    context.setLineDash([4, 4]);
    context.beginPath();
    context.ellipse(x(0), y(0), Math.abs(x(1) - x(0)), Math.abs(y(1) - y(0)), 0, 0, 2 * Math.PI);
    context.stroke();
    context.setLineDash([]);
    context.lineWidth = 2;
    context.strokeStyle = this.#theme.cursor;
    context.beginPath();
    context.moveTo(x(-1) - 6, y(0));
    context.lineTo(x(-1) + 6, y(0));
    context.moveTo(x(-1), y(0) - 6);
    context.lineTo(x(-1), y(0) + 6);
    context.stroke();
    context.fillStyle = this.#theme.ink;
    this.#text("−1", x(-1) - 6, y(0) + 15, "center");
  }

  /** There may be a million points for each frame, so the loop uses plain numbers. */
  #curve(trace: Trace, x: (value: number) => number, y: (value: number) => number): void {
    const path = new Path2D();
    const [x0, xScale, y0, yScale] = [x(0), x(1) - x(0), y(0), y(1) - y(0)];
    const count = Math.min(trace.x.length, trace.y.length);
    let lastX = NaN;
    let lastY = NaN;
    for (let i = 0; i < count; i++) {
      const px = x0 + trace.x[i]! * xScale;
      const py = y0 + trace.y[i]! * yScale;
      // Closer points cannot be seen, and leaving them out moves nothing by more than that.
      if (Math.abs(px - lastX) < 0.5 && Math.abs(py - lastY) < 0.5 && i < count - 1) continue;
      if (!Number.isFinite(px + py)) lastX = lastY = NaN;
      else {
        if (Number.isNaN(lastX)) path.moveTo(px, py);
        else path.lineTo(px, py);
        lastX = px;
        lastY = py;
      }
    }
    this.#stroke(path, trace);
  }

  // Levels by time and frequency

  #image(plot: ImagePlot, { area }: Layout): void {
    const picture = imageOf(plot, area, this.#theme);
    if (picture) this.#context.drawImage(picture, area.left, area.top, area.width, area.height);
    const vertical = { low: plot.low, high: plot.high, log: plot.log };
    const ticks = axisTicks({ ...vertical, unit: "Hz", title: "", origin: 0 }, area.height).major;
    this.#context.fillStyle = this.#theme.soft;
    for (const value of ticks) {
      const y = area.top + area.height * (1 - shareAt(vertical, value));
      this.#text(label(value, "Hz"), area.left - 6, y, "right");
      this.#rules(this.#theme.soft, [y], { ...area, left: area.left - 4, width: 4 }, false);
    }
    this.#axisLabels(plot.axis, area);
    const text = `Level from ${plot.top - plot.depth} to ${plot.top} ${plot.unit}`;
    this.#plate(text, area.left + 6, area.top + 13, this.#theme.ink);
  }

  // What moves with the pointer

  #overlay(axis: Axis, area: Rect, { cursors, hover }: Overlay): void {
    const at = (value: number) => area.left + area.width * shareAt(axis, value);
    if (hover !== null) {
      this.#context.globalAlpha = 0.5;
      this.#rules(this.#theme.soft, [at(hover)], area, true);
      this.#context.globalAlpha = 1;
    }
    cursors?.forEach((value, index) => {
      const x = at(value);
      if (!(x >= area.left - 1 && x <= area.left + area.width + 1)) return;
      const context = this.#context;
      context.setLineDash(index === 0 ? [] : [6, 4]);
      this.#rules(this.#theme.cursor, [x], area, true);
      context.setLineDash([]);
      context.fillStyle = this.#theme.cursor;
      context.fillRect(x - 8, area.top + area.height - 16, 17, 16);
      context.fillStyle = this.#theme.screen;
      this.#text(index === 0 ? "A" : "B", x + 0.5, area.top + area.height - 7.5, "center");
    });
  }
}

const tidyLog = (value: number) => Number(Math.log10(value).toFixed(9));

export function axisTicks(axis: Axis, size: number): { minor: number[]; major: number[] } {
  const count = Math.max(2, size / 90);
  if (axis.log) {
    const ticks = logTicks(axis.low, axis.high, count);
    if (ticks.filter(({ major }) => major).length >= 2) {
      const pick = (major: boolean) =>
        ticks.filter((tick) => tick.major === major).map(({ value }) => value);
      return { minor: pick(false), major: pick(true) };
    }
  }
  const { low, high, origin } = axis;
  const ticks = linearTicks(low - origin, high - origin, count);
  return { minor: [], major: ticks.map((value) => value + origin) };
}

/** The scales of a plane. Square ones show more in one direction than asked for. */
export function planeScale({ box, square }: PlanePlot, { left, top, width, height }: Rect) {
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
