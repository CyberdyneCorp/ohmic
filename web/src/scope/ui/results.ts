/** What the scope measures: tables and remarks below the screen. */

import { h } from "../../dom";
import { engineering } from "../../units";
import { cut, valueAt } from "../dsp/crossings";
import { type Measures, measure } from "../dsp/measure";
import { levelOf, scaleUnit } from "../model/analysis";
import type { Range } from "../model/axis";
import { numberOf, writeStates } from "../dsp/states";
import { nameOf, type Scene, withValues } from "../model/scene";
import type { Digital, LinesPlot, Plot, Trace } from "../views/plot";
import { loopOf } from "../views/response";
import { isPull } from "../views/smith";
import { mainSpectrum } from "../views/spectrum";
import { noiseWithin } from "../views/sweep";
import { addChart } from "./chart";
import { WINDOW_TITLES } from "./controls";
import { dataTable, percent, reading } from "./tables";

export interface Results {
  tables: HTMLElement[];
  remarks: string[];
}

export function resultsOf(scene: Scene, plot: Plot | null): Results {
  const tables: HTMLElement[] = [];
  const remarks: string[] = [];
  const cursors = scene.state.cursors[scene.view];
  if (plot?.kind === "lines" && cursors) tables.push(cursorTable(plot, cursors));
  if (scene.table.curves.length > 1 && scene.view !== "xy" && !isPull(scene)) {
    remarks.push(`Values are those of the step ${scene.curve.label}.`);
  }
  switch (scene.view) {
    case "time":
      if (plot?.kind === "lines") {
        const range = rangeOf(plot, cursors ?? null);
        if (withValues(scene).shown.length > 0) tables.push(measurementTable(scene, range, Boolean(cursors)));
        tables.push(...changeTables(plot, range, Boolean(cursors)));
      }
      break;
    case "spectrum":
      addSpectrum(scene, tables, remarks);
      break;
    case "bode":
      addMargins(scene, tables, remarks);
      break;
    case "nyquist":
      addMargins(scene, tables, remarks);
      break;
    case "smith":
      if (plot?.kind === "smith") addChart(scene, plot, tables, remarks);
      break;
    case "noise":
      if (plot?.kind === "lines") tables.push(noiseTable(scene, plot));
      break;
    default:
      break;
  }
  return { tables, remarks };
}

const channelsOf = (scene: Scene) =>
  scene.shown.map((channel) => ({ text: nameOf(scene, channel), channel: channel.id }));

const ROWS: [text: string, of: (measures: Measures, unit: string) => string][] = [
  ["Minimum", ({ minimum }, unit) => reading(minimum, unit)],
  ["Maximum", ({ maximum }, unit) => reading(maximum, unit)],
  ["Peak to peak", ({ peakToPeak }, unit) => reading(peakToPeak, unit)],
  // What is left of a sine after whole periods is rounding.
  ["Mean", ({ mean, peakToPeak }, unit) => reading(Math.abs(mean) < 1e-9 * peakToPeak ? 0 : mean, unit)],
  ["RMS", ({ rms }, unit) => reading(rms, unit)],
  ["Frequency", ({ frequency }) => reading(frequency, "Hz")],
  ["Period", ({ period }) => reading(period, "s")],
  ["Duty cycle", ({ duty }) => percent(duty)],
  ["Rise time, 10 to 90 %", ({ rise }) => reading(rise, "s")],
  ["Fall time, 90 to 10 %", ({ fall }) => reading(fall, "s")],
  ["Overshoot", ({ overshoot }) => percent(overshoot)],
];

/** Between the cursors when there are some, else of all that the screen shows. */
const rangeOf = ({ axis }: LinesPlot, cursors: Range | null): Range =>
  cursors ? [Math.min(...cursors), Math.max(...cursors)] : [axis.low, axis.high];

/** Rows of a table of changes. More would hide what follows below. */
const MOST_CHANGES = 12;

