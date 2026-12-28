/** Curves against a swept value, and the density of noise against frequency. */

import { cut } from "../dsp/crossings";
import { integratedNoise } from "../dsp/response";
import type { Range } from "../model/axis";
import { heldSpan, linearScale, logScale } from "../model/fit";
import { axisFor, wholeExtent, nameOf, type Scene } from "../model/scene";
import { type Column, legendOf, type LinesPlot, pane, type Trace, tracesOf } from "./plot";

/** One pane for each unit, so that every value can be read from an axis. */
export function sweepPlot(scene: Scene): LinesPlot {
  const full = wholeExtent(scene);
  const { scale } = scene.table;
  const title = scale && scale.quantity !== "other" ? `Swept ${scale.quantity}` : "Swept value";
  const axis = axisFor(scene, full, { title, unit: scale?.unit ?? "" });
  const traces = tracesOf(scene, (curve, { source }): Column | null => {
    const values = curve.values(source);
    if (!values) return null;
    return { ...rising(curve.x, values.real), unit: values.unit };
  });
  const units = [...new Set(traces.map(({ unit }) => unit))];
  const panes = units.map((unit) => {
    const group = traces.filter((trace) => trace.unit === unit);
    const fitting = linearScale(heldSpan(scene, unit, group, [axis.low, axis.high]));
    return pane(TITLES[unit] ?? "", unit, group, fitting);
  });
  return { kind: "lines", axis, full, panes, legend: legendOf(scene), trigger: null };
}

const TITLES: Record<string, string> = { V: "Voltage", A: "Current", W: "Power" };

/** A sweep may run down. The other parts of the scope need it to rise. */
const turnedAround = new WeakMap<Float64Array, Float64Array>();

function rising(x: Float64Array, y: Float64Array): { x: Float64Array; y: Float64Array } {
  if (x.length < 2 || x[x.length - 1]! >= x[0]!) return { x, y };
  const reversed = (values: Float64Array) => {
    const known = turnedAround.get(values) ?? values.slice().reverse();
    turnedAround.set(values, known);
    return known;
  };
  return { x: reversed(x), y: reversed(y) };
}

export function noisePlot(scene: Scene): LinesPlot {
  const full = wholeExtent(scene);
  const axis = axisFor(scene, full, { title: "Frequency", unit: "Hz", log: full[0] > 0 });
  const traces: Trace[] = tracesOf(scene, (curve, { source }) => {
    const values = curve.values(source);
    return values && { x: curve.x, y: values.real, unit: values.unit };
  });
  const scale = logScale(heldSpan(scene, "density", traces, [axis.low, axis.high]));
  const unit = traces[0]?.unit ?? "";
  const panes = [pane("Density", unit, traces, { ...scale, log: true })];
  return { kind: "lines", axis, full, panes, legend: legendOf(scene), trigger: null };
}

/** The RMS noise between two frequencies, for every channel in the chosen step. */
export function noiseWithin(scene: Scene, [from, to]: Range): { name: string; rms: number }[] {
  return scene.shown.flatMap((channel) => {
    const values = scene.curve.values(channel.source);
    if (!values) return [];
    const { x, y } = cut(scene.curve.x, values.real, from, to);
    return [{ name: nameOf(scene, channel), rms: integratedNoise(x, y) }];
  });
}
