/** The oscilloscope itself: voltages and currents against time. */

import { crossings } from "../dsp/crossings";
import { extremesOf } from "../dsp/decimate";
import type { Range } from "../model/axis";
import type { Radix } from "../dsp/states";
import { bitName } from "../model/bus";
import { bitGain, type Channel, ROWS } from "../model/channels";
import type { Curve } from "../model/curves";
import { axisFor, wholeExtent, pick, type Scene, withValues } from "../model/scene";
import { engineering } from "../../units";
import { type Column, legendOf, type LinesPlot, pane, type Trace, tracesOf } from "./plot";

export interface Trigger {
  channel: Channel;
  level: number;
  /** The times of all edges. */
  edges: number[];
  /** The one that the screen shows. */
  event: number;
}

/** The edges that the trigger finds in the chosen step; `null` when it is off. */
export function triggerOf(scene: Scene): Trigger | null {
  const { on, level: wanted, rising, event } = scene.state.trigger;
  const channel = pick(withValues(scene), scene.state.trigger.channel);
  const values = channel && scene.curve.values(channel.source);
  if (!on || !values) return null;
  const { real } = values;
  const [low, high] = extremesOf(real).of(0, real.length);
  const level = wanted ?? (low + high) / 2;
  const key = `edges ${level} ${JSON.stringify(channel.source)}`;
  const found = scene.curve.once(key, () =>
    crossings(scene.curve.x, real, level, (high - low) / 50),
  );
  const edges = rising ? found.rising : found.falling;
  return { channel, level, edges, event: Math.min(event, Math.max(edges.length - 1, 0)) };
}

/** The time that labels count from. */
export function originOf(scene: Scene): number {
  const trigger = triggerOf(scene);
  return trigger?.edges[trigger.event] ?? 0;
}

export function timeAxis(scene: Scene) {
  const { scale } = scene.table;
  const about = { title: "Time", unit: scale?.unit ?? "s", origin: originOf(scene) };
  return axisFor({ ...scene, view: "time" }, wholeExtent(scene), about);
}

/** In the legend, behind the name of a bus. */
const RADIX_SIGNS: Record<Radix, string> = {
  hexadecimal: "hex",
  unsigned: "unsigned",
  signed: "signed",
  binary: "binary",
};

const NOTHING = new Float64Array(0);

/** The numbers of several steps would cover each other, so a bus shows only the chosen one. */
function timeColumn(scene: Scene, curve: Curve, { source, radix }: Channel): Column | null {
  const states = curve.states(source);
  const values = curve.values(source);
  if (values) {
    const column = { x: curve.x, y: values.real, unit: values.unit };
    return states ? { ...column, digital: { states, radix: "binary" } } : column;
  }
  return states && curve === scene.curve ? { x: curve.x, y: NOTHING, unit: "", digital: { states, radix } } : null;
}

/** The bits of open buses, each in a lane of its own. */
function bitTraces({ curve, shown }: Scene): Trace[] {
  return shown.flatMap((channel): Trace[] => {
    const { id, source, open } = channel;
    if (source.kind !== "bus" || !open) return [];
    return source.bits.flatMap((signal, place) => {
      const states = curve.bit(signal, curve.threshold(source));
      if (!states) return [];
      const name = bitName(source, place);
      return {
        ...{ channel: id, name, unit: "", step: curve.label, x: curve.x, y: NOTHING },
        ...{ gain: bitGain(channel, place), tone: 1, strong: true },
        digital: { states, radix: "binary", bit: name.slice(source.name.length) },
      };
    });
  });
}

export function timePlot(scene: Scene): LinesPlot {
  const axis = timeAxis(scene);
  const traces = tracesOf(scene, (curve, channel) => timeColumn(scene, curve, channel), ({ gain }) => gain);
  traces.push(...bitTraces(scene));
  const scaleText = ({ source, gain, radix }: Channel) => {
    const unit = scene.curve.values(source)?.unit ?? "";
    return source.kind === "bus" ? RADIX_SIGNS[radix] : `${engineering(gain.perDivision, unit, 3)}/div`;
  };
  const legend = legendOf(scene, scaleText);
  const trigger = triggerOf(scene);
  const full: Range = wholeExtent(scene);
  return {
    kind: "lines",
    axis,
    full,
    panes: [pane("", "", traces, { low: -ROWS / 2, high: ROWS / 2 })],
    legend,
    trigger: trigger && { level: trigger.level, channel: trigger.channel },
  };
}
