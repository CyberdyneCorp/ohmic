/** Everything that the controls of the scope change. */

import type { WindowName } from "../dsp/windows";
import type { Channel } from "./channels";
import type { Range } from "./axis";
import type { TableKind } from "./curves";

export type ViewName =
  | "time"
  | "spectrum"
  | "spectrogram"
  | "xy"
  | "bode"
  | "nyquist"
  | "sweep"
  | "smith"
  | "noise"
  | "values";

/** The views of each kind of table, the first one first. */
export const VIEWS: Record<TableKind, readonly [ViewName, ...ViewName[]]> = {
  time: ["time", "spectrum", "spectrogram", "xy"],
  response: ["bode", "nyquist"],
  ports: ["bode", "nyquist", "smith"],
  noise: ["noise"],
  sweep: ["sweep", "xy"],
  pull: ["smith", "sweep", "xy"],
  values: ["values"],
};

export const VIEW_TITLES: Record<ViewName, string> = {
  time: "Time",
  spectrum: "Spectrum",
  spectrogram: "Spectrogram",
  xy: "XY",
  bode: "Bode",
  nyquist: "Nyquist",
  sweep: "Curves",
  smith: "Smith chart",
  noise: "Density",
  values: "Values",
};

export interface TriggerState {
  on: boolean;
  /** The channel, or the first one that is on. */
  channel: number | null;
  /** In the unit of the channel, or `null` for the middle of its range. */
  level: number | null;
  rising: boolean;
  /** Which of the edges, from 0. */
  event: number;
}

export type SpectrumScale = "linear" | "decibel" | "carrier" | "density";
export type SpectrumRange = "all" | "screen" | "cursors";

export interface SpectrumState {
  /** `null` for one that suits the number of periods. */
  window: WindowName | null;
  scale: SpectrumScale;
  log: boolean;
  range: SpectrumRange;
  /** Whether the range is cut to whole periods. */
  whole: boolean;
  /** Samples, or `null` for a number that suits the time points. */
  size: number | null;
  /** Pieces side by side, with as many less one between them. */
  segments: number;
  /** Decibels from top to bottom. */
  depth: number;
  /** The channel that is analysed, or the one that looks like an output. */
  channel: number | null;
  /** In hertz, or `null` for the highest line. */
  fundamental: number | null;
  harmonics: number;
  markers: boolean;
}

export interface SpectrogramState {
  /** Samples of each spectrum, or `null` for a middle way. */
  size: number | null;
  log: boolean;
  depth: number;
  /** The share of the frequencies that is shown, from 0. */
  share: number;
}

export interface ResponseState {
  /** The channel that is the gain of a loop, if one is. */
  loop: number | null;
  /** Whether the loop gain has the opposite sign. */
  inverted: boolean;
  delay: boolean;
  /** Whether the Nyquist plot shows negative frequencies. */
  mirrored: boolean;
}

export interface SmithState {
  /** Columns of the table `loadpull` with contours. An empty second one is none. */
  first: string;
  second: string;
  /** Between levels, or `null` for a size that suits the values. */
  steps: { decibel: number | null; percent: number | null };
  /** Whether the points of the grid are shown. */
  points: boolean;
  /** Where values are read, as a reflection coefficient in degrees. */
  marker: { magnitude: number; degrees: number } | null;
}

export interface Box {
  x: Range;
  y: Range;
}

export interface State {
  /** The chosen table, even while the result does not have it. */
  table: string | null;
  views: Partial<Record<TableKind, ViewName>>;
  /** By table, once the user changed them. */
  channels: Record<string, Channel[]>;
  /** The part of the horizontal axis on the screen, by view; `null` for all of it. */
  ranges: Partial<Record<ViewName, Range | null>>;
  /** The same for views with two free axes. */
  boxes: Partial<Record<ViewName, Box | null>>;
  /** Places on the horizontal axis, by view. */
  cursors: Partial<Record<ViewName, [a: number, b: number] | null>>;
  trigger: TriggerState;
  spectrum: SpectrumState;
  spectrogram: SpectrogramState;
  response: ResponseState;
  smith: SmithState;
  /** The channel along the horizontal axis of the XY view. */
  xyChannel: number | null;
  /** Labels of the steps that are not shown. */
  hiddenCurves: ReadonlySet<string>;
  /** The step that measurements refer to. */
  curve: number;
}

export function firstState(): State {
  return {
    table: null,
    views: {},
    channels: {},
    ranges: {},
    boxes: {},
    cursors: {},
    trigger: { on: false, channel: null, level: null, rising: true, event: 0 },
    spectrum: {
      window: null,
      scale: "decibel",
      log: true,
      range: "all",
      whole: true,
      size: null,
      segments: 1,
      depth: 120,
      channel: null,
      fundamental: null,
      harmonics: 10,
      markers: true,
    },
    spectrogram: { size: null, log: false, depth: 80, share: 1 },
    response: { loop: null, inverted: false, delay: false, mirrored: true },
    smith: {
      first: "pout_dbm",
      second: "efficiency",
      steps: { decibel: null, percent: null },
      points: true,
      marker: null,
    },
    xyChannel: null,
    hiddenCurves: new Set(),
    curve: 0,
  };
}
