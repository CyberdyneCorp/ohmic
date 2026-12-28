/** The spectrum analyser. */

import { extremesOf } from "../dsp/decimate";
import { type Analysed, analysed, analysedRange, levelOf, scaleUnit } from "../model/analysis";
import type { Range } from "../model/axis";
import type { Channel } from "../model/channels";
import { heldSpan, linearScale } from "../model/fit";
import { axisFor, pickOutput, type Scene } from "../model/scene";
import { legendOf, type LinesPlot, type Mark, pane, type Trace, tracesOf } from "./plot";
import { timeAxis } from "./time";

const screenRange = (scene: Scene): Range => {
  const { low, high } = timeAxis(scene);
  return [low, high];
};

export const analysedPart = (scene: Scene): Range => analysedRange(scene, screenRange(scene));

/** The spectrum of the channel that is analysed, in the chosen step. */
export function mainSpectrum(scene: Scene): { channel: Channel; found: Analysed } | null {
  const channel = pickOutput(scene, scene.state.spectrum.channel);
  const found = channel && analysed(scene, scene.curve, channel, analysedPart(scene));
  return channel && found ? { channel, found } : null;
}

export function spectrumPlot(scene: Scene): LinesPlot | null {
  const { scale, log } = scene.state.spectrum;
  const part = analysedPart(scene);
  let full: Range | null = null;
  const traces = tracesOf(scene, (curve, channel) => {
    const found = analysed(scene, curve, channel, part);
    if (!found) return null;
    const { frequencies, spectrum, unit } = found;
    const first = log ? spectrum.binWidth : 0;
    const last = frequencies[frequencies.length - 1]!;
    full = full ? [Math.min(full[0], first), Math.max(full[1], last)] : [first, last];
    return { x: frequencies, y: found.levels(scale), unit: scaleUnit(scale, unit) };
  });
  if (!full) return null;
  full = scene.hold(`${scene.table.key} frequencies ${log}`, full);
  const axis = axisFor(scene, full, { title: "Frequency", unit: "Hz", log });
  const units = new Set(traces.map(({ unit }) => unit));
  const unit = units.size === 1 ? [...units][0]! : scale === "linear" ? "" : "dB";
  const vertical = scale === "linear" ? amplitudes(scene, traces, axis) : decibels(scene, traces);
  const title = scale === "linear" ? "RMS value" : "Level";
  const main = pane(title, unit, traces, { ...vertical, marks: harmonicMarks(scene) });
  return { kind: "lines", axis, full, panes: [main], legend: legendOf(scene), trigger: null };
}

function amplitudes(scene: Scene, traces: Trace[], { low, high }: { low: number; high: number }) {
  const span = heldSpan(scene, "amplitude", traces, [low, high]);
  return linearScale(span && [0, span[1] * 1.05]);
}

/** From a round level above everything down, so that it stays when the view moves. */
function decibels({ state, hold, table }: Scene, traces: Trace[]) {
  const { log, depth, scale } = state.spectrum;
  // A logarithmic axis has no place for the mean value in bin 0.
  const tops = traces.map(({ y }) => extremesOf(y).of(log ? 1 : 0, y.length)[1]);
  const now = Math.max(...tops.filter(Number.isFinite), -300);
  const [, highest] = hold(`${table.key} ${scale}`, [now, now]);
  const high = Math.ceil((highest + 3) / 10) * 10;
  const step = depth > 120 ? 40 : depth > 60 ? 20 : 10;
  const ticks = Array.from({ length: Math.floor(depth / step) + 1 }, (_, i) => high - i * step);
  return { low: high - depth, high, ticks };
}

/** The fundamental is 1, its harmonics count up. */
function harmonicMarks(scene: Scene): Mark[] {
  const { markers, scale } = scene.state.spectrum;
  const main = mainSpectrum(scene);
  const quality = main?.found.quality.quality;
  if (!markers || !main || !quality) return [];
  const { fundamental, harmonics } = quality;
  const { binWidth } = main.found.spectrum;
  const levels = main.found.levels(scale);
  const lines = [{ order: 1, ...fundamental }, ...harmonics];
  return lines.map(({ order, frequency, level }) => {
    // A density has no lines, so the mark goes to the top of the trace.
    const y = scale === "density" ? levels[Math.round(frequency / binWidth)]! : levelOf(main.found, scale, level);
    return { x: frequency, y, text: String(order), channel: main.channel.id };
  });
}
