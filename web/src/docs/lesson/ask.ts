/**
 * Questions whose answer is a number. A comment such as
 * `<!-- ask Voltage at out in V within 2 %: op v(out) adding R3 out 0 2k -->` says what gives it.
 *
 * - `op v(out) with R1 in out 2k`: a number of the changed circuit, as in other comments
 * - `ripple is 0.5V with C1 out 0 [3300u]`: the reader looks for the value in brackets, for which the
 *   circuit gives 0.5. The value here is one that fits, for the test
 * - `75`: a number that no simulation gives
 */

import { parseNumber } from "../../schematic/model/numbers";

export interface Ask {
  label: string;
  /** Empty for a plain number. */
  unit: string;
  /** Percent. */
  tolerance: number;
  /** What follows the colon, without the number of the circuit. */
  about: string;
}

export function readAsk(text: string): Ask {
  const [, label = "", unit = "", tolerance = "", about = ""] =
    /^ask (.+?)(?: in (\S+))? within ([\d.]+) %: (.+)$/.exec(text) ?? [];
  if (about === "") throw new Error(`\`${text}\` is no question: write \`ask Name in V within 2 %: ...\``);
  return { label, unit, tolerance: Number(tolerance), about };
}

/** What a reader looks for: a value of the circuit that gives a certain result. */
export interface Search {
  query: string;
  goal: number;
  /** Such as `V` in `0.5V`; it may be empty. */
  goalUnit: string;
  /** One that fits. */
  sample: string;
  /** The rest of the comment with the value of the reader. */
  change: (value: string) => string;
}

export function searchIn(about: string): Search | null {
  const [, query = "", goal = "", before = "", sample = "", after = ""] =
    /^(.+?) is (\S+) ((?:with|adding) [^[]*)\[(\S+)\](.*)$/.exec(about) ?? [];
  const number = parseNumber(goal);
  if (query === "" || number === null) return null;
  const goalUnit = /[A-ZΩ%]+$/.exec(goal)?.[0] ?? "";
  return { query, goal: number, goalUnit, sample, change: (value) => before + value + after };
}

/** The answer itself, if no simulation gives it. */
export const constantIn = (about: string): number | null => (/^[-\d.e]+$/.test(about) ? Number(about) : null);

export const fits = (value: number, expected: number, tolerance: number): boolean =>
  Math.abs(value - expected) <= (tolerance / 100) * Math.abs(expected) * (1 + 1e-9);

const PREFIXES: Record<string, number> = {
  ...{ f: 1e-15, p: 1e-12, n: 1e-9, u: 1e-6, µ: 1e-6, μ: 1e-6, m: 1e-3 },
  ...{ k: 1e3, K: 1e3, M: 1e6, meg: 1e6, Meg: 1e6, MEG: 1e6, G: 1e9 },
};
const UNITS: Record<string, string> = { ohm: "Ω", ohms: "Ω", Ω: "Ω", volt: "V", volts: "V", sec: "s", hz: "Hz" };

/** A number as a person writes it, such as `2.25 V`, `2250 mV` or `15.8k`, or what is wrong with it. */
export function readAnswer(text: string, unit: string): number | { mistake: string } {
  const plain = text.trim().replace(/[−–]/g, "-").replace(/^([-+]?\d+),(\d+)/, "$1.$2");
  const [, digits = "", rest = ""] = /^([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)\s*(\S*)$/i.exec(plain) ?? [];
  if (digits === "") return { mistake: `Write a number${unit && ` in ${unit}, such as 1.5 ${unit} or 1500 m${unit}`}.` };
  const word = Object.keys(UNITS).find((one) => rest.toLowerCase().endsWith(one.toLowerCase()));
  const own = word ?? (rest.endsWith(unit) ? unit : "");
  const prefix = rest.slice(0, rest.length - own.length);
  const scale = prefix === "" ? 1 : PREFIXES[prefix];
  if (scale === undefined || (own !== "" && (UNITS[own] ?? own) !== unit)) {
    return { mistake: `The answer is a number${unit ? ` in ${unit}` : ""}, and "${rest}" is not that unit.` };
  }
  return Number(digits) * scale;
}

/** What may have gone wrong with a number that does not fit, without telling the answer. */
export function hintFor(value: number, expected: number, tolerance: number): string {
  if (fits(-value, expected, tolerance)) return "The size is right, but the sign is not.";
  const power = Math.round(Math.log10(Math.abs(value / expected)));
  if (power !== 0 && fits(value / 10 ** power, expected, tolerance)) {
    return "The digits are right, but not the power of ten.";
  }
  return value > expected ? "The right answer is smaller." : "The right answer is larger.";
}
