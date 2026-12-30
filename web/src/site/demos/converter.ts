/** The SAR converter with its test bench from `examples`: one search, a part of its staircase, and the spectrum of a sine. */

import type { SimulationResult } from "../../contracts";
import { bandPower, type Spectrum, spectrumOf } from "../../scope/dsp/spectrum";
import { engineering } from "../../units";
import type { KnobOptions } from "../controls/knob";
import { spice } from "../controls/spice";
import type { Trace } from "../controls/tube";
import type { ChipDemo } from "./chips";
import { table, trace } from "./read";

type Setting = Omit<KnobOptions, "onChange">;
type Values = readonly number[];

const BITS = 10;
const CODES = 2 ** BITS;
const REFERENCE = 3.3;
const LSB = REFERENCE / CODES;
/** Twelve clocks of 20 MHz. */
const CONVERSION = 600e-9;
const CLOCK = 50e-9;

/** A bench without a limit for errors, as the knobs make them on purpose. */
const bench = (title: string, parameters: string, more: string) => `${title}
.hdl "tb_sar_adc_10b.vams"
N1 tb_sar_adc_10b SHOW=1 LIMIT=1k
+ ${parameters}
${more}
.save v(n1#dut.n_hold) v(n1#dut.n_dac)
.end
`;

export interface Conversion {
  /** In LSB, when the switch opened. */
  input: number;
  code: number;
  /** From the middle of the code. */
  error: number;
}

/** The conversions of the ramp or the sine, from the messages of the bench. */
export function conversions(result: SimulationResult, phase: "RAMP" | "SINE"): Conversion[] {
  const lines = result.points.flatMap(({ analyses }) => analyses.flatMap(({ texts }) => texts));
  return lines
    .map((line) => line.split(","))
    .filter(([name]) => name === phase)
    .map(([, , volts, , code, error]) => ({ input: Number(volts) / LSB, code: Number(code), error: Number(error) }));
}

const mismatch: Setting = {
  ...{ label: "Mismatch", from: 0, to: 0.005, value: 0.002, channel: 2 },
  format: (value) => `${(100 * value).toFixed(2)} %`,
};
/** The seed of the random weights. */
const chip: Setting = { label: "Chip", from: 1, to: 101, value: 42, channel: 3, format: (value) => `No. ${value.toFixed(0)}` };

/** A voltage with more digits than a knob shows, since one step of the code is only 3.2 mV. */
const exactly = (volts: number) => String(Number(volts.toPrecision(9)));
const inSteps = (value: number) => `${value.toFixed(2)} LSB`;
const weightsOf = (sigma: number, seed: number) => `SIGMA=${spice(sigma)} SEED=${seed.toFixed(0)}`;

const search: ChipDemo = {
  id: "converter-search",
  title: "Search",
  label: "The held input and the voltage of the DAC, which comes closer to it with each clock",
  knobs: [
    // Not up to the reference, so that no place of the knob is right between two codes.
    { label: "Input", from: 0, to: 3.28, value: 1, channel: 1, format: (value) => engineering(value, "V", 3) },
    mismatch,
    chip,
  ],
  deck: ([input = 0, sigma = 0, seed = 1]) =>
    bench(
      "A SAR converter searches one code",
      `N_RAMP=1 N_SINE=0 V_FROM=${exactly(input)} V_TO=${exactly(input)} ${weightsOf(sigma, seed)}`,
      ".tran 1n 700n",
    ),
  picture(result) {
    const set = table(result, "tran");
    // The switch opens at the third clock.
    const from = (one: Trace) => ({ ...one, x: Float64Array.from(one.x, (time) => time - 2.5 * CLOCK) });
    return {
      x: { from: 0, to: BITS * CLOCK, unit: "s" },
      y: { from: 0, to: 4, unit: "V" },
      traces: [
        from(trace(set, "v(n1#dut.n_hold)", 1, { label: "held input" })),
        from(trace(set, "v(n1#dut.n_dac)", 2, { label: "DAC" })),
      ],
    };
  },
  compare(result, [input = 0]) {
    const [found] = conversions(result, "RAMP");
    return [
      {
        ...{ what: "Code", formula: "input / 3.3 V · 1024, rounded down", format: (value) => value.toFixed(0) },
        ...{ expected: Math.min(Math.floor(input / LSB), CODES - 1), found: found?.code ?? NaN },
      },
      {
        ...{ what: "Error from the middle of the code", formula: "0.5 LSB at most without mismatch", format: inSteps },
        ...{ expected: 0.5, found: Math.abs(found?.error ?? NaN) },
      },
    ];
  },
  remark: () =>
    "Each division is one clock and one bit, the largest first. A bit stays if the DAC is not above the input with it.",
};

