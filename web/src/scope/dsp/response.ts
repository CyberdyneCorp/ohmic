/** Frequency responses: magnitude, phase, delay and stability margins. */

import { valueAt } from "./crossings";

export interface Complex {
  real: Float64Array;
  imaginary: Float64Array;
}

/** 20 log10 of the magnitude. */
export const decibels = ({ real, imaginary }: Complex): Float64Array =>
  real.map((re, i) => 20 * Math.log10(Math.hypot(re, imaginary[i]!)));

/** In degrees, without jumps by a whole turn. It starts between -180 and 180. */
export function phase({ real, imaginary }: Complex): Float64Array {
  let previous = NaN;
  return real.map((re, i) => {
    const angle = (Math.atan2(imaginary[i]!, re) * 180) / Math.PI;
    if (Number.isNaN(previous)) return (previous = angle);
    return (previous = angle - 360 * Math.round((angle - previous) / 360));
  });
}

/** The slope at every point, from the parabola through its neighbours. */
export function slope(x: Float64Array, y: Float64Array): Float64Array {
  const last = x.length - 1;
  const between = (i: number) => (y[i + 1]! - y[i]!) / (x[i + 1]! - x[i]!);
  return x.map((at, i) => {
    if (last < 1) return NaN;
    if (i === 0) return between(0);
    if (i === last) return between(last - 1);
    const [left, right] = [at - x[i - 1]!, x[i + 1]! - at];
    return (between(i - 1) * right + between(i) * left) / (left + right);
  });
}

/** In seconds, from a phase in degrees and a frequency in hertz. */
export const groupDelay = (frequency: Float64Array, degrees: Float64Array): Float64Array =>
  slope(frequency, degrees).map((value) => -value / 360);

/** `null` where the response has no such point. */
export interface Margins {
  /** Where the magnitude is 1. */
  unityFrequency: number | null;
  /** In degrees: how far the phase is from -180 there. */
  phaseMargin: number | null;
  /** Where the phase is -180 degrees. */
  phaseCrossover: number | null;
  /** In decibels: how far the magnitude is below 1 there. */
  gainMargin: number | null;
}

/**
 * The margins of a loop gain T, for a loop whose closed gain has 1 + T below.
 * Of several crossings, the one with the smallest margin counts. Between the
 * points, decibels and degrees are straight lines over the logarithm of the
 * frequency.
 */
export function margins(frequency: Float64Array, response: Complex): Margins {
  const place = frequency.map(Math.log10);
  const [gain, angle] = [decibels(response), phase(response)];
  const unity = zeros(place, gain).map((at) => {
    const turned = valueAt(place, angle, at) + 180;
    return { at, margin: turned - 360 * Math.ceil(turned / 360 - 0.5) };
  });
  // The phase counts from the turn on which it is; -180 may be on any of them.
  const opposite = turns(angle).flatMap((turn) =>
    zeros(place, angle.map((value) => value - turn)).map((at) => ({
      at,
      margin: -valueAt(place, gain, at),
    })),
  );
  const [phaseWorst, gainWorst] = [worst(unity), worst(opposite)];
  return {
    unityFrequency: phaseWorst && 10 ** phaseWorst.at,
    phaseMargin: phaseWorst && phaseWorst.margin,
    phaseCrossover: gainWorst && 10 ** gainWorst.at,
    gainMargin: gainWorst && gainWorst.margin,
  };
}

const worst = (found: { at: number; margin: number }[]) =>
  found.reduce<{ at: number; margin: number } | null>(
    (least, next) => (least && Math.abs(least.margin) <= Math.abs(next.margin) ? least : next),
    null,
  );

/** The angles -180 + 360 k that a phase passes. */
function turns(angle: Float64Array): number[] {
  const [low, high] = angle.reduce(([a, b], v) => [Math.min(a, v), Math.max(b, v)], [Infinity, -Infinity]);
  const found: number[] = [];
  for (let k = Math.ceil((low + 180) / 360); -180 + 360 * k <= high; k++) found.push(-180 + 360 * k);
  return found;
}

function zeros(x: Float64Array, y: Float64Array): number[] {
  const found: number[] = [];
  for (let i = 1; i < x.length; i++) {
    const [a, b] = [y[i - 1]!, y[i]!];
    if (a < 0 !== b < 0) found.push(x[i - 1]! + ((x[i]! - x[i - 1]!) * a) / (a - b));
  }
  return found;
}

/**
 * The RMS value of noise from its density per root hertz. Between the points,
 * the density follows a power of the frequency, as on doubly logarithmic paper.
 */
export function integratedNoise(frequency: Float64Array, density: Float64Array): number {
  let sum = 0;
  for (let i = 1; i < frequency.length; i++) {
    const [f0, f1] = [frequency[i - 1]!, frequency[i]!];
    const [p0, p1] = [density[i - 1]! ** 2, density[i]! ** 2];
    const power = Math.log(p1 / p0) / Math.log(f1 / f0);
    if (!Number.isFinite(power)) sum += ((p0 + p1) * (f1 - f0)) / 2;
    else if (Math.abs(power + 1) < 1e-9) sum += p0 * f0 * Math.log(f1 / f0);
    else sum += (p1 * f1 - p0 * f0) / (power + 1);
  }
  return Math.sqrt(sum);
}
