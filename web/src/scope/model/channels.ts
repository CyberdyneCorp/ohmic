/** The channels of the instrument, and how they start out. */

import type { Waveform } from "../../contracts";
import { sourceOf } from "./bus";
import type { Curve, Source, Table } from "./curves";
import { follow } from "./hold";
import { extremesOf } from "../dsp/decimate";
import type { Radix } from "../dsp/states";
import { nextStep, roundUp } from "../dsp/ticks";

/** As many as there are colours. */
export const MOST_CHANNELS = 6;
/** How many come up when the netlist does not say which signals matter. */
const FIRST_CHANNELS = 3;
/** How many buses come up beside the signals that it names. */
const FIRST_BUSES = 2;
export const ROWS = 8;

/** How values become divisions of the screen: `value / perDivision + position`. */
export interface Gain {
  /** Whether it follows the signal. It ends when somebody turns a knob. */
  automatic: boolean;
  perDivision: number;
  /** Divisions above the middle at which zero lies. */
  position: number;
}

export interface Channel {
  /** From 1 to 6. It chooses the colour. */
  id: number;
  source: Source;
  on: boolean;
  gain: Gain;
  /** How the numbers of a bus are written. */
  radix: Radix;
  /** Whether the bits of a bus have lanes of their own below it. */
  open: boolean;
}

const FIRST_GAIN: Gain = { automatic: true, perDivision: 1, position: 0 };

/**
 * The requested signals, or some voltages, buses and digital levels of named nodes that change.
 * Buses of modules come up beside requested signals too, which cannot name them.
 */
export function firstChannels({ signals, buses, curves }: Table): Channel[] {
  const requested = signals.filter((signal) => signal.requested);
  // Waves that change tell so within a few points, which matters for large results.
  const changes = ({ name }: Waveform) =>
    curves.some((curve) => {
      const values = curve.values({ kind: "signal", name })?.real;
      const first = values?.[0] ?? 0;
      return values?.some((value) => Math.abs(value - first) > 1e-9 * Math.abs(first)) ?? false;
    });
  const lively = signals.filter(changes);
  const useful = lively.length > 0 ? lively : signals;
  const outside = useful.filter(({ name }) => !name.includes("#"));
  const voltages = outside.filter(({ quantity }) => quantity === "voltage");
  const levels = outside.filter(({ quantity }) => quantity === "logic");
  const switching = new Set(useful.map(({ name }) => name));
  const active = buses.filter(({ bits }) => bits.some((name) => switching.has(name)));
  const inBuses = new Set(active.flatMap(({ bits }) => bits));
  const digital = [...active.map(sourceOf), ...levels.filter(({ name }) => !inBuses.has(name)).map(signalOf)];
  const nodes = [...voltages.slice(0, FIRST_CHANNELS).map(signalOf), ...digital.slice(0, FIRST_CHANNELS)];
  const plenty = nodes.length > 0 ? nodes : (outside.length > 0 ? outside : useful).slice(0, FIRST_CHANNELS).map(signalOf);
  const asked = [...requested.map(signalOf), ...active.slice(0, FIRST_BUSES).map(sourceOf)];
  const chosen = requested.length > 0 ? asked.slice(0, MOST_CHANNELS) : plenty;
  return chosen.reduce<Channel[]>(added, []);
}

const signalOf = ({ name }: Waveform): Source => ({ kind: "signal", name });

/** With one more channel; the last one makes room when all are in use. */
export function added(channels: Channel[], source: Source): Channel[] {
  const kept = channels.slice(0, MOST_CHANNELS - 1);
  const used = new Set(kept.map(({ id }) => id));
  let id = 1;
  while (used.has(id)) id++;
  const channel: Channel = { id, source, on: true, gain: FIRST_GAIN, radix: "hexadecimal", open: false };
  return [...kept, channel].sort((a, b) => a.id - b.id);
}

/** Those whose signals still exist, or fresh ones when none does. */
export function keptChannels(channels: Channel[], table: Table): Channel[] {
  const names = new Set(table.signals.map(({ name }) => name));
  const parts = (source: Source) =>
    source.kind === "signal" ? [source.name] : source.kind === "bus" ? source.bits : [source.a, source.b];
  const exists = ({ source }: Channel) => parts(source).every((name) => names.has(name));
  const kept = channels.filter(exists);
  return kept.length > 0 ? kept : firstChannels(table);
}

type Range = [low: number, high: number];

function rangeOf(source: Source, curves: readonly Curve[]): Range | null {
  let [low, high] = [Infinity, -Infinity];
  for (const curve of curves) {
    const values = curve.values(source)?.real;
    if (!values) continue;
    const range = curve.once(`range ${JSON.stringify(source)}`, () =>
      extremesOf(values).of(0, values.length),
    );
    low = Math.min(low, range[0]);
    high = Math.max(high, range[1]);
  }
  return Number.isFinite(low) && Number.isFinite(high) ? [low, high] : null;
}

/**
 * A round scale that shows all of a range, with zero on a line if it fits.
 * `top` is where the room for it ends, in divisions above the middle.
 */
