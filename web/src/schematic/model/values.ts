/** What is wrong with a typed value. */

import type { SchematicComponent } from "../../contracts";
import { mistakeInPins } from "./block";
import { definitionOf, type Parameter, type Rule } from "./catalogue";
import { isWord } from "./names";
import { cleaned, isExpression, parseNumber } from "./numbers";

export { cleaned, isExpression, parseNumber, writeNumber } from "./numbers";

/** A value as typed, or the initial one if there is none. */
export const valueOf = ({ values }: SchematicComponent, { key, initial }: Parameter): string =>
  values[key] ?? initial;

export function parametersInUse(component: SchematicComponent): Parameter[] {
  const { parameters } = definitionOf(component.kind);
  const hasModel = parameters.some(
    (one) => one.key === "model" && cleaned(valueOf(component, one)) !== "",
  );
  return parameters.filter(({ when, ofCard }) => {
    if (ofCard && hasModel) return false;
    const other = when && parameters.find(({ key }) => key === when.key);
    return !other || valueOf(component, other) === when.is;
  });
}

/** `4k7`, as printed on parts. */
const LETTER_AS_POINT = /^(\d+)(meg|[tgkmunpf])(\d+)$/i;

const RANGES: Partial<Record<Rule, (value: number) => string | null>> = {
  positive: (value) => (value > 0 ? null : "must be more than 0"),
  "not-negative": (value) => (value >= 0 ? null : "must not be negative"),
  percent: (value) => (value >= 0 && value <= 100 ? null : "must be from 0 to 100"),
};

/** Why a value of a component cannot be used, or `null`. */
export function mistakeOf(
  component: SchematicComponent,
  parameter: Parameter,
  text: string,
): string | null {
  const other = definitionOf(component.kind).parameters.find(({ key }) => key === parameter.unless);
  const isOptional = other !== undefined && cleaned(valueOf(component, other)) !== "";
  return mistakeIn(isOptional ? { ...parameter, optional: true } : parameter, text);
}

/** Why a value cannot be used, or `null`. */
export function mistakeIn(parameter: Parameter, text: string): string | null {
  const value = cleaned(text);
  if (value === "") return parameter.optional ? null : "is missing";
  if (parameter.choices) {
    return parameter.choices.includes(value) ? null : `cannot be ${value}`;
  }
  switch (parameter.rule) {
    case "model":
      return isWord(value) ? null : "must be one word of letters and digits";
    case "pins":
      return mistakeInPins(value);
    case "file":
      return /^[\w.-]+\.s?v$/i.test(value) ? null : "must be a name that ends in .v or .sv, without folders";
    case "text":
    case "waveform":
    case "source":
      return null;
    case "points":
      return mistakeInPoints(value);
    default:
      return mistakeInNumber(parameter.rule, value);
  }
}

function mistakeInNumber(rule: Rule, text: string): string | null {
  if (isExpression(text) && rule !== "percent") return null;
  const value = parseNumber(text);
  if (value !== null) return RANGES[rule]?.(value) ?? null;
  const [, whole, suffix, rest] = LETTER_AS_POINT.exec(text) ?? [];
  if (whole) return `is not a number: write ${whole}.${rest}${suffix}`;
  return `is not a number: ${text}`;
}

function mistakeInPoints(text: string): string | null {
  const numbers = text.split(/[\s,]+/).map(parseNumber);
  if (numbers.includes(null)) return "must be numbers: time, value, time, value";
  if (numbers.length < 2 || numbers.length % 2 !== 0) return "need a value for every time";
  const times = numbers.filter((_, index) => index % 2 === 0) as number[];
  const ordered = times.every((time, index) => index === 0 || time > (times[index - 1] ?? 0));
  return ordered ? null : "need times that grow";
}

/** Values that are allowed but rarely meant. */
export function doubtAbout({ unit }: Parameter, text: string): string | null {
  const value = cleaned(text);
  if (/^[\d.]+M$/.test(value)) return "M means milli in SPICE. Write meg for mega.";
  if (unit === "F" && /^[\d.]+F$/i.test(value)) return "F alone means femto in SPICE.";
  return null;
}
