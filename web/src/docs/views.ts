/** Chooses pictures for the results of any netlist, without asking the reader for scales. */

import type { SimulationResult, Waveform, WaveformSet } from "../contracts";
import { type Axis, ROWS } from "../site/controls/axis";
import type { Channel, Picture, Reading, Trace } from "../site/controls/tube";
import { engineering } from "../units";

export type View = { title: string; description: string } & (
  | { kind: "traces"; picture: Picture }
  | { kind: "values"; readings: Reading[] }
);

const CHANNELS = 6;
/** A deeper notch would leave no room for the rest. */
const MOST_DECIBELS = 120;
/** Amplitudes by frequency, which are lines and not a curve. */
const LINE_SPECTRA = new Set(["hb", "pssfreq"]);

/** `kept` is an earlier result, whose curves stay behind those of this one. */
export function views(result: SimulationResult, kept: SimulationResult | null = null): View[] {
  const groups = new Map<string, WaveformSet[]>();
  for (const set of result.sets) {
    // The table of readings below has the operating point, and the first table of `env`, `pac` and
    // `pxf` the most of what those of all products have.
    if (["op", "envharm", "pacharm", "pxfharm"].includes(set.name) || set.length === 0) continue;
    const key = `${set.analysis} ${set.name}`;
    groups.set(key, [...(groups.get(key) ?? []), set]);
  }
  return [...groups.values()].flatMap((sets) => {
    const [first] = sets;
    if (!first?.scale || first.length === 1) return [valuesView(result, sets)];
    const before = kept?.sets.filter(({ name, analysis }) => name === first.name && analysis === first.analysis);
    return tracesViews(result, sets, kept && before?.length ? { result: kept, sets: before } : null);
  });
}

