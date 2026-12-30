/** The results of `.loadpull`: quantities over the Smith chart, and where they are best. */

import type { WaveformSet } from "../../contracts";
import { contoursAt, levelsFor, type Line, type Samples, samplesOf } from "../dsp/contours";
import { emptyPlaces, hasCell, type Lattice, latticeOf } from "../dsp/lattice";
import { fromPolar, type Point, rereferenced } from "../dsp/smith";
import { isDetermined, surfaceOf, valueOn } from "../dsp/surface";
import type { Curve, Table } from "./curves";
import type { Scene } from "./scene";

export interface Quantity {
  /** The column of the table `loadpull`. */
  column: string;
  title: string;
  unit: string;
  /** What names its best place in the table `loadpullinfo`. */
  best: string;
  /** Whether the lowest value is the best, as for what two tones make beside them. */
  isLowestBest?: boolean;
}

/** The gain is best where the power is, as the source could always give the same. */
export const QUANTITIES: readonly Quantity[] = [
  { column: "pout_dbm", title: "Output power", unit: "dBm", best: "pout" },
  { column: "gain", title: "Transducer gain", unit: "dB", best: "pout" },
  { column: "power_gain", title: "Power gain", unit: "dB", best: "power_gain" },
  { column: "efficiency", title: "Efficiency", unit: "%", best: "efficiency" },
  { column: "pae", title: "Power-added efficiency", unit: "%", best: "pae" },
  { column: "im3", title: "Third-order products", unit: "dBc", best: "im3", isLowestBest: true },
  { column: "im5", title: "Fifth-order products", unit: "dBc", best: "im5", isLowestBest: true },
  { column: "oip3_dbm", title: "Third-order intercept", unit: "dBm", best: "oip3" },
];

/** Whether there are places on the chart; `.save` may have left them out. */
export const hasPlaces = ({ name, waves }: Pick<WaveformSet, "name" | "waves">): boolean => {
  const has = (...columns: string[]) => columns.every((column) => waves.some((wave) => wave.name === column));
  return name === "loadpull" && (has("re", "im") || has("mag", "deg"));
};

export const quantitiesIn = ({ signals }: Table): Quantity[] =>
  QUANTITIES.filter(({ column }) => signals.some(({ name }) => name === column));

/** What the settings choose, as far as the table has it: one quantity, two or none. */
export function chosenQuantities({ table, state }: Scene): Quantity[] {
  const all = quantitiesIn(table);
  const { first, second } = state.smith;
  const one = all.find(({ column }) => column === first) ?? all[0];
  const other = all.find(({ column }) => column === second);
  return [one, other === one ? undefined : other].filter((quantity) => quantity !== undefined);
}

const column = (curve: Curve, name: string): Float64Array | null =>
  curve.values({ kind: "signal", name })?.real ?? null;

export const shownValues = (curve: Curve, { column: name }: Quantity): Float64Array =>
  column(curve, name) ?? new Float64Array(0);

/** Between points, powers are followed in watts: they end at 0 at the rim, where decibels have no end. */
const isLevel = ({ unit }: Quantity) => unit.startsWith("dB");
const linear = (quantity: Quantity, value: number) => (isLevel(quantity) ? 10 ** (value / 10) : value);
const shown = (quantity: Quantity, value: number) => (isLevel(quantity) ? 10 * Math.log10(value) : value);

export function placesOf(curve: Curve): Point[] {
  return curve.once("places", () => {
    const [re, im] = [column(curve, "re"), column(curve, "im")];
    if (re && im) return Array.from(re, (value, i) => ({ re: value, im: im[i]! }));
    const [mag, deg] = [column(curve, "mag"), column(curve, "deg")];
    return mag && deg ? Array.from(mag, (value, i) => fromPolar(value, deg[i]!)) : [];
  });
}

/** How many points have no solution, also while the table that tells it is still missing. */
export function failuresOf(curve: Curve): number {
  const { x } = curve;
  return summary(curve, "failed") ?? (x.length > 0 ? x[x.length - 1]! - x[0]! + 1 - x.length : 0);
}

function gridOf(curve: Curve): Lattice | null {
  const failed = failuresOf(curve);
  return curve.once(`lattice ${failed}`, () => latticeOf(placesOf(curve), curve.x, failed));
}

/** Places inside the grid for which no solution was found, as far as the grid tells them. */
export function holesOf(curve: Curve): Point[] {
  const failed = failuresOf(curve);
  return curve.once(`empty places ${failed}`, () => {
    const lattice = gridOf(curve);
    const empty = lattice ? emptyPlaces(lattice) : [];
    // A source-pull leaves out the rim. With still more empty places, others were never asked for either.
    const inside = empty.filter(({ re, im }) => Math.hypot(re, im) < 1 - 1e-9);
    return [empty, inside].find(({ length }) => length <= failed) ?? [];
  });
}

