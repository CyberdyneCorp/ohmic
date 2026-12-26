/** How many seconds of the simulation pass in a second. */

const SHORTEST = 10;
const LONGEST = 90;
/** Seconds that a person needs to follow one cycle. */
const CYCLE = 2;

/** The number of the kind 1, 2, 5, 10 that is nearest, on a logarithmic scale. */
export function roundRate(rate: number): number {
  const power = 10 ** Math.floor(Math.log10(rate));
  const steps = [1, 2, 5, 10].map((step) => step * power);
  const far = (step: number) => Math.abs(Math.log(step / rate));
  const best = steps.reduce((a, b) => (far(b) < far(a) ? b : a));
  return Number(best.toPrecision(1));
}

/** A rate at which one sees what happens: slow for many cycles, but never endless. */
export function usualRate(duration: number, cycles: number): number {
  return roundRate(duration / Math.min(Math.max(cycles * CYCLE, SHORTEST), LONGEST));
}

/** Rates to choose from, from slow to fast. */
export function ratesAround(usual: number): number[] {
  const rates: number[] = [];
  const power = Math.floor(Math.log10(usual) + 1e-9);
  for (let decade = power - 3; decade <= power + 1; decade++) {
    for (const step of [1, 2, 5]) rates.push(Number(`${step}e${decade}`));
  }
  return rates;
}
