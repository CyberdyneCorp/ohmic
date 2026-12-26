/** Round numbers for scales. */

const STEPS = [1, 2, 5];

/** The smallest of 1, 2, 5, 10, 20 and so on that is not below `value`. */
export function roundUp(value: number): number {
  if (!(value > 0) || !Number.isFinite(value)) return 1;
  const decade = 10 ** Math.floor(Math.log10(value));
  const step = [...STEPS, 10].find((step) => step * decade >= value * (1 - 1e-9)) ?? 10;
  return tidy(step * decade);
}

/** The next value in the row 1, 2, 5, 10 and so on, up or down. */
export function nextStep(value: number, direction: number): number {
  if (direction > 0) return roundUp(value * 1.001);
  const decade = Math.floor(Math.log10(value * 0.999));
  const step = STEPS.findLast((step) => step * 10 ** decade <= value * 0.999) ?? 1;
  return tidy(step * 10 ** decade);
}

/** Removes the last digits that powers of ten get wrong. */
const tidy = (value: number) => Number(value.toPrecision(12));

/** About `count` round values from `low` to `high`. */
export function linearTicks(low: number, high: number, count: number): number[] {
  if (!(high > low)) return [];
  const step = roundUp((high - low) / count);
  const first = Math.ceil(low / step - 1e-9);
  const size = Math.floor(high / step + 1e-9) - first + 1;
  return Array.from({ length: Math.min(size, 200) }, (_, i) => tidy((first + i) * step));
}

export interface LogTick {
  value: number;
  /** Whether it is a power of ten that gets a label. */
  major: boolean;
}

/** Powers of ten with the values between them, for `low` above zero. */
export function logTicks(low: number, high: number, labels: number): LogTick[] {
  const [first, last] = [Math.floor(Math.log10(low)), Math.ceil(Math.log10(high))];
  const every = Math.max(1, Math.ceil((last - first) / labels));
  // Within a decade or two, every value of the row 1, 2, 5 has a label.
  const near = Math.log10(high / low) < 1.7;
  const ticks: LogTick[] = [];
  for (let decade = first; decade <= last; decade++) {
    for (let digit = 1; digit < 10; digit++) {
      const value = tidy(digit * 10 ** decade);
      if (value < low * (1 - 1e-9) || value > high * (1 + 1e-9)) continue;
      const major = near ? STEPS.includes(digit) : digit === 1 && decade % every === 0;
      if (every === 1 || digit === 1) ticks.push({ value, major });
    }
  }
  return ticks;
}
