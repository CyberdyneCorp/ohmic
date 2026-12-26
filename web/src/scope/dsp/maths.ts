/** Waveforms made from other waveforms, point by point. */

import type { Quantity } from "../../contracts";
import { slope } from "./response";

export type MathsOperation =
  | "sum"
  | "difference"
  | "product"
  | "ratio"
  | "derivative"
  | "integral";

/** Those that take one waveform instead of two. */
export const isSingle = (operation: MathsOperation): boolean =>
  operation === "derivative" || operation === "integral";

export interface Values {
  real: Float64Array;
  imaginary: Float64Array | null;
}

export interface Operand extends Values {
  unit: string;
}

/** Both operands and `x` have the same length. */
export function combine(operation: MathsOperation, x: Float64Array, a: Operand, b: Operand): Values {
  switch (operation) {
    case "sum":
      return each(a, b, (p, q) => p + q);
    case "difference":
      return each(a, b, (p, q) => p - q);
    case "product":
      return product(a, b);
    case "ratio":
      return ratio(a, b);
    case "derivative":
      return parts(a, (values) => slope(x, values));
    case "integral":
      return parts(a, (values) => integral(x, values));
  }
}

const parts = ({ real, imaginary }: Values, of: (values: Float64Array) => Float64Array): Values => ({
  real: of(real),
  imaginary: imaginary && of(imaginary),
});

const none = (values: Float64Array) => new Float64Array(values.length);

function each(a: Values, b: Values, of: (p: number, q: number) => number): Values {
  const real = a.real.map((value, i) => of(value, b.real[i]!));
  if (!a.imaginary && !b.imaginary) return { real, imaginary: null };
  const [left, right] = [a.imaginary ?? none(a.real), b.imaginary ?? none(b.real)];
  return { real, imaginary: left.map((value, i) => of(value, right[i]!)) };
}

function product(a: Values, b: Values): Values {
  if (!a.imaginary && !b.imaginary) return each(a, b, (p, q) => p * q);
  const [ai, bi] = [a.imaginary ?? none(a.real), b.imaginary ?? none(b.real)];
  return {
    real: a.real.map((value, i) => value * b.real[i]! - ai[i]! * bi[i]!),
    imaginary: a.real.map((value, i) => value * bi[i]! + ai[i]! * b.real[i]!),
  };
}

function ratio(a: Values, b: Values): Values {
  if (!a.imaginary && !b.imaginary) return each(a, b, (p, q) => p / q);
  const bi = b.imaginary ?? none(b.real);
  const size = b.real.map((value, i) => value * value + bi[i]! * bi[i]!);
  const conjugate = { real: b.real, imaginary: bi.map((value) => -value) };
  return parts(product(a, conjugate), (values) => values.map((value, i) => value / size[i]!));
}

/** From the first point on, with straight lines between the points. */
function integral(x: Float64Array, y: Float64Array): Float64Array {
  let sum = 0;
  return x.map((at, i) => {
    if (i > 0) sum += ((at - x[i - 1]!) * (y[i]! + y[i - 1]!)) / 2;
    return sum;
  });
}

const UNITS: Record<string, string> = { "V·A": "W", "A·V": "W", "V/A": "Ω", "A/V": "S", "A·s": "C" };

const simplified = (unit: string) => UNITS[unit] ?? unit;

/** The unit of a result; empty for a ratio of equal units. */
export function unitOf(operation: MathsOperation, a: string, b: string, x: string): string {
  switch (operation) {
    case "sum":
    case "difference":
      return a === b ? a : "";
    case "product":
      return a === b && a !== "" ? `${a}²` : simplified([a, b].filter(Boolean).join("·"));
    case "ratio":
      if (a === b) return "";
      return b === "" ? a : simplified(`${a || "1"}/${b}`);
    case "derivative":
      return x === "" ? a : simplified(`${a}/${x}`);
    case "integral":
      return simplified([a, x].filter(Boolean).join("·"));
  }
}

/** What kind of value a unit stands for, for choosing scales. */
export const quantityOf = (unit: string): Quantity =>
  unit === "V" ? "voltage" : unit === "A" ? "current" : "other";
