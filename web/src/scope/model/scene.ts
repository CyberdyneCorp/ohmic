/** What a view gets to see: the state together with the table on the screen. */

import { extremesOf } from "../dsp/decimate";
import type { Operand } from "../dsp/maths";
import { type Axis, limited, type Range } from "./axis";
import { type Channel, keptChannels, withAutomaticGains } from "./channels";
import { type Curve, sourceName, type Table } from "./curves";
import { follow, type Hold } from "./hold";
import type { State, ViewName } from "./state";

export interface Scene {
  state: State;
  table: Table;
  view: ViewName;
  /** Every channel, with scales. */
  channels: Channel[];
  /** The channels that are on. A bus shows only against time. */
  shown: Channel[];
  /** The steps that are not hidden. */
  curves: Curve[];
  /** The step for measurements. */
  curve: Curve;
  /** Whether more points will come, so that costly things can wait. */
  running: boolean;
  /** What scales have to show. */
  hold: Hold;
}

export function sceneOf(state: State, table: Table, view: ViewName, running: boolean, hold = follow): Scene | null {
  const visible = table.curves.filter(({ label }) => !state.hiddenCurves.has(label));
  const curves = visible.length > 0 ? visible : table.curves;
  const chosen = table.curves[state.curve];
  const curve = chosen && curves.includes(chosen) ? chosen : curves[0];
  if (!curve) return null;
  const channels = withAutomaticGains(channelsOf(state, table), table, hold);
  const shown = channels.filter(({ on, source }) => on && (view === "time" || source.kind !== "bus"));
  return { state, table, view, channels, shown, curves, curve, running, hold };
}

/** Those that the user set up, or a good start. */
export const channelsOf = (state: State, table: Table): Channel[] =>
  keptChannels(state.channels[table.key] ?? [], table);

export const nameOf = ({ table }: Scene, { source }: Channel): string =>
  sourceName(source, table.kind === "time" ? "t" : "x");

/** The channels with a waveform, which buses have not. */
export const withValues = (scene: Scene): Scene => ({
  ...scene,
  shown: scene.shown.filter(({ source }) => source.kind !== "bus"),
});

/** The chosen channel, or the first one that is on. */
export const pick = ({ shown }: Scene, id: number | null): Channel | undefined =>
  shown.find((channel) => channel.id === id) ?? shown[0];

/** The chosen channel, or else one with `out` in its name, or else the last one. */
export const pickOutput = ({ shown }: Scene, id: number | null): Channel | undefined =>
  shown.find((channel) => channel.id === id) ??
  shown.find(({ source }) => /out/.test(sourceName(source))) ??
  shown[shown.length - 1];

/** From the first to the last point of all steps. A sweep may run backwards. */
export function extent(curves: readonly Curve[]): Range {
  let [low, high] = [Infinity, -Infinity];
  for (const { x } of curves) {
    const [from, to] = extremesOf(x).of(0, x.length);
    low = Math.min(low, from);
    high = Math.max(high, to);
  }
  if (!Number.isFinite(low) || !Number.isFinite(high)) return [0, 1];
  return high > low ? [low, high] : [low, low + (Math.abs(low) || 1)];
}

/** The axis of a view, with the part of it that the user chose. */
export function axisFor(
  { state, view }: Scene,
  full: Range,
  about: { title: string; unit: string; log?: boolean; origin?: number },
): Axis {
  const { title, unit, log = false, origin = 0 } = about;
  const chosen = state.ranges[view];
  const [low, high] = chosen ? limited([chosen[0] + origin, chosen[1] + origin], full, log) : full;
  return { low, high, log, unit, title, origin };
}

/** The real values of a channel in a step. */
export const realValues = (curve: Curve, channel: Channel): Operand | null =>
  curve.values(channel.source);
