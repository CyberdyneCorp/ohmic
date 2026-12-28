/**
 * Sliders for values: what each one changes, its positions, and a range that
 * suits the value. A slider keeps numbers only; the value itself stays where it
 * is, in the part or in the statement, so the netlist always agrees with it.
 */

import type { SchematicComponent, SchematicDocument, SchematicSlider } from "../../contracts";
import { definitionOf, type Parameter, type Rule } from "./catalogue";
import { update } from "./edit";
import { elementName } from "./names";
import { paramsIn, withParam } from "./params";
import { mistakeOf, parametersInUse, parseNumber, valueOf } from "./values";

/** More would not leave room for anything else. */
export const MOST_SLIDERS = 20;
/** Positions of a decade, and of a linear scale without a step of its own. */
const FINE = 100;
const MOST_POSITIONS = 100_000;
const NUMBERS: ReadonlySet<Rule> = new Set(["positive", "not-negative", "number", "percent"]);
/** Units of quantities that people think of in decades. */
const DECADES: ReadonlySet<string> = new Set(["Ω", "F", "H", "Hz", "s"]);

/** What a slider changes, as it is now. */
export interface Target {
  /** Such as `R1` or `V1 amplitude`. */
  name: string;
  /** Such as `R1, Resistance`. */
  title: string;
  unit: string;
  /** As typed. */
  text: string;
  /** `null` for an expression or a mistake. */
  value: number | null;
  component: SchematicComponent | null;
  parameter: Parameter | null;
}

type Key = Pick<SchematicSlider, "component" | "key">;

export const isSame = (a: Key, b: Key): boolean => a.component === b.component && a.key === b.key;

/** Whether a parameter is a number that could move. */
export const canSlide = ({ rule, choices }: Parameter): boolean => !choices && NUMBERS.has(rule);

/** What a slider changes, or `null` while the drawing does not have it. */
export function targetOf(document: SchematicDocument, { component: id, key }: Key): Target | null {
  if (id === null) {
    const param = paramsIn(document.directives).find(({ name }) => name === key);
    if (!param) return null;
    const { name, text } = param;
    return { name, title: `Parameter ${name}`, unit: "", text, value: parseNumber(text), component: null, parameter: null };
  }
  const component = document.components.find((one) => one.id === id);
  const parameter = component && parametersInUse(component).find((one) => one.key === key);
  if (!component || !parameter || !canSlide(parameter)) return null;
  const text = valueOf(component, parameter);
  const { label, unit } = parameter;
  const name = elementName(component);
  // The first words say enough, as in `Wiper, from first pin`.
  const [short = ""] = label.split(",");
  const isMain = key === "value";
  return {
    ...{ name: isMain ? name : `${name} ${short.toLowerCase()}`, title: `${name}, ${label}`, unit },
    ...{ text, value: parseNumber(text), component, parameter },
  };
}

// Ranges

type Range = Pick<SchematicSlider, "low" | "high" | "log" | "step">;

/** 1, 2 or 5 times a power of ten, not above the value. */
function roundDown(value: number): number {
  const decade = 10 ** Math.floor(Math.log10(value) + 1e-9);
  const digit = [5, 2, 1].find((one) => one * decade <= value * (1 + 1e-9)) ?? 1;
  return tidy(digit * decade);
}

const tidy = (value: number): number => Number(value.toPrecision(12));

/** A range around a value: a decade to both sides, or from 0 to twice the value. */
export function rangeFor({ value, unit, parameter }: Pick<Target, "value" | "unit" | "parameter">): Range {
  const now = value ?? 0;
  const rule = parameter?.rule ?? "number";
  if (rule === "percent") return { low: 0, high: 100, log: false, step: 1 };
  if (parameter?.key === "coupling") return { low: 0.01, high: 1, log: false, step: 0.01 };
  const isDecades = now > 0 && (parameter === null || DECADES.has(unit) || (rule === "positive" && now >= 100));
  if (isDecades) return { low: tidy(now / 10), high: tidy(now * 10), log: true, step: 0 };
  const size = Math.abs(now) || (unit === "A" ? 0.01 : 1);
  const step = roundDown(size / 50);
  if (now < 0) return { low: tidy(-2 * size), high: 0, log: false, step };
  const least = rule === "positive" ? step : 0;
  const low = now === 0 && rule === "number" ? -size : least;
  return { low, high: tidy(now === 0 ? size : 2 * size), log: false, step };
}

/** A new slider for a value. */
export const sliderFor = (key: Key, target: Target): SchematicSlider => ({
  ...{ component: key.component, key: key.key },
  ...rangeFor(target),
});

/** What is wrong with a range, or `null`. */
export function mistakeInRange({ low, high, log, step }: Range): string | null {
  if (![low, high, step].every(Number.isFinite)) return "The ends of the range must be numbers";
  if (!(high > low)) return "The end of the range must be above its start";
  if (log && !(low > 0)) return "A logarithmic range starts above 0";
  if (step < 0) return "The step must not be negative";
  if (!log && step > 0 && (high - low) / step > MOST_POSITIONS) return "The step is too small for this range";
  if (!log && step > high - low) return "The step is larger than the range";
  return null;
}

/** The range, larger if it does not reach a value. */
export function including(slider: SchematicSlider, value: number): SchematicSlider {
  if (slider.log && !(value > 0)) return slider;
  return { ...slider, low: Math.min(slider.low, value), high: Math.max(slider.high, value) };
}

// Positions

const E24 = [1, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2, 2.2, 2.4, 2.7, 3, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1];

