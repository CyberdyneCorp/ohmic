/** Currents and voltages at any time, from the steps of a simulation. */

import type { OperatingValue, SimulationResult, TerminalCurrents, WaveformSet } from "../../contracts";
import { LEAST } from "../../charges";
import type { Terminal } from "./pins";

/** The place in `times` of the last one that is not after `time`. */
function indexBefore(times: ArrayLike<number>, time: number): number {
  let [low, high] = [0, times.length - 1];
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (times[middle]! <= time) low = middle;
    else high = middle - 1;
  }
  return low;
}

/** Between which two steps a time is, and how far from the first to the second. */
function placeOf(times: ArrayLike<number>, time: number): [before: number, after: number, share: number] {
  const before = Math.max(0, indexBefore(times, time));
  const after = Math.min(before + 1, times.length - 1);
  const size = (times[after] ?? 0) - (times[before] ?? 0);
  const share = size > 0 ? ((time - (times[before] ?? 0)) / size) : 0;
  return [before, after, Math.min(Math.max(share, 0), 1)];
}

/** Volts or amperes that are only rounding errors. */
const NOISE = 1e-13;
/** The share of the largest current of a net that may be missing in the sum: rounding, and tolerances. */
const IMBALANCE = 1e-3;
/** Below this share of the voltages, one end of their range is as good as ground. */
const LITTLE = 1e-3;
/** Times at which the range of a voltage is looked for, and the share of short peaks to leave out. */
const LOOKS = 400;
const PEAKS = 0.01;

export interface Sources {
  /** The terminals of each pin. */
  pins: readonly (readonly Terminal[])[];
  /** The names of the nodes whose voltages count. */
  nodes: readonly string[];
  /** The voltages of 0 and 1 at digital nodes, which have no voltage in the result. */
  levels?: ReadonlyMap<string, readonly [low: number, high: number]>;
}

export class Recording {
  /** Seconds. Both are 0 for an operating point. */
  readonly start: number;
  readonly end: number;
  /** Amperes that count as large, whatever short peaks there are. */
  readonly reference: number;
  /** Between which voltages the nodes are, with ground and without short peaks. */
  readonly volts: readonly [low: number, high: number];
  /** How often the largest current swings, as far as one can tell. */
  readonly cycles: number;
  /** What the pins and nodes have at the last time that was asked for. */
  readonly currents: Float64Array;
  readonly voltages: Float64Array;
  readonly #from: TerminalCurrents;
  readonly #scale: Float64Array;
  /** For every pin, the columns whose sum it takes. */
  readonly #columns: number[][];
  readonly #waves: (Float64Array | null)[];
  readonly #set: WaveformSet;
  #row: [before: number, after: number, share: number] = [0, 0, 0];