/** What the netlist asks for, or else the voltages, or else everything. */
function chosen({ waves }: WaveformSet): Waveform[] {
  const requested = waves.filter((wave) => wave.requested);
  if (requested.length > 0) return requested;
  // A name with `#` belongs to the inside of a device.
  const main = waves.filter(
    ({ name, quantity }) => quantity === "logic" || /^(v\([^#]*$|s_|onoise_spectrum)/.test(name),
  );
  return main.length > 0 ? main : waves;
}

function valuesView(result: SimulationResult, sets: WaveformSet[]): View {
  const title = sets[0]?.name ?? "";
  const readings = sets.flatMap((set) =>
    chosen(set).map((wave): Reading => {
      const [real = NaN, imaginary = 0] = [wave.real[0], wave.imaginary?.[0]];
      const sign = imaginary < 0 ? "−" : "+";
      const other = imaginary === 0 ? "" : ` ${sign} j ${engineering(Math.abs(imaginary))}`;
      return [named(wave.name, result, set), engineering(real, wave.unit) + other];
    }),
  );
  return { kind: "values", title, description: `Values of ${title}`, readings };
}

const named = (name: string, { points }: SimulationResult, { point }: WaveformSet) => {
  const label = points.length > 1 ? points[point]?.label : "";
  return label ? `${name}, ${label}` : name;
};

/** One curve before it has a place on the screen. */
interface Curve {
  name: string;
  x: ArrayLike<number>;
  y: Float64Array;
  unit: string;
  isLogic: boolean;
}

/** The same analysis in an earlier result. */
interface Before {
  result: SimulationResult;
  sets: WaveformSet[];
}

type Part = (wave: Waveform) => { values: Float64Array; unit: string };

const itself: Part = ({ real, unit }) => ({ values: real, unit });
const size = ({ real, imaginary }: Waveform) => real.map((value, index) => Math.hypot(value, imaginary?.[index] ?? 0));
const decibels: Part = (wave) => {
  const values = size(wave).map((value) => 20 * Math.log10(value));
  const most = highest(values);
  return { values: values.map((value) => Math.max(value, most - MOST_DECIBELS)), unit: "dB" };
};
const degrees: Part = ({ real, imaginary }) => ({
  values: real.map((value, index) => (Math.atan2(imaginary?.[index] ?? 0, value) * 180) / Math.PI),
  unit: "°",
});

function tracesViews(result: SimulationResult, sets: WaveformSet[], before: Before | null): View[] {
  const [first] = sets;
  if (!first) return [];
  const { name } = first;
  const make = (title: string, part: Part) => {
    const kept = before ? curves(before.result, before.sets, part) : [];
    return tracesView(title, { now: curves(result, sets, part), kept }, axisOf(sets, before?.sets), name);
  };
  if (LINE_SPECTRA.has(name)) return [make(name, decibels)];
  if (!chosen(first).some(({ imaginary }) => imaginary)) return [make(name, itself)];
  if (first.scale?.quantity === "time") {
    return [make(`${name} magnitude`, (wave) => ({ values: size(wave), unit: wave.unit }))];
  }
  return [make(`${name} magnitude`, decibels), make(`${name} phase`, degrees)];
}

/** Every signal at every point of a sweep, or the first signals if that is too much for the screen. */
function curves(result: SimulationResult, sets: WaveformSet[], part: Part): Curve[] {
  const most = Math.max(Math.floor(CHANNELS / sets.length), 1);
  const signals = chosen(sets[0] as WaveformSet).slice(0, most).map(({ name }) => name);
  return signals.flatMap((signal) =>
    sets.flatMap((set) => {
      const wave = set.waves.find(({ name }) => name === signal);
      if (!wave || !set.scale) return [];
      const { values, unit } = part(wave);
      const isLogic = wave.quantity === "logic";
      return [{ name: named(signal, result, set), x: set.scale.real, y: values, unit, isLogic }];
    }),
  );
}

function tracesView(title: string, { now: curves, kept }: { now: Curve[]; kept: Curve[] }, x: Axis, set: string): View {
  // Other signals than now would have no name on the screen. Digital ones have no room for a second curve.
  const old = kept.filter((one) => !one.isLogic && curves.some(({ name, unit }) => name === one.name && unit === one.unit));
  const analog = curves.filter(({ isLogic }) => !isLogic);
  const logic = curves.filter(({ isLogic }) => isLogic);
  const units = [...new Set(analog.map(({ unit }) => unit))];
  const isNoise = title === "noise";
  const axes = new Map(
    units.map((unit) => {
      const values = [...analog, ...old].filter((curve) => curve.unit === unit).map(({ y }) => y);
      return [unit, isNoise ? decades(values, unit) : divisions(values, unit)];
    }),
  );
  const main = axes.get(units[0] ?? "") ?? { from: 0, to: 1, unit: "" };
  // Digital signals stand one below the other, under the others.
  const share = logic.length === 0 ? 1 : analog.length === 0 ? 0 : 0.55;
  const height = (1 - share) / Math.max(logic.length, 1);
  const channel = (index: number) => ((index % CHANNELS) + 1) as Channel;
  const traceOf = ({ name, x, y, unit }: Curve, index: number): Trace => {
    const axis = axes.get(unit);
    const own = unit === units[0] || !axis ? {} : { axis };
    const drawn = LINE_SPECTRA.has(set) ? stems(x, y, (axis ?? main).from) : { x, y };
    return { name, channel: channel(index), ...drawn, ...own, ...(share < 1 && { band: [0, share] }) };
  };
  const behind = old.map((one) => {
    const index = analog.findIndex(({ name }) => name === one.name);
    return { ...traceOf(one, index), kept: true };
  });
  const traces = [...behind, ...analog.map(traceOf)];
  const rows = logic.map(({ name, x, y }, index): Trace => {
    const top = share + index * height;
    const band: [number, number] = [top + height * 0.2, top + height * 0.9];
    const levels = y.map((level) => main.from + level * (main.to - main.from));
    return { name, channel: channel(analog.length + index), x, y: levels, band };
  });
  const picture: Picture = { x, y: main, traces: [...traces, ...rows], ...(logic.length > 0 && { unlabelled: true }) };
  return { kind: "traces", title, description: describe(title, curves, x) + (old.length > 0 ? KEPT : ""), picture };
}

const KEPT = ". Thin lines behind: the netlist as it is in the text";

/** A line from the bottom of the screen to each value. */
function stems(x: ArrayLike<number>, y: Float64Array, bottom: number): Pick<Trace, "x" | "y"> {
  const all = Array.from(y, (value, index) => ({ at: x[index] ?? NaN, value }));
  return {
    x: all.flatMap(({ at }) => [at, at, at]),
    y: all.flatMap(({ value }) => [bottom, value, NaN]),
  };
}

function lowest(values: ArrayLike<number>): number {
  return Array.from(values).reduce((least, value) => (Number.isFinite(value) ? Math.min(least, value) : least), Infinity);
}

function highest(values: ArrayLike<number>): number {
  return Array.from(values).reduce((most, value) => (Number.isFinite(value) ? Math.max(most, value) : most), -Infinity);
}

/** Frequencies that grow by the same factor every time call for decades. */
function axisOf([first]: WaveformSet[], [before]: WaveformSet[] = []): Axis {
  const { scale } = first ?? {};
  const values = scale?.real ?? new Float64Array();
  const [a = 0, b = 0, c = 0] = values;
  const all = [values, before?.scale?.real ?? values];
  const [from, to] = [Math.min(...all.map(lowest)), Math.max(...all.map(highest))];
  const isEven = Math.abs(c / b - b / a) < 1e-6 && b !== a;
  const isLog = scale?.quantity === "frequency" && a > 0 && isEven && to / from >= 5;
  return { from, to, unit: scale?.unit ?? "", ...(isLog && { log: true }) };
}

/** The smallest step of 1, 2 or 5 with which everything fits between eight divisions. */
export function divisions(all: ArrayLike<number>[], unit: string): Axis {
  let [least, most] = [Math.min(...all.map(lowest)), Math.max(...all.map(highest))];
  if (!(least <= most)) return { from: 0, to: 1, unit };
  // A constant is a line some way from zero, and not its rounding errors.
  if (most - least <= Math.max(Math.abs(least), Math.abs(most)) * 1e-6) {
    [least, most] = least === 0 ? [0, 1] : [Math.min(least, 0), Math.max(most, 0)];
  }
  const span = most - least;
  const power = 10 ** Math.floor(Math.log10(span / ROWS));
  for (const step of [1, 2, 5, 10, 20, 50].map((factor) => factor * power)) {
    const from = Math.floor(least / step + 1e-9) * step;
    if (from + ROWS * step < most - step * 1e-9) continue;
    // What is left over stands above and below, in whole divisions.
    const free = Math.floor((from + ROWS * step - most) / step / 2 + 1e-9);
    const start = from - free * step;
    return { from: start, to: start + ROWS * step, unit };
  }
  return { from: least, to: most, unit };
}

function decades(all: ArrayLike<number>[], unit: string): Axis {
  const positive = all.map((values) => Array.from(values).filter((value) => value > 0));
  const [least, most] = [Math.min(...positive.map(lowest)), Math.max(...positive.map(highest))];
  if (!(least <= most)) return { from: 0, to: 1, unit };
  const from = Math.floor(Math.log10(least));
  return { from: 10 ** from, to: 10 ** Math.max(Math.ceil(Math.log10(most)), from + 1), unit, log: true };
}

/** The picture in words. */
function describe(title: string, curves: Curve[], x: Axis): string {
  const range = (unit: string, from: number, to: number) => `${engineering(from, unit, 3)} to ${engineering(to, unit, 3)}`;
  const signals = curves.map(({ name, y, unit }) => `${name} from ${range(unit, lowest(y), highest(y))}`);
  return `${title}, ${range(x.unit, x.from, x.to)}: ${signals.join("; ")}`;
}