/** The preferred values of IEC 60063 in a decade. */
function preferred(count: number): number[] {
  if (24 % count === 0) return E24.filter((_, index) => index % (24 / count) === 0);
  return Array.from({ length: count }, (_, index) => Number((10 ** (index / count)).toPrecision(3)));
}

/** Rows of preferred values that can be chosen. */
export const ROWS = [6, 12, 24, 96] as const;

/** The preferred values within a range, or `null` where there are fewer than two. */
function rowOf({ low, high, log, step }: Range): number[] | null {
  if (!log || step === 0) return null;
  const values: number[] = [];
  const digits = preferred(step);
  for (let decade = Math.floor(Math.log10(low)); decade <= Math.log10(high); decade++) {
    values.push(...digits.map((digit) => Number((digit * 10 ** decade).toPrecision(3))));
  }
  const inside = values.filter((value) => value >= low * (1 - 1e-9) && value <= high * (1 + 1e-9));
  return inside.length > 1 ? inside : null;
}

/** The number of the last position. The first one is 0. */
export function lastPosition(slider: Range): number {
  const row = rowOf(slider);
  if (row) return row.length - 1;
  const { low, high, log, step } = slider;
  if (log) return Math.min(MOST_POSITIONS, Math.max(1, Math.ceil(FINE * Math.log10(high / low) - 1e-9)));
  // The last step may be a shorter one, so that the end can be reached.
  return step > 0 ? Math.max(1, Math.ceil((high - low) / step - 1e-9)) : 2 * FINE;
}

/** Three digits, but the ends as they are. */
export function valueAt(slider: Range, position: number): number {
  const { low, high, log, step } = slider;
  const last = lastPosition(slider);
  const at = Math.min(Math.max(Math.round(position), 0), last);
  const row = rowOf(slider);
  if (row) return row[at] ?? low;
  if (at === 0) return low;
  if (at === last) return high;
  if (log) return Number((low * (high / low) ** (at / last)).toPrecision(3));
  if (step > 0) return tidy(low + at * step);
  return Number((low + ((high - low) * at) / last).toPrecision(3));
}

/** The position that is nearest to a value. */
export function positionOf(slider: Range, value: number): number {
  const { low, high, log, step } = slider;
  const last = lastPosition(slider);
  const row = rowOf(slider);
  if (row) {
    const far = (one: number) => Math.abs(Math.log(one / Math.max(value, Number.MIN_VALUE)));
    return row.reduce((best, one, index) => (far(one) < far(row[best] ?? low) ? index : best), 0);
  }
  if (value <= low) return 0;
  if (value >= high) return last;
  const share = log ? Math.log(value / low) / Math.log(high / low) : (value - low) / (high - low);
  const steps = !log && step > 0 ? (value - low) / step : share * last;
  return Math.min(last, Math.round(steps));
}

// Changes of the drawing

const slidersIn = ({ sliders = [] }: SchematicDocument): SchematicSlider[] => sliders;

/** Those whose value is there now, with it. */
export function shownSliders(document: SchematicDocument): { slider: SchematicSlider; target: Target }[] {
  return slidersIn(document).flatMap((slider) => {
    const target = targetOf(document, slider);
    return target ? [{ slider, target }] : [];
  });
}

export function withSliders(document: SchematicDocument, sliders: SchematicSlider[]): SchematicDocument {
  const { sliders: _before, ...rest } = document;
  return sliders.length > 0 ? { ...rest, sliders } : rest;
}

/** Adds a slider for a value, or takes it away. */
export function toggleSlider(document: SchematicDocument, key: Key): SchematicDocument {
  const sliders = slidersIn(document);
  const others = sliders.filter((slider) => !isSame(slider, key));
  if (others.length < sliders.length) return withSliders(document, others);
  const target = targetOf(document, key);
  if (!target || target.value === null || others.length >= MOST_SLIDERS) return document;
  return withSliders(document, [...others, sliderFor(key, target)]);
}

export const changeSlider = (document: SchematicDocument, changed: SchematicSlider): SchematicDocument =>
  withSliders(document, slidersIn(document).map((slider) => (isSame(slider, changed) ? changed : slider)));

/** Writes a value where the slider belongs to. */
export function setSlid(document: SchematicDocument, { component, key }: Key, text: string): SchematicDocument {
  if (component !== null) return update(document, component, { values: { [key]: text } });
  return { ...document, directives: withParam(document.directives, key, text) };
}

/** What is wrong with a value that somebody typed at a slider, or `null`. */
export function mistakeInSlid({ component, parameter }: Target, text: string): string | null {
  if (component && parameter) {
    const mistake = mistakeOf(component, parameter, text);
    if (mistake) return `${parameter.label.split(",")[0]} ${mistake}`;
  }
  return parseNumber(text) === null ? `This is not a number: ${text || "nothing"}` : null;
}

/** All values that have a slider, such as `R1 4.7k, C1 100n`. */
export const summaryOf = (document: SchematicDocument): string =>
  shownSliders(document).map(({ target: { name, text } }) => `${name} ${text}`).join(", ");

/** Sliders of a drawing for one that was made from its netlist: parts are known by their names. */
export function carriedSliders(to: SchematicDocument, from: SchematicDocument): SchematicDocument {
  const nameOf = (id: string) => from.components.find((one) => one.id === id)?.name.toLowerCase();
  const carried = slidersIn(from).flatMap((slider) => {
    if (slider.component === null) return [slider];
    const name = nameOf(slider.component);
    const part = to.components.find((one) => name !== undefined && one.name.toLowerCase() === name);
    return part && definitionOf(part.kind).parameters.some(({ key }) => key === slider.key)
      ? [{ ...slider, component: part.id }]
      : [];
  });
  return withSliders(to, carried);
}