/** The codes around the middle, where the largest weight takes over from all others. */
const MIDDLE = CODES / 2;
const SHOWN = 10;
const PER_CODE = 8;

/** How wide a code is, in LSB: its share of the ramp. */
export function widthOf(samples: readonly Conversion[], code: number): number {
  const step = (2 * SHOWN) / (samples.length + 1);
  return samples.filter((sample) => sample.code === code).length * step;
}

/** The step at the middle is the largest weight less all others. Each is off by its share of `sigma`. */
export const spreadAtMiddle = (sigma: number): number => sigma * Math.sqrt((4 ** BITS - 1) / 3);

function stairsRemark(result: SimulationResult): string {
  const samples = conversions(result, "RAMP");
  const width = widthOf(samples, MIDDLE - 1);
  if (width === 0) {
    return `Code ${MIDDLE - 1} never comes: the largest weight is smaller than all others together, so the DAC steps back there.`;
  }
  if (width > 1.4) return `Code ${MIDDLE - 1} is too wide: the largest weight is more than one step above all others together.`;
  if (width < 0.6) return `Code ${MIDDLE - 1} is too narrow: the largest weight is less than one step above all others together.`;
  return "All steps are about as wide as they should be. Turn the knob Chip: each number has other weights.";
}

const stairs: ChipDemo = {
  id: "converter-stairs",
  title: "Staircase",
  label: "The codes over the input around the middle of the range, and the staircase of a perfect converter",
  isSlow: true,
  knobs: [mismatch, chip],
  deck: ([sigma = 0, seed = 1]) => {
    const [from, to] = [MIDDLE - SHOWN, MIDDLE + SHOWN].map((code) => exactly(code * LSB));
    return bench(
      "The staircase of a SAR converter around the middle of its range",
      `N_RAMP=${2 * SHOWN * PER_CODE} N_SINE=0 V_FROM=${from} V_TO=${to} ${weightsOf(sigma, seed)}`,
      ".tran 100n 1m",
    );
  },
  picture(result) {
    const samples = conversions(result, "RAMP");
    const x = Float64Array.from(samples, ({ input }) => input);
    const whole = (value: number) => value.toFixed(0);
    return {
      x: { from: MIDDLE - SHOWN, to: MIDDLE + SHOWN, unit: "LSB", format: whole },
      y: { from: MIDDLE - 12, to: MIDDLE + 12, unit: "", format: whole },
      traces: [
        { name: "perfect", channel: 1, ...steps(x, x.map(Math.floor)) },
        { name: "code", channel: 2, ...steps(x, Float64Array.from(samples, ({ code }) => code)) },
      ],
    };
  },
  compare(result, [sigma = 0]) {
    const samples = conversions(result, "RAMP");
    return [
      {
        ...{ what: `Width of code ${MIDDLE - 1}`, formula: "largest weight − all others", format: inSteps },
        ...{ expected: 1, found: widthOf(samples, MIDDLE - 1) },
      },
      {
        ...{ what: "Its error, usually", formula: "mismatch · √(4¹⁰ / 3)", format: inSteps },
        ...{ expected: spreadAtMiddle(sigma), found: Math.abs(widthOf(samples, MIDDLE - 1) - 1) },
      },
    ];
  },
  remark: (_, result) => stairsRemark(result),
};

/** A line that jumps where the values change. */
function steps(x: Float64Array, y: Float64Array): Pick<Trace, "x" | "y"> {
  const [across, up]: [number[], number[]] = [[], []];
  y.forEach((value, index) => {
    if (index > 0 && value !== y[index - 1]) {
      across.push(x[index] ?? 0);
      up.push(y[index - 1] ?? 0);
    }
    across.push(x[index] ?? 0);
    up.push(value);
  });
  return { x: across, y: up };
}

const SAMPLES = 256;
/** From one line of the spectrum to the next. */
const LINE = 1 / (SAMPLES * CONVERSION);

/** An odd number of cycles has no common factor with the samples, so each sample meets another part of the sine. */
export const cyclesFor = (frequency: number): number =>
  Math.min(Math.max(2 * Math.round((frequency / LINE - 1) / 2) + 1, 1), SAMPLES / 2 - 1);

/** What a perfect converter gives for a sine of 98 % of the range. */
const BEST = 6.02 * BITS + 1.76 + 20 * Math.log10(0.98);
const bitsOf = (ratio: number) => (ratio - 1.76) / 6.02;
const decibels = (power: number) => 10 * Math.log10(power);

