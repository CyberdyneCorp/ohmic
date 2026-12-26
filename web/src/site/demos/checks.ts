/** Circuits whose answer is known from theory. The decks are those of `examples`. */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import type { RecordingName } from "../records";
import { measured } from "./read";

import divider from "../../../../examples/divider.cir?raw";
import distortion from "../../../../examples/distortion.cir?raw";
import poles from "../../../../examples/filter_poles.cir?raw";
import ports from "../../../../examples/filter_ports.cir?raw";
import noise from "../../../../examples/noise.cir?raw";
import step from "../../../../examples/rc_step.cir?raw";
import resonance from "../../../../examples/rlc_resonance.cir?raw";

export const CHECK_DECKS = {
  "check-divider": divider,
  "check-step": step,
  "check-resonance": resonance,
  "check-poles": poles,
  "check-ports": ports,
  "check-noise": noise,
  "check-distortion": distortion,
} satisfies Partial<Record<RecordingName, string>>;

export interface Check {
  deck: keyof typeof CHECK_DECKS;
  what: string;
  formula: string;
  expected: number;
  read: (result: SimulationResult) => number;
  format: (value: number) => string;
}

const meas = (name: string) => (result: SimulationResult) => measured(result, name);
const unit = (name: string, digits = 6) => (value: number) => engineering(value, name, digits);

/** Boltzmann's constant times 27 °C, in joules. */
const KT = 1.380649e-23 * 300.15;

export const CHECKS: Check[] = [
  {
    deck: "check-divider",
    what: "Voltage divider",
    formula: "12 V · r2 / (r1 + r2)",
    expected: 4,
    read: ({ sets }) => sets[0]?.waves.find(({ name }) => name === "v(out)")?.real[0] ?? NaN,
    format: unit("V"),
  },
  {
    deck: "check-step",
    what: "RC step, time to one half",
    formula: "r · c · ln 2",
    expected: 1e-3 * Math.LN2,
    read: meas("thalf"),
    format: unit("s"),
  },
  {
    deck: "check-step",
    what: "RC step, 10 % to 90 %",
    formula: "r · c · ln 9",
    expected: 1e-3 * Math.log(9),
    read: meas("trise"),
    format: unit("s"),
  },
  {
    deck: "check-resonance",
    what: "RLC resonance, peak",
    formula: "Q / √(1 − 1 / 4Q²)",
    expected: Math.sqrt(1e5) / 10 / Math.sqrt(1 - 100 / 4e5),
    read: meas("peak"),
    format: (value) => value.toFixed(4),
  },
  {
    deck: "check-noise",
    what: "Noise of an RC filter, total",
    formula: "√(kT / C)",
    expected: Math.sqrt(KT / 1e-9),
    read: meas("total"),
    format: unit("V", 5),
  },
  {
    deck: "check-ports",
    what: "Butterworth filter, corner",
    formula: "−10 log 2",
    expected: -10 * Math.log10(2),
    read: meas("corner"),
    format: (value) => `${value.toFixed(5).replace("-", "−")} dB`,
  },
  {
    deck: "check-poles",
    what: "Butterworth filter, pole radius",
    formula: "2π · 100 MHz",
    expected: 2 * Math.PI * 1e8,
    read: meas("radius"),
    format: unit("rad/s"),
  },
  {
    deck: "check-distortion",
    what: "Transistor stage, distortion",
    formula: "√(I₂² + I₃²) / I₁, Bessel functions",
    expected: 4.8278,
    read: ({ points }) => points[0]?.analyses[0]?.fourier[0]?.distortion ?? NaN,
    format: (value) => `${value.toFixed(3)} %`,
  },
];
