/** Frequency responses: Bode and Nyquist plots. */

import { valueAt } from "../dsp/crossings";
import {
  type Complex,
  decibels,
  groupDelay,
  type Margins,
  margins,
  phase,
} from "../dsp/response";
import type { Range } from "../model/axis";
import type { Channel } from "../model/channels";
import type { Curve } from "../model/curves";
import { heldSpan, linearScale, phaseScale } from "../model/fit";
import { axisFor, wholeExtent, type Scene } from "../model/scene";
import { boxAround, heldBox, planeBox } from "./plane";
import type { Column, Level, LinesPlot, Mark, Pane, PlanePlot, Trace } from "./plot";
import { legendOf, pane, tracesOf } from "./plot";

/** Real results of `.print ac vdb(out)` and the like already are a part of a response, and so is the phase of `.stb`. */
const part = ({ source }: Channel) => {
  if (source.kind !== "signal") return undefined;
  return source.name === "phase" ? "degrees" : /^[vi](m|db|p|r|i)\(/.exec(source.name)?.[1];
};

function complexOf(curve: Curve, channel: Channel): (Complex & { unit: string }) | null {
  const values = curve.values(channel.source);
  if (!values) return null;
  return { ...values, imaginary: values.imaginary ?? new Float64Array(values.real.length) };
}

const key = (name: string, { source }: Channel) => `${name} ${JSON.stringify(source)}`;

/** The real or the imaginary part, which has neither decibels nor a phase. */
const isPart = (kind: string | undefined) => kind === "r" || kind === "i";

function partOf(curve: Curve, channel: Channel): Column | null {
  const values = isPart(part(channel)) ? curve.values(channel.source) : null;
  return values && { x: curve.x, y: values.real, unit: values.unit };
}

function magnitudeOf(curve: Curve, channel: Channel): Column | null {
  const kind = part(channel);
  const values = kind === "p" || kind === "degrees" ? null : complexOf(curve, channel);
  if (!values || isPart(kind)) return null;
  const y = curve.once(key("decibels", channel), () =>
    kind === "db" ? values.real : decibels(values),
  );
  return { x: curve.x, y, unit: kind === "db" || values.unit === "" ? "dB" : `dB${values.unit}` };
}

function phaseOf(curve: Curve, channel: Channel): Column | null {
  const kind = part(channel);
  const values = complexOf(curve, channel);
  if (!values || (kind && kind !== "p" && kind !== "degrees")) return null;
  if (kind === "degrees") return { x: curve.x, y: values.real, unit: "°" };
  const y = curve.once(key("phase", channel), () =>
    kind === "p" ? values.real.map((angle) => (angle * 180) / Math.PI) : phase(values),
  );
  return { x: curve.x, y, unit: "°" };
}

function delayOf(curve: Curve, channel: Channel): Column | null {
  const angle = phaseOf(curve, channel);
  if (!angle) return null;
  const y = curve.once(key("delay", channel), () => groupDelay(curve.x, angle.y));
  return { x: curve.x, y, unit: "s" };
}

export interface Loop {
  channel: Channel;
  response: Complex;
  margins: Margins;
}

/** The loop gain in the chosen step, if a channel is one. */
export function loopOf(scene: Scene): Loop | null {
  const { loop, inverted } = scene.state.response;
  const channel = scene.shown.find(({ id }) => id === loop);
  const values = channel && !part(channel) ? complexOf(scene.curve, channel) : null;
  if (!channel || !values) return null;
  const response = inverted ? negative(values) : values;
  return { channel, response, margins: margins(scene.curve.x, response) };
}

const negative = ({ real, imaginary }: Complex): Complex => ({
  real: real.map((value) => -value),
  imaginary: imaginary.map((value) => -value),
});

export function bodePlot(scene: Scene): LinesPlot {
  const full = wholeExtent(scene);
  const log = isLog(scene, full);
  const axis = axisFor(scene, full, { title: "Frequency", unit: "Hz", log });
  const range: Range = [axis.low, axis.high];
  const loop = loopOf(scene);
  const gains = tracesOf(scene, magnitudeOf);
  const angles = tracesOf(scene, phaseOf);
  const span = heldSpan(scene, "magnitude", gains, range);
  const panes: Pane[] = [
    pane("Magnitude", commonUnit(gains, "dB"), gains, {
      ...linearScale(span && [Math.max(span[0], span[1] - 300), span[1]]),
      marks: loop ? unityMarks(loop) : [],
      levels: loop ? [{ y: 0, text: "0 dB", channel: null }] : [],
    }),
    pane("Phase", "°", angles, {
      ...phaseScale(heldSpan(scene, "phase", angles, range)),
      ...(loop ? phaseMarks(loop, scene) : {}),
    }),
  ];
  const linear = (title: string, unit: string, traces: Trace[]) =>
    panes.push(pane(title, unit, traces, linearScale(heldSpan(scene, title, traces, range), undefined, 4)));
  if (scene.state.response.delay) linear("Group delay", "s", tracesOf(scene, delayOf));
  const parts = tracesOf(scene, partOf);
  linear("Value", commonUnit(parts, ""), parts);
  const filled = panes.filter(({ traces }) => traces.length > 0);
  return { kind: "lines", axis, full, panes: filled, legend: legendOf(scene), trigger: null };
}

const commonUnit = (traces: Trace[], otherwise: string) =>
  traces.length > 0 && traces.every(({ unit }) => unit === traces[0]!.unit)
    ? traces[0]!.unit
    : otherwise;

/** `.ac lin` has equal steps, which a linear axis shows better. */
function isLog({ curve: { x } }: Scene, [low]: Range): boolean {
  if (!(low > 0) || x.length < 3) return low > 0;
  const [first, second, last] = [x[1]! - x[0]!, x[2]! - x[1]!, x[x.length - 1]! - x[x.length - 2]!];
  return Math.abs(second - first) > 1e-6 * first || Math.abs(last - first) > 1e-6 * first;
}

function unityMarks({ channel, margins }: Loop): Mark[] {
  const { unityFrequency, phaseCrossover, gainMargin } = margins;
  const mark = (x: number | null, y: number, text: string): Mark[] =>
    x === null ? [] : [{ x, y, text, channel: channel.id }];
  return [
    ...mark(unityFrequency, 0, "unity gain"),
    ...(gainMargin === null ? [] : mark(phaseCrossover, -gainMargin, "gain margin")),
  ];
}

/** The phase where the gain is 1, and the line at half a turn from which it has the margin. */
function phaseMarks({ channel, margins }: Loop, scene: Scene): { marks: Mark[]; levels: Level[] } {
  const { unityFrequency, phaseMargin } = margins;
  const angle = phaseOf(scene.curve, channel);
  if (unityFrequency === null || phaseMargin === null || !angle) return { marks: [], levels: [] };
  const y = valueAt(angle.x.map(Math.log10), angle.y, Math.log10(unityFrequency));
  return {
    marks: [{ x: unityFrequency, y, text: "phase margin", channel: channel.id }],
    levels: [{ y: y - phaseMargin, text: "", channel: channel.id }],
  };
}

export function nyquistPlot(scene: Scene): PlanePlot | null {
  const { loop, inverted, mirrored } = scene.state.response;
  const responses = (sign: 1 | -1) =>
    tracesOf(scene, (curve, channel) => {
      const values = part(channel) ? null : complexOf(curve, channel);
      if (!values) return null;
      const turn = channel.id === loop && inverted ? -1 : 1;
      const [x, y] = [scaled(values.real, turn), scaled(values.imaginary, turn * sign)];
      return { x, y, unit: values.unit };
    });
  const traces = responses(1);
  if (traces.length === 0) return null;
  const critical = loopOf(scene) !== null;
  const mirror = mirrored ? responses(-1).filter(({ kept }) => kept === undefined).map((trace) => ({ ...trace, dashed: true })) : [];
  const all = [...mirror, ...traces];
  const full = heldBox(scene, boxAround(all, critical ? [[-1.2, -0.5], [0.2, 0.5]] : []));
  const unit = commonUnit(traces, "");
  return {
    kind: "plane",
    box: planeBox(scene, full),
    full,
    square: true,
    xTitle: "Real part",
    xUnit: unit,
    yTitle: "Imaginary part",
    yUnit: unit,
    traces: all,
    marks: [],
    critical,
    legend: legendOf(scene),
  };
}

const scaled = (values: Float64Array, factor: number) =>
  factor === 1 ? values : values.map((value) => value * factor);
