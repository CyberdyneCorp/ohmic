/** Numbers as SPICE writes them, and what is wrong with a typed value. */

import type { SchematicComponent } from "../../contracts";
import { mistakeInPins } from "./block";
import { definitionOf, type Parameter, type Rule } from "./catalogue";
import { isWord } from "./names";

const SCALES: [suffix: string, factor: number][] = [
  // Longer suffixes first: `m` would match all of these.
  ["meg", 1e6],
  ["mil", 25.4e-6],
  ["t", 1e12],
  ["g", 1e9],
  ["k", 1e3],
  ["m", 1e-3],
  ["u", 1e-6],
  ["n", 1e-9],
  ["p", 1e-12],
  ["f", 1e-15],
  ["a", 1e-18],
];
const NUMBER = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)([a-z]*)$/i;
/** `4k7`, as printed on parts. */
const LETTER_AS_POINT = /^(\d+)(meg|[tgkmunpf])(\d+)$/i;

/** One line that SPICE can read: `µ` becomes `u`, and the ohm sign goes. */
export const cleaned = (text: string): string =>
  text.replace(/[µμ]/g, "u").replace(/[ΩΩ]/g, "").replace(/\s+/g, " ").trim();

/** The value of `4.7k` or `10uF`, or `null` if it is not a number. */
export function parseNumber(text: string): number | null {
  const [, digits = "", letters = ""] = NUMBER.exec(cleaned(text)) ?? [];
  if (digits === "") return null;
  const suffix = letters.toLowerCase();
  const scale = SCALES.find(([name]) => suffix.startsWith(name));
  return Number(digits) * (scale?.[1] ?? 1);
}

/** The suffixes in use for writing: `mil` and `a` are rare, and thousands of them have others. */
const WRITTEN = SCALES.filter(([suffix]) => suffix !== "mil" && suffix !== "a").concat([["", 1]]);

/** A number as people write it in netlists, such as `4.7k`, with up to six digits. */
export function writeNumber(value: number): string {
  const rounded = Number(value.toPrecision(6));
  if (rounded === 0) return "0";
  const factors = WRITTEN.toSorted(([, a], [, b]) => b - a);
  const [suffix, factor] = factors.find(([, one]) => Math.abs(rounded) >= one * (1 - 1e-9)) ?? ["", 1];
  const digits = Number((rounded / factor).toPrecision(6));
  // Beyond the suffixes, an exponent is easier to read than many zeros.
  return digits >= 1e4 || (suffix === "" && Math.abs(digits) < 1) ? String(rounded) : `${digits}${suffix}`;
}

/** Written out by the simulator, so nothing can be said about it here. */
export const isExpression = (text: string): boolean => /^\{[^{}]+\}$/.test(cleaned(text));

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
    case "text":
    case "waveform":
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