const spectrumIn = (result: SimulationResult): Spectrum =>
  spectrumOf(Float64Array.from(conversions(result, "SINE"), ({ code }) => code), CONVERSION, "rectangular");

/** The sine beside everything else, in decibels. */
export function sndrOf(spectrum: Spectrum, cycles: number): number {
  const signal = spectrum.power[cycles] ?? NaN;
  return decibels(signal / (bandPower(spectrum, 1, spectrum.power.length - 1) - signal));
}

/** Lines of a spectrum as strokes from the bottom of the screen. */
function strokes(levels: [frequency: number, level: number][], bottom: number): Pick<Trace, "x" | "y"> {
  return {
    x: levels.flatMap(([frequency]) => [frequency, frequency, frequency]),
    y: levels.flatMap(([, level]) => [bottom, Math.max(level, bottom), bottom]),
  };
}

/** Errors in LSB: what the open switch lets through during a search, and what the weights do. */
function errorsOf([frequency = 0, sigma = 0, open = 1]: Values): { leak: number; weights: number } {
  const search = BITS * CLOCK;
  const moved = Math.min(Math.PI * cyclesFor(frequency) * LINE * search, 2) * 0.49 * CODES;
  return { leak: (moved * search) / 2 / (open * 2e-12), weights: spreadAtMiddle(sigma) / 2 };
}

function spectrumRemark(values: Values): string {
  const { leak, weights } = errorsOf(values);
  if (leak > Math.max(weights, 0.5)) {
    const time = engineering((values[2] ?? 0) * 2e-12, "s", 2);
    return `The open switch leaks: the hold capacitor follows the input with ${time}, while the search takes 500 ns.`;
  }
  if (weights > 0.25) return "Weights that are off bend the staircase, and that adds lines at other frequencies.";
  return `Only the rounding to whole codes is left. The record holds ${cyclesFor(values[0] ?? 0)} whole cycles, so it needs no window.`;
}

const spectrum: ChipDemo = {
  id: "converter-spectrum",
  title: "Spectrum",
  label: "The spectrum of the codes for a sine: one high line, and errors far below it",
  isSlow: true,
  knobs: [
    {
      ...{ label: "Frequency", from: LINE, to: (SAMPLES / 2 - 1) * LINE, value: 7 * LINE, log: true, channel: 1 },
      format: (value) => engineering(cyclesFor(value) * LINE, "Hz", 3),
    },
    { ...mismatch, value: 0 },
    { label: "R open", from: 1e6, to: 1e12, value: 1e12, log: true, channel: 4, format: (value) => engineering(value, "Ω", 2) },
  ],
  deck: ([frequency = 0, sigma = 0, open = 0]) =>
    bench(
      "A SAR converter samples a sine",
      `N_RAMP=0 N_SINE=${SAMPLES} CYCLES=${cyclesFor(frequency)} SIGMA=${spice(sigma)} R_OFF=${spice(open)}`,
      ".tran 100n 1m",
    ),
  picture(result, [frequency = 0]) {
    const found = spectrumIn(result);
    const cycles = cyclesFor(frequency);
    const top = found.power[cycles] ?? 1;
    const lines = Array.from(found.power, (power, bin): [number, number] => [bin * LINE, decibels(power / top)]);
    const y = { from: -120, to: 40, unit: "dB", format: (value: number) => `${value.toFixed(0).replace("-", "−")} dB` };
    const errors = lines.filter((_, bin) => bin > 0 && bin !== cycles);
    return {
      x: { from: 0, to: 1 / (2 * CONVERSION), unit: "Hz", format: (value) => engineering(value, "Hz", 3) },
      y,
      traces: [
        { name: "noise and distortion", channel: 2, ...strokes(errors, y.from) },
        { name: "sine", channel: 1, ...strokes(lines.slice(cycles, cycles + 1), y.from) },
      ],
    };
  },
  compare(result, [frequency = 0]) {
    const ratio = sndrOf(spectrumIn(result), cyclesFor(frequency));
    return [
      {
        ...{ what: "Sine to noise and distortion", formula: "6.02 · 10 + 1.76 dB, less 0.18 dB for 98 %" },
        ...{ format: (value) => `${value.toFixed(1)} dB`, expected: BEST, found: ratio },
      },
      {
        ...{ what: "Effective number of bits", formula: "(ratio − 1.76 dB) / 6.02 dB" },
        ...{ format: (value) => value.toFixed(2), expected: bitsOf(BEST), found: bitsOf(ratio) },
      },
    ];
  },
  remark: spectrumRemark,
};

export const CONVERTERS = [search, stairs, spectrum];
