/**
 * The cathode ray tube of the demonstrations: a graticule, glowing traces that
 * fade when new ones replace them, and text. It draws whatever it is given; the
 * oscilloscope of the simulator is another part, in `src/scope`.
 */

import { h } from "../../dom";
import { engineering } from "../../units";
import { type Axis, COLUMNS, lines, place, ROWS } from "./axis";
import { smithChart } from "./smith";
import "./tube.css";

export type Channel = 1 | 2 | 3 | 4 | 5 | 6;

export interface Trace {
  name: string;
  channel: Channel;
  x: ArrayLike<number>;
  y: ArrayLike<number>;
  /** An axis of its own, when it is not that of the picture. */
  axis?: Axis;
  /** The part of the height that it uses, from the top: everything by default. */
  band?: [top: number, bottom: number];
  /** From an earlier run: a thin line that stays behind the others, and has no name below. */
  kept?: boolean;
}

/** A measured distance along x, at the height `y`. */
export interface Span {
  from: number;
  to: number;
  y: number;
  text: string;
}

export interface Picture {
  x: Axis;
  y: Axis;
  traces: Trace[];
  spans?: Span[];
  /** Leaves out the values at the divisions, where each trace has its own. */
  unlabelled?: boolean;
  /** Draws a Smith chart: x and y are then a reflection. */
  smith?: boolean;
}

export type Reading = [name: string, value: string];

type Pen = CanvasRenderingContext2D;

/** Milliseconds in which a replaced trace fades. */
const AFTERGLOW = 450;
/** The wide halo, the narrow one and the core of a trace: width and opacity. */
const BEAM: [width: number, opacity: number][] = [
  [9, 0.1],
  [4.5, 0.25],
  [1.8, 1],
];

const KEPT: typeof BEAM = [[1.2, 0.55]];

export class Tube {
  readonly element: HTMLElement;
  readonly #grid = h("canvas", { "aria-hidden": true });
  readonly #afterglow = h("canvas", { "aria-hidden": true });
  readonly #traces = h("canvas", { "aria-hidden": true, class: "tube-traces" });
  /** Above the traces, so that they do not run through the words. */
  readonly #labels = h("canvas", { "aria-hidden": true });
  readonly #legend = h("ul", { class: "tube-legend", "aria-label": "Signals" });
  readonly #readings = h("table", { class: "tube-readings" });
  readonly #glass: HTMLElement;
  readonly #drawing: HTMLElement;
  readonly #resize: ResizeObserver;
  #picture: Picture | null = null;
  #frame = 0;