function samplesFor(curve: Curve, quantity: Quantity): Samples | null {
  return curve.once(`samples ${quantity.column} ${failuresOf(curve)}`, () => {
    const lattice = gridOf(curve);
    const values = shownValues(curve, quantity).map((value) => linear(quantity, value));
    return lattice && samplesOf(surfaceOf(lattice, values));
  });
}

/** The value at a place, or NaN where the points around it do not tell. */
export function valueAtPlace(curve: Curve, quantity: Quantity, place: Point): number {
  const samples = samplesFor(curve, quantity);
  return samples ? shown(quantity, valueOn(samples.surface, place)) : NaN;
}

export interface Contour {
  level: number;
  lines: Line[];
}

/** 1, or -1 where low values are the good ones. */
const signOf = ({ isLowestBest }: Quantity) => (isLowestBest ? -1 : 1);

/** Lines at round levels from the best value on. All steps on the screen have the same levels. */
export function contoursOf(scene: Scene, quantity: Quantity): { step: number; contours: Contour[] } {
  const { curves, curve, state } = scene;
  const sign = signOf(quantity);
  const values = curves.flatMap((curve) => Array.from(shownValues(curve, quantity), (value) => sign * value));
  const { step, levels } = levelsFor(values, state.smith.steps[quantity.unit === "%" ? "percent" : "decibel"]);
  const samples = samplesFor(curve, quantity);
  if (!samples?.surface.isDetermined) return { step, contours: [] };
  const contours = levels.map((good) => {
    const level = sign * good;
    const lines = curve.once(`contour ${quantity.column} ${level} ${failuresOf(curve)}`, () => contoursAt(samples, linear(quantity, level)));
    return { level, lines };
  });
  return { step, contours };
}

const ENOUGH =
  "Three values in each direction of a rectangle are enough, or five angles with two magnitudes, one of which can be 0.";

/** Why there is no line between the points of a step, in sentences, or `null` when there can be some. */
export function withoutContours(curve: Curve): string | null {
  const lattice = gridOf(curve);
  if (!lattice) return `the points are not on a polar or rectangular grid. ${ENOUGH}`;
  return curve.once(`without contours ${failuresOf(curve)}`, () => {
    if (!isDetermined(lattice)) {
      return `the points are too few, or all lie on one circle or on two lines, so that many different surfaces fit them. ${ENOUGH}`;
    }
    return hasCell(lattice) ? null : "every cell of the grid lacks a point at one of its corners.";
  });
}

/** A value of the table `loadpullinfo` that belongs to a step. */
export function summary(curve: Curve, name: string): number | null {
  return curve.summary?.waves.find((wave) => wave.name === name)?.real[0] ?? null;
}

/** The impedance in the middle of the chart, if anything tells. */
export function referenceOf(curve: Curve): number | null {
  const given = summary(curve, "z0");
  if (given !== null) return given;
  const [r, x] = [column(curve, "r"), column(curve, "x")];
  return curve.once("reference", () => {
    // The impedance at any point leads back to it.
    for (const [i, { re, im }] of placesOf(curve).entries()) {
      const size = (1 - re) ** 2 + im ** 2;
      const real = 1 - re ** 2 - im ** 2;
      if (r && real > 0.01) return Number(((r[i]! * size) / real).toPrecision(9));
      if (x && Math.abs(im) > 0.01) return Number(((x[i]! * size) / (2 * im)).toPrecision(9));
    }
    return null;
  });
}

export interface Optimum {
  value: number;
  place: Point;
  /** Whether the search ended at the end of the grid. */
  isAtEdge: boolean;
  /** Whether it is a solution of its own, or else the best point of the grid. */
  isSearched: boolean;
}

export function optimumOf(curve: Curve, quantity: Quantity): Optimum | null {
  const { best } = quantity;
  const [re, im] = [summary(curve, `${best}_re`), summary(curve, `${best}_im`)];
  const most = summary(curve, `${best}_${quantity.isLowestBest ? "min" : "max"}`);
  const available = summary(curve, "pavs");
  if (re !== null && im !== null && most !== null) {
    const levels: Record<string, number> = {
      pout_dbm: 10 * Math.log10(1e3 * most),
      gain: available === null ? NaN : 10 * Math.log10(most / available),
    };
    const value = levels[quantity.column] ?? most;
    if (Number.isFinite(value)) {
      return { value, place: { re, im }, isAtEdge: summary(curve, `${best}_edge`) === 1, isSearched: true };
    }
  }
  const values = shownValues(curve, quantity);
  const sign = signOf(quantity);
  const highest = values.reduce((most, value) => (sign * value > most ? sign * value : most), -Infinity);
  const value = sign * highest;
  const place = placesOf(curve)[values.indexOf(value)];
  return place && Number.isFinite(value) ? { value, place, isAtEdge: false, isSearched: false } : null;
}

/** The best place of another step, on the chart of the measured one. */
export function onChartOf(curve: Curve, other: Curve, place: Point): Point {
  const [to, from] = [referenceOf(curve), referenceOf(other)];
  return to === null || from === null ? place : rereferenced(place, from, to);
}
