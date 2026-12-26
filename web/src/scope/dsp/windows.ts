/**
 * Window functions. All are sums of cosines,
 * `w[n] = a0 - a1 cos(2 pi n / N) + a2 cos(4 pi n / N) - ...`, so everything
 * about them follows from their coefficients.
 */

export type WindowName = "rectangular" | "hann" | "hamming" | "blackman-harris" | "flat-top";

const COEFFICIENTS: Record<WindowName, readonly [number, ...number[]]> = {
  rectangular: [1],
  hann: [0.5, 0.5],
  hamming: [0.54, 0.46],
  "blackman-harris": [0.35875, 0.48829, 0.14128, 0.01168],
  "flat-top": [0.21557895, 0.41663158, 0.277263158, 0.083578947, 0.006947368],
};

let latest: { name: WindowName; samples: Float64Array } | null = null;

/** Never write to the result: the latest window is kept. */
export function windowSamples(name: WindowName, size: number): Float64Array {
  if (latest?.name === name && latest.samples.length === size) return latest.samples;
  const samples = new Float64Array(size);
  COEFFICIENTS[name].forEach((coefficient, m) => {
    const signed = m % 2 ? -coefficient : coefficient;
    for (let n = 0; n < size; n++) samples[n]! += signed * Math.cos((2 * Math.PI * m * n) / size);
  });
  latest = { name, samples };
  return samples;
}

/** The mean of the window: what it leaves of a constant, or of a sine on a bin. */
export const coherentGain = (name: WindowName): number => COEFFICIENTS[name][0];

/** The bandwidth in bins of the ideal filter that lets the same noise through. */
export function noiseBandwidth(name: WindowName): number {
  const [first, ...rest] = COEFFICIENTS[name];
  return 1 + rest.reduce((sum, a) => sum + a * a, 0) / (2 * first * first);
}

/** Bins from the middle of a line to its first zero. */
export const lobeWidth = (name: WindowName): number => COEFFICIENTS[name].length;

/** What a bin shows of a sine that is `offset` bins away, relative to one on the bin. */
export function lineShape(name: WindowName, offset: number): number {
  const [first, ...rest] = COEFFICIENTS[name];
  const sides = rest.map((a, index) => (a / 2) * (sinc(offset - index - 1) + sinc(offset + index + 1)));
  return Math.abs(sides.reduce((sum, side) => sum + side, first * sinc(offset))) / first;
}

const sinc = (x: number) => (x === 0 ? 1 : Math.sin(Math.PI * x) / (Math.PI * x));
