/** Reflection coefficients and the impedances that belong to them. */

export interface Point {
  /** The real part of a reflection coefficient, to the right on the chart. */
  re: number;
  im: number;
}

/** The impedance in ohms. That of an open end is infinite. */
export function impedanceOf({ re, im }: Point, reference: number): { r: number; x: number } {
  const size = (1 - re) ** 2 + im ** 2;
  if (size < 1e-18) return { r: Infinity, x: 0 };
  // Rounding leaves a little resistance at the rim.
  const real = 1 - re ** 2 - im ** 2;
  return {
    r: Math.abs(real) < 1e-12 ? 0 : (reference * real) / size,
    x: (2 * reference * im) / size,
  };
}

export function reflectionOf(r: number, x: number, reference: number): Point {
  const size = (r + reference) ** 2 + x ** 2;
  return { re: (r ** 2 - reference ** 2 + x ** 2) / size, im: (2 * reference * x) / size };
}

/** The same impedance on a chart for another reference, also for an open end. */
export function rereferenced({ re, im }: Point, from: number, to: number): Point {
  if (from === to) return { re, im };
  const [sum, difference] = [from + to, from - to];
  // (difference + sum Γ) / (sum + difference Γ)
  const [a, b, c, d] = [difference + sum * re, sum * im, sum + difference * re, difference * im];
  const size = c * c + d * d;
  return { re: (a * c + b * d) / size, im: (b * c - a * d) / size };
}

export function fromPolar(magnitude: number, degrees: number): Point {
  const angle = (degrees * Math.PI) / 180;
  return { re: magnitude * Math.cos(angle), im: magnitude * Math.sin(angle) };
}

export const toPolar = ({ re, im }: Point) => ({
  magnitude: Math.hypot(re, im),
  degrees: (Math.atan2(im, re) * 180) / Math.PI,
});