/** For each bus the values that it takes, one after the other. */
function changeTables({ axis, panes }: LinesPlot, [low, high]: Range, isBetween: boolean): HTMLElement[] {
  const buses = panes.flatMap(({ traces }) =>
    traces.filter(({ digital }) => digital && digital.states.width > 1),
  );
  return buses.map(({ name, channel, digital }) => {
    const { states, radix } = digital!;
    const first = Math.max(0, states.at(low));
    const last = states.at(high);
    const count = Math.max(0, last - first + 1);
    const rows = Array.from({ length: Math.min(count, MOST_CHANGES) }, (_, row) => [
      reading(states.times[first + row]! - axis.origin, axis.unit),
      writeStates(states.value(first + row), radix),
    ]);
    if (count > MOST_CHANGES) rows.push([`${count - MOST_CHANGES} more`, ""]);
    return dataTable({
      title: `Values of ${name} ${isBetween ? "between the cursors" : "on the screen"}`,
      head: [{ text: "From" }, { text: "Value", channel }],
      rows,
    });
  });
}

function measurementTable(full: Scene, [low, high]: Range, isBetween: boolean): HTMLElement {
  const scene = withValues(full);
  const found = scene.shown.map((channel) => {
    const values = scene.curve.values(channel.source);
    if (!values) return null;
    const measures = scene.curve.once(`measure ${low} ${high} ${JSON.stringify(channel.source)}`, () =>
      measure(cut(scene.curve.x, values.real, low, high)),
    );
    return measures && { measures, unit: values.unit };
  });
  return dataTable({
    title: isBetween ? "Measured between the cursors" : "Measured on the screen",
    head: [{ text: "" }, ...channelsOf(scene)],
    rows: ROWS.map(([text, of]) => [
      text,
      ...found.map((entry) => (entry ? of(entry.measures, entry.unit) : "–")),
    ]),
  });
}

/** Traces of the measured step, with their pane where there are several. */
export function chosenTraces({ panes }: LinesPlot): { trace: Trace; title: string }[] {
  return panes.flatMap(({ traces, title }) =>
    traces
      .filter(({ strong }) => strong)
      .map((trace) => ({ trace, title: panes.length > 1 && title ? title.toLowerCase() : "" })),
  );
}

/** The curve of a kept run that belongs to a trace: of the same step, or the only one. */
export function keptBeside({ panes }: LinesPlot, trace: Trace): Trace | undefined {
  const pane = panes.find(({ traces }) => traces.includes(trace));
  const mine = pane?.traces.filter(({ channel, kept }) => channel === trace.channel && kept !== undefined) ?? [];
  return mine.find(({ step }) => step === trace.step) ?? (mine.length === 1 ? mine[0] : undefined);
}

const traceValue = ({ x, y }: Trace, at: number): number => valueAt(x, y, at);

/** What a trace has at a place, as a text. */
export function traceReading(trace: Trace, at: number): string {
  const { digital, unit, x } = trace;
  if (!digital) return reading(traceValue(trace, at), unit);
  const { states, radix } = digital;
  const index = at <= (x[x.length - 1] ?? NaN) ? states.at(at) : -1;
  return index < 0 ? "–" : writeStates(states.value(index), radix);
}

/** B − A of a digital trace, if both are numbers. */
function step({ states, radix }: Digital, a: number, b: number): string {
  const [first, second] = [states.at(a), states.at(b)].map((index) =>
    index < 0 ? null : numberOf(states.value(index), radix === "signed"),
  );
  return typeof first === "bigint" && typeof second === "bigint" ? String(second - first).replace("-", "−") : "–";
}

