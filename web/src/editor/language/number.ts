/** Numbers with suffixes, as `crates/ohmic-base/src/number.rs` reads them. */

const LITERAL = /^([+-]?(?:\d+\.?\d*|\.\d+))(?:e([+-]?\d+))?([\p{L}%]*)$/iu;

/** The longer ones first: `meg` and `mil` start like `m`. */
const SUFFIXES: [suffix: string, power: number, name: string][] = [
  ["meg", 6, "mega"],
  ["t", 12, "tera"],
  ["g", 9, "giga"],
  ["k", 3, "kilo"],
  ["m", -3, "milli"],
  ["u", -6, "micro"],
  ["µ", -6, "micro"],
  ["μ", -6, "micro"],
  ["n", -9, "nano"],
  ["p", -12, "pico"],
  ["f", -15, "femto"],
  ["a", -18, "atto"],
];

export interface SpiceNumber {
  value: number;
  /** Such as `kilo`, when the number has a suffix. */
  scale: string | null;
}

export function parseNumber(text: string): SpiceNumber | null {
  const match = LITERAL.exec(text);
  if (!match) return null;
  const [, mantissa = "", exponent = "0", letters = ""] = match;
  const unit = letters.toLowerCase();
  if (unit.startsWith("mil")) {
    return finite(Number(`${mantissa}e${exponent}`) * 25.4e-6, "mil, a thousandth of an inch");
  }
  const suffix = SUFFIXES.find(([name]) => unit.startsWith(name));
  const power = Number(exponent) + (suffix?.[1] ?? 0);
  return finite(Number(`${mantissa}e${power}`), suffix?.[2] ?? null);
}

function finite(value: number, scale: string | null): SpiceNumber | null {
  return Number.isFinite(value) ? { value, scale } : null;
}

/** Whether somebody meant a number: `4k7` is one, though a wrong one. */
export function looksLikeNumber(text: string): boolean {
  return /^[+-]?\.?\d/.test(text);
}