  constructor(label: string) {
    const canvases = [this.#grid, this.#afterglow, this.#traces, this.#labels];
    this.#drawing = h("div", { class: "tube-drawing", role: "img", "aria-label": label }, ...canvases);
    this.#glass = h("div", { class: "tube-glass" }, this.#drawing, this.#readings);
    this.element = h("div", { class: "tube screen" }, this.#glass, this.#legend);
    this.#resize = new ResizeObserver(() => this.#redraw());
    this.#resize.observe(this.#glass);
  }

  /** The words of the picture for a screen reader. */
  describe(label: string): void {
    this.#drawing.setAttribute("aria-label", label);
  }

  /** Replaces what is on the screen by traces. */
  draw(picture: Picture): void {
    this.#keepAfterglow();
    this.#picture = picture;
    this.element.classList.toggle("tube-round", picture.smith === true);
    this.#readings.replaceChildren();
    this.#legend.replaceChildren(...picture.traces.filter(({ kept }) => !kept).map((trace) => legend(trace, picture)));
    if (picture.unlabelled) {
      const division = (picture.x.to - picture.x.from) / COLUMNS;
      this.#legend.append(h("li", {}, `${engineering(division, picture.x.unit, 2)}/div`));
    }
    this.#redraw();
  }

  /** Replaces what is on the screen by numbers. */
  print(caption: string, readings: Reading[]): void {
    this.#picture = null;
    this.#legend.replaceChildren();
    const rows = readings.map(([name, value]) =>
      h("tr", {}, h("th", { scope: "row" }, name), h("td", {}, value)),
    );
    this.#readings.replaceChildren(h("caption", {}, caption), h("tbody", {}, ...rows));
    this.#redraw();
  }

  destroy(): void {
    cancelAnimationFrame(this.#frame);
    this.#resize.disconnect();
    this.element.remove();
  }

  #redraw(): void {
    const colours = getComputedStyle(this.element);
    const colour = (name: string) => colours.getPropertyValue(`--${name}`).trim();
    const grid = this.#pen(this.#grid);
    const traces = this.#pen(this.#traces);
    const words = this.#pen(this.#labels);
    if (!grid || !traces || !words) return;
    if (!this.#picture) return drawGrid(grid, null, colour);
    if (this.#picture.smith) smithChart(grid, colour);
    else drawGrid(grid, this.#picture, colour);
    if (!this.#picture.smith && !this.#picture.unlabelled) labels(words, this.#picture, colour);
    for (const trace of this.#picture.traces) drawTrace(traces, trace, this.#picture, colour);
    for (const span of this.#picture.spans ?? []) drawSpan(traces, span, this.#picture, colour);
  }

  /** Clears a canvas in the size that it has on the page, in CSS pixels. */
  #pen(canvas: HTMLCanvasElement): Pen | null {
    const { clientWidth: width, clientHeight: height } = this.#glass;
    const density = Math.min(devicePixelRatio || 1, 2);
    const size = [Math.round(width * density), Math.round(height * density)] as const;
    if (canvas.width !== size[0] || canvas.height !== size[1]) [canvas.width, canvas.height] = size;
    const pen = canvas.getContext("2d");
    pen?.setTransform(density, 0, 0, density, 0, 0);
    pen?.clearRect(0, 0, width, height);
    return pen;
  }

  /** Moves the old traces behind the new ones and lets them fade. */
  #keepAfterglow(): void {
    if (!this.#picture || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const canvas = this.#afterglow;
    const before = h("canvas", { width: canvas.width, height: canvas.height });
    if (canvas.width > 0) before.getContext("2d")?.drawImage(canvas, 0, 0);
    const pen = this.#pen(canvas);
    if (!pen || this.#traces.width === 0) return;
    pen.resetTransform();
    if (before.width > 0) {
      pen.globalAlpha = 0.6;
      pen.drawImage(before, 0, 0);
    }
    pen.globalAlpha = 0.55;
    pen.drawImage(this.#traces, 0, 0);
    pen.globalAlpha = 1;
    this.#fade(performance.now());
  }

  #fade(start: number): void {
    cancelAnimationFrame(this.#frame);
    this.#frame = requestAnimationFrame((now) => {
      const left = 1 - (now - start) / AFTERGLOW;
      this.#afterglow.style.opacity = String(Math.max(left, 0));
      if (left > 0) this.#fade(start);
      else this.#pen(this.#afterglow);
    });
  }
}

/** The name of a trace, with what one division is worth if it has its own axis with a unit. */
function legend({ name, channel, axis, band: [top, bottom] = [0, 1] }: Trace, picture: Picture): HTMLElement {
  const worth = axis?.unit && !picture.smith ? (axis.to - axis.from) / (ROWS * (bottom - top)) : null;
  const division = worth === null ? "" : ` ${engineering(worth, axis?.unit ?? "", 2)}/div`;
  return h("li", { "data-channel": channel }, h("b", {}, name), division);
}

type Colour = (name: string) => string;

const size = ({ canvas }: Pen) => {
  const { clientWidth: width, clientHeight: height } = canvas;
  return { width, height };
};

function drawGrid(pen: Pen, picture: Picture | null, colour: Colour): void {
  const { width, height } = size(pen);
  const plain: Axis = { from: 0, to: 1, unit: "" };
  const columns = lines(picture?.x ?? plain, COLUMNS);
  const rows = lines(picture?.y ?? plain, ROWS);
  const stroke = (name: string, opacity: number, path: () => void) => {
    pen.strokeStyle = colour(name);
    pen.globalAlpha = opacity;
    pen.beginPath();
    path();
    pen.stroke();
    pen.globalAlpha = 1;
  };
  const crisp = (at: number, length: number) => Math.min(Math.round(at * length), length - 1) + 0.5;
  for (const strong of [false, true]) {
    stroke("graticule", strong || !picture?.x.log ? 1 : 0.5, () => {
      for (const { at, strong: is } of columns) {
        if (is !== strong) continue;
        pen.moveTo(crisp(at, width), 0);
        pen.lineTo(crisp(at, width), height);
      }
    });
  }
  stroke("graticule", 1, () => {
    for (const { at } of rows) {
      pen.moveTo(0, crisp(at, height));
      pen.lineTo(width, crisp(at, height));
    }
  });
  if (!picture?.x.log) stroke("graticule-axis", 1, () => ticks(pen, width, height));
}

/** Five short lines in every division of the two axes in the middle. */
function ticks(pen: Pen, width: number, height: number): void {
  const [x, y] = [Math.round(width / 2) + 0.5, Math.round(height / 2) + 0.5];
  for (let index = 1; index < COLUMNS * 5; index += 1) {
    const at = Math.round((index * width) / (COLUMNS * 5)) + 0.5;
    pen.moveTo(at, y - 3);
    pen.lineTo(at, y + 3);
  }
  for (let index = 1; index < ROWS * 5; index += 1) {
    const at = Math.round((index * height) / (ROWS * 5)) + 0.5;
    pen.moveTo(x - 3, at);
    pen.lineTo(x + 3, at);
  }
}

/** The values at the divisions. Around each, the screen is dark: a trace passes behind it. */
function labels(pen: Pen, { x, y }: Picture, colour: Colour): void {
  const { width, height } = size(pen);
  const text = (axis: Axis, value: number) =>
    axis.format ? axis.format(value) : engineering(Number(value.toPrecision(3)), axis.unit, 2);
  const write = (label: string, at: number, height: number) => {
    pen.strokeText(label, at, height);
    pen.fillText(label, at, height);
  };
  pen.fillStyle = colour("screen-soft");
  pen.strokeStyle = colour("screen");
  pen.lineWidth = 4;
  pen.lineJoin = "round";
  pen.font = `${width < 420 ? 11 : 13}px ${getComputedStyle(pen.canvas).fontFamily}`;
  pen.textAlign = "center";
  pen.textBaseline = "bottom";
  let end = -Infinity;
  for (const { at, value, strong } of lines(x, COLUMNS)) {
    const label = text(x, value);
    const half = pen.measureText(label).width / 2;
    const middle = at * width;
    if (!strong || middle - half < Math.max(end + 10, 4) || middle + half > width - 4) continue;
    write(label, middle, height - 4);
    end = middle + half;
  }
  pen.textAlign = "left";
  for (const { at, value, strong } of lines(y, ROWS)) {
    if (strong && at > 0.05 && at < 0.98) write(text(y, value), 6, (1 - at) * height - 5);
  }
}

function drawTrace(pen: Pen, trace: Trace, picture: Picture, colour: Colour): void {
  const { width, height } = size(pen);
  const [top, bottom] = trace.band ?? [0, 1];
  const axis = trace.axis ?? picture.y;
  const path = new Path2D();
  let drawing = false;
  let before = -Infinity;
  for (let index = 0; index < trace.x.length; index += 1) {
    const value = trace.x[index] ?? NaN;
    const x = place(picture.x, value) * width;
    const y = (bottom - place(axis, trace.y[index] ?? NaN) * (bottom - top)) * height;
    // A step back in x starts the next curve of a family.
    if (!Number.isFinite(x) || !Number.isFinite(y) || (value < before && !picture.smith)) drawing = false;
    before = value;
    if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
    if (drawing) path.lineTo(x, y);
    else path.moveTo(x, y);
    drawing = true;
  }
  pen.strokeStyle = colour(`channel-${trace.channel}`);
  pen.lineJoin = "round";
  for (const [thickness, opacity] of trace.kept ? KEPT : BEAM) {
    pen.lineWidth = thickness;
    pen.globalAlpha = opacity;
    pen.stroke(path);
  }
  pen.globalAlpha = 1;
}

function drawSpan(pen: Pen, span: Span, picture: Picture, colour: Colour): void {
  const { width, height } = size(pen);
  const [from, to] = [place(picture.x, span.from) * width, place(picture.x, span.to) * width];
  const y = (1 - place(picture.y, span.y)) * height;
  pen.strokeStyle = colour("cursor");
  pen.fillStyle = colour("cursor");
  pen.lineWidth = 1.5;
  pen.beginPath();
  for (const x of [from, to]) {
    pen.moveTo(x, y - 14);
    pen.lineTo(x, y + 14);
  }
  pen.moveTo(from, y);
  pen.lineTo(to, y);
  pen.stroke();
  pen.font = `15px ${getComputedStyle(pen.canvas).fontFamily}`;
  pen.textAlign = "left";
  pen.textBaseline = "middle";
  pen.fillText(span.text, Math.max(from, to) + 8, y);
}
