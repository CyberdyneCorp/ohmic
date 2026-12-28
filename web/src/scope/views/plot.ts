/** What a view asks to be drawn. The painter and the exports know only this. */

import type { Axis, Range } from "../model/axis";
import type { Point } from "../dsp/smith";
import type { BusTrace, Radix } from "../dsp/states";
import type { Channel, Gain } from "../model/channels";
import type { Curve } from "../model/curves";
import type { Contour } from "../model/pull";
import { nameOf, type Scene } from "../model/scene";
import type { Box } from "../model/state";

export interface Trace {
  channel: number;
  name: string;
  unit: string;
  /** The label of its step. */
  step: string;
  x: Float64Array;
  y: Float64Array;
  /** How values become divisions; `null` when the pane has a scale of its own. */
  gain: Gain | null;
  /** From 0 for the first step to 1 for the last. */
  tone: number;
  /** Whether it is the step that measurements refer to. */
  strong: boolean;
  dashed?: boolean;
  /** The name of the run, if it is one that was kept to compare. */
  kept?: string;
  /** For a bus or a digital signal: its states, which are drawn in place of the points. */
  digital?: Digital;
}

export interface Digital {
  states: BusTrace;
  radix: Radix;
  /** The name of a bit of an open bus, for its own lane. */
  bit?: string;
}

/** A named place on a trace, such as a harmonic. */
export interface Mark {
  x: number;
  y: number;
  text: string;
  channel: number;
}

/** A horizontal line, such as 0 dB. */
export interface Level {
  y: number;
  text: string;
  channel: number | null;
}

export interface Pane {
  title: string;
  unit: string;
  low: number;
  high: number;
  log: boolean;
  /** `null` for the graticule of eight divisions. */
  ticks: number[] | null;
  traces: Trace[];
  marks: Mark[];
  levels: Level[];
}

export interface LegendEntry {
  channel: number;
  name: string;
  /** The name, perhaps with a scale. */
  text: string;
}

/** Curves over a common horizontal axis, in panes above each other. */
export interface LinesPlot {
  kind: "lines";
  axis: Axis;
  full: Range;
  panes: Pane[];
  legend: LegendEntry[];
  /** Where the trigger is, for its mark at the edge of the screen. */
  trigger: { level: number; channel: Channel } | null;
}

/** Curves in a plane. */
export interface PlanePlot {
  kind: "plane";
  box: Box;
  full: Box;
  /** Whether both axes have the same scale. */
  square: boolean;
  xTitle: string;
  xUnit: string;
  yTitle: string;
  yUnit: string;
  traces: Trace[];
  marks: Mark[];
  /** Whether to draw the unit circle and the critical point -1. */
  critical: boolean;
  legend: LegendEntry[];
}

/** Levels by time and frequency. */
export interface ImagePlot {
  kind: "image";
  axis: Axis;
  full: Range;
  /** The vertical axis. */
  low: number;
  high: number;
  log: boolean;
  times: Float64Array;
  binWidth: number;
  bins: number;
  /** Time by time, in decibels. */
  levels: Float32Array;
  top: number;
  depth: number;
  unit: string;
  legend: LegendEntry[];
}

/** Lines of equal value of one quantity on a Smith chart. */
export interface ContourSet {
  channel: number;
  dashed: boolean;
  unit: string;
  /** Between two levels. */
  step: number;
  /** From the highest level down. */
  contours: Contour[];
}

/** A place with a name: where a quantity is best, or an end of a trace. */
export interface Peak {
  shape: "diamond" | "square" | "dot";
  channel: number;
  place: Point;
  /** Its value, the step that it belongs to, or a frequency. */
  text: string;
  /** Whether it is that of the measured step. */
  strong: boolean;
}

/** A Smith chart. Places on it are reflection coefficients. */
export interface SmithPlot {
  kind: "smith";
  box: Box;
  full: Box;
  square: true;
  /** The impedance in the middle, or `null` for labels in multiples of it. */
  reference: number | null;
  /** Reflections over frequency. */
  traces: Trace[];
  sets: ContourSet[];
  /** Where the circuit was solved, and where that failed. */
  points: Point[];
  holes: Point[];
  peaks: Peak[];
  legend: LegendEntry[];
  /** What a file of values holds. */
  blocks(): Block[];
}

/** The part of a file that belongs to one step. */
export interface Block {
  step: string;
  columns: { name: string; values: ArrayLike<number | string> }[];
}

export type Plot = LinesPlot | PlanePlot | ImagePlot | SmithPlot;

/** Plots with two free axes. */
export type FlatPlot = PlanePlot | SmithPlot;

export const isFlat = (plot: Plot): plot is FlatPlot => plot.kind === "plane" || plot.kind === "smith";

export interface Column {
  x: Float64Array;
  y: Float64Array;
  unit: string;
  digital?: Digital;
}

/** The traces of all channels and steps for which `of` gives something. */
export function tracesOf(
  scene: Scene,
  of: (curve: Curve, channel: Channel) => Column | null,
  gain: (channel: Channel) => Gain | null = () => null,
): Trace[] {
  const { curves, curve: chosen, shown, kept } = scene;
  // The chosen step comes last, so that it lies on top.
  const ordered = [...curves.filter((curve) => curve !== chosen), chosen];
  // The numbers of two buses would cover each other, so a kept one is left out.
  const isNumbers = ({ digital, y }: Column) => digital !== undefined && y.length === 0;
  const behind = (channel: Channel): Trace[] =>
    (kept?.curves ?? []).flatMap((curve) => {
      const column = of(curve, channel);
      if (!kept || !column || isNumbers(column)) return [];
      const about = { channel: channel.id, name: nameOf(scene, channel), step: curve.label, gain: gain(channel) };
      return [{ ...column, ...about, tone: 0.5, strong: false, kept: kept.name }];
    });
  // All kept curves lie behind all others.
  return shown.flatMap(behind).concat(shown.flatMap((channel) =>
    ordered.flatMap((curve) => {
      const column = of(curve, channel);
      if (!column) return [];
      const tone = curves.length > 1 ? curves.indexOf(curve) / (curves.length - 1) : 1;
      const trace: Trace = {
        ...column,
        channel: channel.id,
        name: nameOf(scene, channel),
        step: curve.label,
        gain: gain(channel),
        tone,
        strong: curve === chosen,
      };
      return [trace];
    }),
  ));
}

/** Channel names, with a text for each such as its scale. */
export const legendOf = (scene: Scene, more: (channel: Channel) => string = () => "") =>
  scene.shown.map((channel) => {
    const name = nameOf(scene, channel);
    return { channel: channel.id, name, text: `${name}  ${more(channel)}`.trim() };
  });

export function pane(title: string, unit: string, traces: Trace[], scale: Partial<Pane>): Pane {
  return { title, unit, low: 0, high: 1, log: false, ticks: null, traces, marks: [], levels: [], ...scale };
}
