/** Signals with known spectra, for tests. */

/** Time points whose steps vary by a factor of `spread`, as those of the simulator do. */
export function unevenTimes(count: number, end: number, spread = 3): Float64Array {
  const steps = Float64Array.from({ length: count - 1 }, (_, i) => 1 + (spread - 1) * Math.sin(i * 0.1) ** 2);
  const total = steps.reduce((sum, step) => sum + step, 0);
  let time = 0;
  return Float64Array.from({ length: count }, (_, i) => {
    if (i > 0) time += steps[i - 1]!;
    return i === count - 1 ? end : (time / total) * end;
  });
}

export const evenly = (count: number, step: number, of: (t: number) => number): Float64Array =>
  Float64Array.from({ length: count }, (_, i) => of(i * step));

export const sine = (amplitude: number, frequency: number, phase = 0) => (t: number) =>
  amplitude * Math.sin(2 * Math.PI * frequency * t + phase);

/** Numbers from 0 to 1 that are the same in every run. */
export function randoms(seed = 1): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
}

/** Normally distributed noise. */
export function noise(count: number, rms: number, seed = 1): Float64Array {
  const random = randoms(seed);
  return Float64Array.from(
    { length: count },
    () => rms * Math.sqrt(-2 * Math.log(1 - random())) * Math.cos(2 * Math.PI * random()),
  );
}

export const rms = (values: Float64Array): number =>
  Math.sqrt(values.reduce((sum, value) => sum + value * value, 0) / values.length);