  constructor(from: TerminalCurrents, set: WaveformSet, { pins, nodes, levels }: Sources) {
    const columns = new Map(from.terminals.map(({ element, index }, at) => [`${element} ${index}`, at]));
    const waves = new Map(set.waves.map((wave) => [wave.name, wave]));
    this.#from = from;
    this.#set = set;
    this.#columns = pins.map((terminals) =>
      terminals.flatMap(([element, index]) => columns.get(`${element} ${index}`) ?? []),
    );
    this.#waves = nodes.map((node) => {
      const { real, quantity } = waves.get(`v(${node})`) ?? {};
      if (!real || quantity !== "logic") return real ?? null;
      const [low, high] = levels?.get(node) ?? [0, 0];
      return real.map((level) => low + level * (high - low));
    });
    this.#scale = set.scale?.real ?? new Float64Array(1);
    this.start = from.times[0] ?? 0;
    this.end = from.times.at(-1) ?? 0;
    this.currents = new Float64Array(pins.length);
    this.voltages = new Float64Array(nodes.length);
    const strengths = this.#columns.map((own) => this.#strength(own));
    this.reference = strengths.reduce((a, b) => Math.max(a, b), 0);
    this.cycles = this.#swings(this.#columns[strengths.indexOf(this.reference)] ?? []);
    this.volts = this.#range();
  }

  /**
   * Whether the currents into these pins add up to nothing. If not, there is something
   * at their net that the drawing does not show.
   */
  isBalanced(pins: readonly number[]): boolean {
    const own = pins.map((pin) => this.#columns[pin] ?? []);
    const most = own.reduce((so, columns) => Math.max(so, this.#strength(columns)), 0);
    return this.#strength(own.flat()) <= Math.max(IMBALANCE * most, LEAST * this.reference);
  }

  get isSteady(): boolean {
    return this.end <= this.start;
  }

  /** Fills `currents` and `voltages`. Between two steps they follow a straight line. */
  read(time: number): void {
    const { times } = this.#from;
    const [before, after, share] = placeOf(times, time);
    this.#columns.forEach((own, pin) => {
      const first = this.#sum(own, before);
      this.currents[pin] = first + (this.#sum(own, after) - first) * share;
    });
    this.#row = placeOf(this.#scale, time);
    const [row, next, part] = this.#row;
    this.#waves.forEach((wave, node) => {
      const first = wave?.[row] ?? 0;
      this.voltages[node] = first + ((wave?.[next] ?? first) - first) * part;
    });
  }

  /** A signal of the result at the time that was read last. */
  valueOf(signal: string): OperatingValue | null {
    const wave = this.#set.waves.find(({ name }) => name === signal);
    if (!wave) return null;
    const [before, after, share] = this.#row;
    const [first = NaN, second = first] = [wave.real[before], wave.real[after]];
    const value = first + (second - first) * share;
    return { name: signal, unit: wave.unit, value: Math.abs(value) < NOISE ? 0 : value };
  }

  #sum(columns: readonly number[], row: number): number {
    const { terminals, values } = this.#from;
    let sum = 0;
    for (const column of columns) sum += values[row * terminals.length + column] ?? 0;
    return sum;
  }

  /** The root of the mean square over time, which short peaks change little. */
  #strength(columns: readonly number[]): number {
    const { times } = this.#from;
    if (this.isSteady) return Math.abs(this.#sum(columns, 0));
    let sum = 0;
    let last = this.#sum(columns, 0) ** 2;
    for (let row = 1; row < times.length; row++) {
      const square = this.#sum(columns, row) ** 2;
      sum += ((last + square) / 2) * (times[row]! - times[row - 1]!);
      last = square;
    }
    return Math.sqrt(sum / (this.end - this.start));
  }

  /** Counts how often a current rises past its mean, by more than a ripple. */
  #swings(columns: readonly number[]): number {
    const { times } = this.#from;
    const values = Array.from(times, (_, row) => this.#sum(columns, row));
    let mean = 0;
    for (let row = 1; row < times.length; row++) {
      mean += ((values[row - 1]! + values[row]!) / 2) * (times[row]! - times[row - 1]!);
    }
    mean /= this.end - this.start || 1;
    const band = 0.1 * values.reduce((most, value) => Math.max(most, Math.abs(value - mean)), 0);
    let count = 0;
    let isLow = false;
    for (const value of values) {
      if (value < mean - band) isLow = true;
      else if (isLow && value > mean + band) [count, isLow] = [count + 1, false];
    }
    return count;
  }

  /** The voltages for most of the time. A spike would take the colour from all others. */
  #range(): [number, number] {
    const rows = Array.from({ length: LOOKS }, (_, look) =>
      indexBefore(this.#scale, this.start + ((this.end - this.start) * look) / (LOOKS - 1)),
    );
    let [low, high] = [0, 0];
    for (const wave of this.#waves) {
      if (!wave) continue;
      const values = Float64Array.from(rows, (row) => wave[row] ?? 0).sort();
      low = Math.min(low, values[LOOKS * PEAKS]!);
      high = Math.max(high, values[LOOKS * (1 - PEAKS) - 1]!);
    }
    const least = LITTLE * (high - low);
    return [low > -least ? 0 : low, high < least ? 0 : high];
  }
}

/** What a result has to show, or why it has nothing. */
export type Found = { from: TerminalCurrents; set: WaveformSet } | { reason: string };

const MOVING = ["tran", "op"];

/** Whether a result could have currents, if the request asked for them. */
export const hasMoving = ({ analyses }: SimulationResult): boolean =>
  analyses.some(({ name }) => MOVING.includes(name));

/** The moving picture of a transient analysis, or else the operating point. */
export function findCurrents(result: SimulationResult): Found {
  for (const name of MOVING) {
    for (const from of result.currents) {
      const set = result.sets.find(({ id }) => id === from.table);
      if (set?.name === name && set.length > 0) return { from, set };
    }
  }
  if (result.status !== "done") return { reason: "This run gave no currents." };
  if (hasMoving(result)) return { reason: "The last run did not ask for currents. Run the circuit to see them." };
  const names = [...new Set(result.analyses.map(({ name }) => `.${name}`))].join(" and ");
  return { reason: `${names || "This run"} has no currents to show. Add .tran or .op.` };
}