function cursorTable(plot: LinesPlot, [a, b]: Range): HTMLElement {
  const { axis } = plot;
  const rows = [
    [axis.title, reading(a - axis.origin, axis.unit), reading(b - axis.origin, axis.unit), reading(b - a, axis.unit)],
  ];
  if (axis.unit === "s") rows.push(["1 / Δt", "", "", reading(a === b ? null : 1 / Math.abs(b - a), "Hz")]);
  if (axis.log && a > 0) rows.push(["Decades", "", "", String(Number(Math.log10(b / a).toFixed(3)))]);
  for (const { trace, title } of chosenTraces(plot)) {
    const name = [trace.name, title].filter(Boolean).join(" ");
    const { unit, digital } = trace;
    if (digital) {
      rows.push([name, traceReading(trace, a), traceReading(trace, b), step(digital, a, b)]);
      const other = keptBeside(plot, trace);
      if (other) rows.push([`${name}, ${other.kept}`, traceReading(other, a), traceReading(other, b), ""]);
      continue;
    }
    const values = [traceValue(trace, a), traceValue(trace, b)] as const;
    // A difference of levels is a ratio, whatever they refer to.
    const difference = unit.startsWith("dB") ? "dB" : unit;
    const row = (text: string, [first, second]: readonly [number, number], of = unit) =>
      rows.push([text, reading(first, of), reading(second, of), reading(second - first, difference)]);
    row(name, values);
    const other = keptBeside(plot, trace);
    if (!other) continue;
    const before = [traceValue(other, a), traceValue(other, b)] as const;
    row(`${name}, ${other.kept}`, before);
    row(`${name}, difference`, [values[0] - before[0], values[1] - before[1]], difference);
  }
  const head = ["", "A", "B", "B − A"].map((text) => ({ text }));
  return dataTable({ title: "Cursors", head, rows });
}

const count = (number: number, what: string) => `${number} ${what}${number === 1 ? "" : "s"}`;

const decibels = (value: number) => reading(value, "dB");

function addSpectrum(scene: Scene, tables: HTMLElement[], remarks: string[]): void {
  const main = mainSpectrum(scene);
  if (!main) return;
  const { channel, found } = main;
  const { spectrum, unit, samples, from, to, periods, error, quality } = found;
  const name = nameOf(scene, channel);
  const resolution = engineering(spectrum.binWidth, "Hz", 3);
  const length = engineering(to - from, "s");
  remarks.push(
    `${samples.length} samples of ${length}${periods ? ` (${count(periods, "period")})` : ""}, ` +
      `${WINDOW_TITLES[spectrum.window]} window, bins ${resolution} apart.`,
  );
  if (samples.length < (scene.state.spectrum.size ?? 0)) {
    remarks.push("With this many channels and steps, each gets fewer points than chosen.");
  }
  if (scene.state.spectrum.whole && !periods) {
    remarks.push("No repeating signal was found, so the range is not cut to whole periods.");
  }
  remarks.push(
    `The simulator chose its own time steps. Making them equal adds an error of about ` +
      `${engineering(error, unit, 2)} RMS to ${name}; lines below that are not reliable.`,
  );
  if (quality.quality) {
    const { fundamental, thd, thdNoise, snr, sinad, sfdr } = quality.quality;
    const rows = [
      ["Fundamental", engineering(fundamental.frequency, "Hz", 6)],
      ["Level, RMS", reading(fundamental.level, unit)],
      ["THD", `${percent(thd)} (${decibels(20 * Math.log10(thd))})`],
      ["THD+N", `${percent(thdNoise)} (${decibels(20 * Math.log10(thdNoise))})`],
      ["SNR", decibels(snr)],
      ["SINAD", decibels(sinad)],
      ["SFDR", reading(sfdr, "dBc")],
    ];
    tables.push(dataTable({ title: "Purity", head: [{ text: "" }, { text: name, channel: channel.id }], rows }));
  } else {
    remarks.push(`${name}: ${quality.problem}`);
  }
  tables.push(peakTable(scene, main));
}

