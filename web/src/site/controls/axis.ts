/** From values to places on a screen that is ten divisions wide and eight high. */

export const COLUMNS = 10;
export const ROWS = 8;

export interface Axis {
  from: number;
  to: number;
  unit: string;
  log?: boolean;
  /** Decimals or another way to write the values at the divisions. */
  format?: (value: number) => string;
}

/** The place of a value: 0 at the start of the axis and 1 at its end. */
export function place(axis: Axis, value: number): number {
  const { from, to } = axis;
  if (axis.log) return Math.log(value / from) / Math.log(to / from);
  return (value - from) / (to - from);
}

/** Where the lines of a graticule are, and which of them are strong and named. */
export interface Line {
  at: number;
  value: number;
  strong: boolean;
}

/** Even divisions, or the digits of every decade. */
export function lines(axis: Axis, divisions: number): Line[] {
  if (!axis.log) {
    return Array.from({ length: divisions + 1 }, (_, index) => {
      const at = index / divisions;
      return { at, value: axis.from + at * (axis.to - axis.from), strong: index % 2 === 0 };
    });
  }
  const found: Line[] = [];
  const last = Math.log10(axis.to) + 1e-9;
  for (let power = Math.floor(Math.log10(axis.from) + 1e-9); power <= last; power += 1) {
    for (let digit = 1; digit < 10; digit += 1) {
      const value = digit * 10 ** power;
      const at = place(axis, value);
      if (at > -1e-6 && at < 1 + 1e-6) found.push({ at, value, strong: digit === 1 });
    }
  }
  return found;
}
