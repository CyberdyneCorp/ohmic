/** What a view asks to be drawn. The painter and the exports know only this. */

import type { Axis, Range } from "../model/axis";
import type { Channel, Gain } from "../model/channels";
import type { Curve } from "../model/curves";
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

export type Plot = LinesPlot | PlanePlot | ImagePlot;

export interface Column {
  x: Float64Array;
  y: Float64Array;
  unit: string;
}

/** The traces of all channels and steps for which `of` gives something. */
export function tracesOf(
  scene: Scene,
  of: (curve: Curve, channel: Channel) => Column | null,
  gain: (channel: Channel) => Gain | null = () => null,
): Trace[] {
  const { curves, curve: chosen, shown } = scene;
  // The chosen step comes last, so that it lies on top.
  const ordered = [...curves.filter((curve) => curve !== chosen), chosen];
  return shown.flatMap((channel) =>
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
  );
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