/** The highest lines, with the number of those that are harmonics. */
function peakTable(scene: Scene, { channel, found }: NonNullable<ReturnType<typeof mainSpectrum>>) {
  const { spectrum, unit, quality } = found;
  const scale = scene.state.spectrum.scale === "carrier" ? "carrier" : "decibel";
  const first = quality.quality?.fundamental.frequency;
  const orderOf = (frequency: number) => {
    const order = first ? Math.round(frequency / first) : 0;
    const near = first && Math.abs(frequency - order * first) < 1.5 * spectrum.binWidth;
    return near && order > 0 ? String(order) : "";
  };
  return dataTable({
    title: "Highest lines",
    head: [
      { text: "Frequency", channel: channel.id },
      { text: "Harmonic" },
      { text: "RMS" },
      { text: scaleUnit(scale, unit) },
    ],
    rows: found.peaks().map(({ frequency, level }) => [
      engineering(frequency, "Hz", 5),
      orderOf(frequency),
      reading(level, unit),
      reading(levelOf(found, scale, level), "dB").replace(" dB", ""),
    ]),
  });
}

function addMargins(scene: Scene, tables: HTMLElement[], remarks: string[]): void {
  const loop = loopOf(scene);
  if (!loop) {
    remarks.push("Choose the channel that is the gain of a loop to see its margins.");
    return;
  }
  const { unityFrequency, phaseMargin, phaseCrossover, gainMargin } = loop.margins;
  const none = (value: number | null, text: string) => (value === null ? "none in this range" : text);
  tables.push(
    dataTable({
      title: "Stability",
      head: [{ text: "" }, { text: nameOf(scene, loop.channel), channel: loop.channel.id }],
      rows: [
        ["Unity-gain frequency", none(unityFrequency, reading(unityFrequency, "Hz"))],
        ["Phase margin", none(phaseMargin, reading(phaseMargin, "°"))],
        ["Phase reaches −180° at", none(phaseCrossover, reading(phaseCrossover, "Hz"))],
        ["Gain margin", none(gainMargin, reading(gainMargin, "dB"))],
      ],
    }),
  );
  remarks.push("The margins take the gain T of a loop whose closed gain has 1 + T below.");
}

function noiseTable(scene: Scene, { axis }: LinesPlot): HTMLElement {
  const cursors = scene.state.cursors.noise;
  const [from, to] = cursors
    ? [Math.min(...cursors), Math.max(...cursors)]
    : [axis.low, axis.high];
  const between = `${engineering(from, "Hz", 3)} to ${engineering(to, "Hz", 3)}`;
  return dataTable({
    title: `Noise from ${between}`,
    head: [{ text: "" }, { text: "RMS" }],
    rows: noiseWithin(scene, [from, to]).map(({ name, rms }) => [name, engineering(rms)]),
  });
}

/** Tables without an axis, such as a transfer function or poles. */
export function valueTables(scene: Scene): HTMLElement[] {
  const { sets, title, signals, curves } = scene.table;
  const text = (value: number | undefined, imaginary: number | undefined, unit: string) => {
    if (value === undefined) return "–";
    if (!imaginary) return reading(value, unit);
    const sign = imaginary < 0 ? "−" : "+";
    return `${reading(value, "")} ${sign} ${reading(Math.abs(imaginary), "")}j ${unit}`.trim();
  };
  // Every row of every step is a column. Most tables have one.
  const columns = sets.flatMap((set) => Array.from({ length: set.length }, (_, row) => ({ set, row })));
  const steps = curves.some(({ label }) => label !== "");
  const heads = columns.map((_, index) => ({ text: steps ? (curves[index]?.label ?? "") : columns.length > 1 ? String(index + 1) : "Value" }));
  const rows = signals.map(({ name }) => [
    name,
    ...columns.map(({ set, row }) => {
      const wave = set.waves.find((wave) => wave.name === name);
      return text(wave?.real[row], wave?.imaginary?.[row], wave?.unit ?? "");
    }),
  ]);
  return [h("div", {}, dataTable({ title, head: [{ text: "" }, ...heads], rows }))];
}
