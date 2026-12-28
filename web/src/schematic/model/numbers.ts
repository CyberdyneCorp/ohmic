/** Numbers as SPICE writes them. */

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
