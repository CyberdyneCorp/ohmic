/** Curves in a plane: one channel against another. */

import { extremesOf } from "../dsp/decimate";
import type { Range } from "../model/axis";
import { wholeExtent, nameOf, pick, type Scene } from "../model/scene";
import type { Box } from "../model/state";
import { legendOf, type PlanePlot, type Trace, tracesOf } from "./plot";
import { timeAxis } from "./time";
import { indexAt } from "../dsp/crossings";

/** A box around all traces and some points, with a margin. */
export function boxAround(traces: readonly Trace[], points: [x: number, y: number][] = []): Box {
  const range = (values: Float64Array[], more: number[]): Range => {
    const ends = values.flatMap((column) => extremesOf(column).of(0, column.length));
    const finite = [...ends, ...more].filter(Number.isFinite);
    const [low, high] = finite.length > 0 ? [Math.min(...finite), Math.max(...finite)] : [0, 1];
    const margin = (high - low) * 0.06 || Math.abs(low) * 0.1 || 1;
    return [low - margin, high + margin];
  };
  return {
    x: range(traces.map(({ x }) => x), points.map(([x]) => x)),
    y: range(traces.map(({ y }) => y), points.map(([, y]) => y)),
  };
}

export const heldBox = ({ hold, table, view }: Scene, { x, y }: Box): Box => ({
  x: hold(`${table.key} ${view} x`, x),
  y: hold(`${table.key} ${view} y`, y),
});

/** What the user chose, unless it lies beside everything. */
export function planeBox({ state, view }: Scene, full: Box): Box {
  const box = state.boxes[view];
  if (!box) return full;
  const beside = (a: Range, b: Range) => a[0] > b[1] || a[1] < b[0];
  return beside(box.x, full.x) || beside(box.y, full.y) ? full : box;
}

export const horizontalChannel = (scene: Scene) => pick(scene, scene.state.xyChannel);

export function xyPlot(scene: Scene): PlanePlot | null {
  const horizontal = horizontalChannel(scene);
  if (!horizontal) return null;
  const { low, high } = partOf(scene);
  const others = { ...scene, shown: scene.shown.filter(({ id }) => id !== horizontal.id) };
  const traces = tracesOf(others, (curve, channel) => {
    const [x, y] = [curve.values(horizontal.source), curve.values(channel.source)];
    if (!x || !y) return null;
    const [first, last] = [indexAt(curve.x, low), indexAt(curve.x, high) + 1];
    const key = `xy ${first} ${last}`;
    const piece = curve.once(`${key} ${JSON.stringify([horizontal.source, channel.source])}`, () => ({
      x: x.real.subarray(first, last),
      y: y.real.subarray(first, last),
    }));
    return { ...piece, unit: y.unit };
  });
  const full = heldBox(scene, boxAround(traces));
  const units = new Set(traces.map(({ unit }) => unit));
  return {
    kind: "plane",
    box: planeBox(scene, full),
    full,
    square: false,
    xTitle: nameOf(scene, horizontal),
    xUnit: scene.curve.values(horizontal.source)?.unit ?? "",
    yTitle: others.shown.map((channel) => nameOf(scene, channel)).join(", "),
    yUnit: units.size === 1 ? [...units][0]! : "",
    traces,
    marks: [],
    critical: false,
    legend: legendOf(others),
  };
}

/** What the time view shows, or all of a sweep. */
function partOf(scene: Scene): { low: number; high: number } {
  if (scene.table.kind === "time") return timeAxis(scene);
  const [low, high] = wholeExtent(scene);
  return { low, high };
}
