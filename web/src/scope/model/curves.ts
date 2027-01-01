/** The tables of a result, put together so that one signal is one family of curves. */

import type { Bus, SimulationResult, Waveform, WaveformSet } from "../../contracts";
import { type Operand, combine, type MathsOperation, isSingle, unitOf } from "../dsp/maths";
import { engineering } from "../../units";
import { extremesOf } from "../dsp/decimate";
import { bitTrace, type BusTrace, busTrace } from "../dsp/states";
import type { BusSource } from "./bus";
import { partsOverTime } from "./envelopes";
import { hasPlaces } from "./pull";

/** Below this difference between the voltages of all bits nothing counts as switching. */
const SMALLEST_SWING = 1e-3;

/** What a channel shows: a signal, a bus, or something calculated from one or two signals. */
export type Source =
  | { kind: "signal"; name: string }
  | BusSource
  | { kind: "maths"; operation: MathsOperation; a: string; b: string };

const SIGNS = { sum: "+", difference: "−", product: "×", ratio: "÷" };

/** A name for people, which is also unique. */
export function sourceName(source: Source, scale = "t"): string {
  if (source.kind !== "maths") return source.name;
  const { operation, a, b } = source;
  if (operation === "derivative") return `d ${a} / d${scale}`;
  if (operation === "integral") return `∫ ${a} d${scale}`;
  return `${a} ${SIGNS[operation]} ${b}`;
}

/** The rows of a table that belong to one line: one step, or one round of an outer sweep. */
export class Curve {
  /** Such as `r=1k`; empty when there is only one. */
  readonly label: string;
  readonly x: Float64Array;
  /** The single values that the same analysis gave at the same step, if it has a table of them. */
  summary: WaveformSet | null = null;
  readonly #set: WaveformSet;
  readonly #rows: [first: number, last: number];
  readonly #known = new Map<string, unknown>();

  constructor(set: WaveformSet, label: string, first: number, last: number) {
    this.#set = set;
    this.#rows = [first, last];
    this.label = label;
    this.x = set.scale?.real.subarray(first, last) ?? new Float64Array(0);
  }

