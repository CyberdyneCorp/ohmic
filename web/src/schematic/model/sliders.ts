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
import { type Range, roundDown, tidy } from "./range";
import { mistakeOf, parametersInUse, parseNumber, valueOf } from "./values";

export { lastPosition, mistakeInRange, positionOf, ROWS, valueAt } from "./range";

/** More would not leave room for anything else. */
export const MOST_SLIDERS = 20;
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

/** The range, larger if it does not reach a value. */
export function including(slider: SchematicSlider, value: number): SchematicSlider {
  if (slider.log && !(value > 0)) return slider;
  return { ...slider, low: Math.min(slider.low, value), high: Math.max(slider.high, value) };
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