export function gainFor([low, high]: Range, top = ROWS / 2): Gain {
  const size = Math.max(Math.abs(low), Math.abs(high));
  const flat = high - low <= 1e-9 * size;
  // Beside other signals a constant needs its place between zero and itself.
  if (flat && size > 0 && top < ROWS / 2) return gainFor([Math.min(low, 0), Math.max(high, 0)], top);
  const [rows, center] = [top + ROWS / 2, (top - ROWS / 2) / 2];
  let perDivision = flat ? roundUp(size / 3 || 1) : roundUp((high - low) / (rows - 1));
  for (;;) {
    const middle = (low + high) / 2 / perDivision;
    // Zero on a line when it is on the screen, else the middle in the middle.
    const position = -Math.round((middle - center) * 2) / 2 || 0;
    const fits = (value: number) => Math.abs(value / perDivision + position - center) <= rows / 2 - 0.2;
    if (flat || (fits(low) && fits(high))) {
      const zero = flat && size > 0 && Math.abs(size / perDivision) <= 3 ? 0 : position;
      return { automatic: true, perDivision, position: zero };
    }
    perDivision = nextStep(perDivision, 1);
  }
}

/** From one lane to the next, in heights of a level. */
const PITCH = 1.25;

/** The scale of `count` digital signals in the upper `rows` divisions, which many of them fill. */
function laneScale(count: number, rows: number): number {
  const needed = (count * PITCH) / rows;
  return [0.5, 1].find((perDivision) => needed <= perDivision) ?? Math.ceil(4 * needed) / 4;
}

/** The divisions for digital signals beside others: half of them, or more for many. */
const rowsBeside = (count: number): number => Math.max(ROWS / 2, Math.min(5.5, (count * PITCH) / 2.5));

/** How many lanes a channel takes: one, and one for each bit of an open bus. */
export const lanesOf = ({ source, open }: Channel): number => (source.kind === "bus" && open ? 1 + source.bits.length : 1);

/** The scale of a bit of an open bus, by its place from the highest one. It moves with the bus. */
export const bitGain = ({ gain }: Channel, place: number): Gain => ({
  ...gain,
  position: gain.position - ((place + 1) * PITCH) / gain.perDivision,
});

/** The scale of one of `count` digital signals, which lie below each other from the top. */
function laneFor(index: number, count: number, rows: number): Gain {
  const perDivision = laneScale(count, rows);
  // Zero is at the bottom of the lane. A quarter of a division stays free at the top.
  const position = ROWS / 2 - 0.2 - (1 + index * PITCH) / perDivision;
  return { automatic: true, perDivision, position };
}

/**
 * Scales for the channels that follow their signals. Channels with the same
 * unit share one, so that they can be compared, unless one would become tiny.
 * Digital signals would hide each other, so each has a lane of its own, in the
 * upper part where there are other signals, which then stay below the lanes.
 */
export function withAutomaticGains(channels: Channel[], { key, signals, curves }: Table, hold = follow): Channel[] {
  const heldRange = (source: Source): Range | null => {
    const [low, high] = rangeOf(source, curves) ?? [];
    if (low === undefined || high === undefined) return null;
    const held = hold(`${key} ${JSON.stringify(source)}`, [low, high]);
    return [held[0], held[1]];
  };
  const ranges = new Map(channels.map(({ id, source }) => [id, heldRange(source)]));
  const unit = ({ source }: Channel) => curves[0]?.values(source)?.unit ?? "";
  const isLevel = ({ source }: Channel) =>
    source.kind === "bus" ||
    source.kind === "signal" && signals.find(({ name }) => name === source.name)?.quantity === "logic";
  const lanes = channels.filter((channel) => channel.on && channel.gain.automatic && isLevel(channel));
  const isAlone = channels.every((channel) => !channel.on || isLevel(channel));
  const count = lanes.reduce((sum, channel) => sum + lanesOf(channel), 0);
  const rows = isAlone ? ROWS : rowsBeside(count);
  const top = ROWS / 2 - (count * PITCH) / laneScale(count, rows);
  return channels.map((channel) => {
    const lane = lanes.indexOf(channel);
    if (lane >= 0) {
      const above = lanes.slice(0, lane).reduce((sum, channel) => sum + lanesOf(channel), 0);
      return { ...channel, gain: laneFor(above, count, rows) };
    }
    const own = ranges.get(channel.id);
    if (!channel.gain.automatic || !own) return channel;
    const shared = channels
      .filter((other) => other.on && other.gain.automatic && unit(other) === unit(channel))
      .flatMap((other) => ranges.get(other.id) ?? [])
      .concat(own);
    const [single, common] = [gainFor(own, top), gainFor([Math.min(...shared), Math.max(...shared)], top)];
    const tiny = common.perDivision > 8 * single.perDivision;
    return { ...channel, gain: tiny ? single : common };
  });
}

/** The next scale up or down. Zero stays where it is if it can be seen, else the middle. */
export function turned({ perDivision, position }: Gain, direction: number): Gain {
  const next = nextStep(perDivision, direction);
  const moved = Math.abs(position) <= ROWS / 2 ? position : (position * perDivision) / next;
  return { automatic: false, perDivision: next, position: moved };
}