  /** Calculates something once. Curves never change, so it stays right. */
  once<Value>(key: string, calculate: () => Value): Value {
    if (!this.#known.has(key)) this.#known.set(key, calculate());
    return this.#known.get(key) as Value;
  }

  /** The values of a channel, or `null` when a signal is missing, and for a bus. */
  values(source: Source): Operand | null {
    if (source.kind === "bus") return null;
    return this.once(`values ${sourceName(source)}`, () => {
      if (source.kind === "signal") return this.#column(source.name);
      const a = this.#column(source.a);
      const b = isSingle(source.operation) ? a : this.#column(source.b);
      if (!a || !b) return null;
      const unit = unitOf(source.operation, a.unit, b.unit, this.#set.scale?.unit ?? "");
      return { ...combine(source.operation, this.x, a, b), unit };
    });
  }

  /** What a bus or a digital node shows when, or `null` for other sources. */
  states(source: Source): BusTrace | null {
    if (source.kind === "bus") {
      const threshold = this.threshold(source);
      const key = `states ${threshold} ${source.bits.join(" ")}`;
      return this.once(key, () => {
        const bits = source.bits.map((name) => this.bit(name, threshold));
        return bits.every((bit) => bit !== null) ? busTrace(bits) : null;
      });
    }
    if (source.kind !== "signal" || this.#wave(source.name)?.quantity !== "logic") return null;
    return this.bit(source.name, 0);
  }

  /** The states of one signal. The threshold is for one on an analog node. */
  bit(name: string, threshold: number): BusTrace | null {
    return this.once(`bit ${threshold} ${name}`, () => {
      const wave = this.#wave(name);
      const values = this.#column(name)?.real;
      if (!wave || !values) return null;
      const isDigital = wave.quantity === "logic";
      return bitTrace(this.x, { values, threshold: isDigital ? null : threshold, openings: wave.openings ?? null });
    });
  }

  /** Where the bits of a bus are divided when nobody says it. */
  threshold({ threshold, bits }: BusSource): number {
    return threshold ?? this.#middle(bits);
  }

  /**
   * Half way between the lowest and the highest voltage of all bits. Bits that differ by less than
   * a tenth all have one level, and only 0 V beside them can tell which.
   */
  #middle(bits: readonly string[]): number {
    let [low, high] = [Infinity, -Infinity];
    for (const name of bits) {
      const values = this.#wave(name)?.quantity === "logic" ? null : this.#column(name)?.real;
      if (!values) continue;
      const [from, to] = extremesOf(values).of(0, values.length);
      [low, high] = [Math.min(low, from), Math.max(high, to)];
    }
    if (!(high - low >= Math.max(Math.abs(low), Math.abs(high)) / 10)) {
      [low, high] = [Math.min(low, 0), Math.max(high, 0)];
    }
    // Without a signal everything is 0.
    return high - low < SMALLEST_SWING ? SMALLEST_SWING : (low + high) / 2;
  }

  readonly #wave = (name: string): Waveform | undefined => this.#set.waves.find((wave) => wave.name === name);

  #column(name: string): Operand | null {
    const wave = this.#wave(name);
    if (!wave) return null;
    const [first, last] = this.#rows;
    return {
      real: wave.real.subarray(first, last),
      imaginary: wave.imaginary?.subarray(first, last) ?? null,
      unit: wave.unit,
    };
  }
}

/** Decides which views fit. */
export type TableKind = "time" | "response" | "ports" | "noise" | "sweep" | "pull" | "values";

export interface Table {
  /** The same in the next run when it asks for the same analyses. */
  key: string;
  title: string;
  kind: TableKind;
  signals: Waveform[];
  /** The vectors of Verilog modules. */
  buses: readonly Bus[];
  scale: Waveform | null;
  curves: Curve[];
  sets: WaveformSet[];
}

const TITLES: Record<string, string> = {
  op: "Operating point",
  dc: "DC sweep",
  tran: "Transient",
  ac: "AC",
  noise: "Noise",
  tf: "Transfer",
  sens: "Sensitivity",
  pz: "Poles and zeros",
  sp: "S-parameters",
  disto: "Distortion",
  stb: "Loop gain",
  stbinfo: "Loop gain, margins",
  pnoise: "Periodic noise",
  pnoiseinfo: "Periodic noise, summary",
  pac: "Periodic AC",
  pacharm: "Periodic AC, all products",
  pacinfo: "Periodic AC, summary",
  pxf: "Periodic transfer",
  pxfharm: "Periodic transfer, all products",
  pxfinfo: "Periodic transfer, summary",
  loadpull: "Load-pull",
  loadpullinfo: "Load-pull, best impedances",
  env: "Envelopes",
  envharm: "Envelopes of all harmonics",
  envfft: "Spectrum around the carrier",
  envinfo: "Modulated signal, summary",
  losses: "Losses of devices",
  ratings: "Use of ratings",
};

function kindOf(set: WaveformSet): TableKind {
  const { scale, name, waves } = set;
  if (!scale) return "values";
  if (hasPlaces(set)) return "pull";
  if (name === "sp") return "ports";
  if (scale.quantity === "time") return "time";
  if (name === "noise") return "noise";
  // Phase noise is in decibels, which a logarithmic scale cannot show.
  if (name === "pnoise") return waves.some((wave) => wave.name === "phase_noise") ? "sweep" : "noise";
  return scale.quantity === "frequency" ? "response" : "sweep";
}

export function tablesOf(result: SimulationResult): Table[] {
  const tables = new Map<string, Table>();
  const seen = new Map<string, number>();
  for (const set of result.sets.map(partsOverTime)) {
    const place = `${set.point} ${set.name}`;
    const nth = (seen.get(place) ?? 0) + 1;
    seen.set(place, nth);
    const key = nth > 1 ? `${set.name} ${nth}` : set.name;
    const curves = curvesOf(set, result.points[set.point]?.label ?? "");
    if (set.name === "loadpull") for (const curve of curves) curve.summary = summaryOf(result, set);
    const known = tables.get(key);
    if (known) {
      known.curves.push(...curves);
      known.sets.push(set);
      continue;
    }
    const title = (TITLES[set.name] ?? capital(set.name)) + (nth > 1 ? ` ${nth}` : "");
    const { scale, waves: signals, buses = [] } = set;
    tables.set(key, { key, title, kind: kindOf(set), signals, buses, scale, curves: [...curves], sets: [set] });
  }
  return [...tables.values()];
}

const summaryOf = ({ sets }: SimulationResult, { point, analysis }: WaveformSet): WaveformSet | null =>
  sets.find((set) => set.name === "loadpullinfo" && set.point === point && set.analysis === analysis) ?? null;

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** Finished tables keep their curves, and with them all that was calculated. */
const split = new WeakMap<WaveformSet, Curve[]>();

function curvesOf(set: WaveformSet, point: string): Curve[] {
  const known = split.get(set);
  if (known) return known;
  const curves: Curve[] = [];
  const label = (row: number) => [point, ...set.outer.map((wave) => outerLabel(wave, row))];
  const starts = (row: number) =>
    row === 0 || set.outer.some(({ real }) => real[row] !== real[row - 1]);
  let first = 0;
  for (let row = 1; row <= set.length; row++) {
    if (row < set.length && (set.outer.length === 0 || !starts(row))) continue;
    curves.push(new Curve(set, label(first).filter(Boolean).join(", "), first, row));
    first = row;
  }
  split.set(set, curves);
  return curves;
}

/** The sweep of a source is called `sweep(vgs)`. */
function outerLabel({ name, unit, real }: Waveform, row: number): string {
  const short = /^sweep\((.*)\)$/.exec(name)?.[1] ?? name;
  return `${short}=${engineering(real[row] ?? NaN, unit, 3).replace(" ", "")}`;
}
