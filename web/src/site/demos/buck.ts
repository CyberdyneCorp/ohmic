/**
 * The buck converter from `examples` in three views: a step of the load, one period of the PWM, and the loop, for which
 * an average takes the place of the switches. The first two use the version without a clock, which runs faster.
 */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import { spice } from "../controls/spice";
import type { Axis } from "../controls/axis";
import type { Picture, Trace } from "../controls/tube";
import { type ChipDemo, type Comparison, roundUp } from "./chips";
import { column, measured, table } from "./read";

type Values = readonly number[];

const [SUPPLY, TARGET, LIGHT_LOAD] = [12, 3.3, 0.5];
const [R_ON, R_COIL, R_CAPACITOR] = [0.05, 0.08, 0.02];
const PERIOD = 10e-6;
/** Numbers of the feedback converter for each volt, and steps of the PWM in a period. */
const [CODES, STEPS] = [1024 / 6.6, 100];
/** When the load goes up and down again, and the end, in seconds. The output needs a while to settle after the start. */
const [HEAVY, LIGHT, END] = [1.5e-3, 2.0e-3, 2.4e-3];
/** What is measured at rest: the last periods before the load changes. */
const COUNT = 5;

interface Parts {
  load: number;
  kp: number;
  ki: number;
  kd: number;
  /** Seconds in which both switches are open. */
  dead: number;
  l: number;
  c: number;
}

export const partsOf = ([load = 0, kp = 0, ki = 0, kd = 0, dead = 0, l = 1, c = 1]: Values): Parts => ({
  ...{ load, kp, ki, kd, dead, l, c },
});

/** From the sample of the output to the end of the pulse, which is what the duty cycle moves. */
const delayOf = ({ dead }: Parts) => (TARGET / SUPPLY) * PERIOD + dead;

/** Gain and phase in radians of the averaged loop by hand: PID, delay, and output filter. */
export function gainAt(parts: Parts, frequency: number): { gain: number; phase: number } {
  const { kp, ki, kd, l, c } = parts;
  const w = 2 * Math.PI * frequency;
  const turn = w * PERIOD;
  // z = exp(j · turn): kp + ki / (1 - 1/z) + kd · (1 - 1/z)
  const real = kp + ki / 2 + kd * (1 - Math.cos(turn));
  const imaginary = kd * Math.sin(turn) - ki / 2 / Math.tan(turn / 2);
  const x = -1 / (w * c);
  const series = R_ON + R_COIL + R_CAPACITOR;
  const filter = Math.hypot(R_CAPACITOR, x) / Math.hypot(series, w * l + x);
  return {
    gain: ((Math.hypot(real, imaginary) * filter * SUPPLY) / STEPS) * CODES,
    phase:
      Math.atan2(imaginary, real) + Math.atan2(x, R_CAPACITOR) - Math.atan2(w * l + x, series) - w * delayOf(parts),
  };
}

/** Where the gain falls to 1 for the last time, and how far the phase is from half a turn there, in degrees. */
export function loopOf(parts: Parts): { crossover: number; margin: number } {
  const highest = 0.5 / PERIOD;
  let frequency = highest;
  while (frequency > 100 && gainAt(parts, frequency).gain < 1) frequency /= 1.002;
  if (frequency === highest) return { crossover: NaN, margin: NaN };
  return { crossover: frequency, margin: 180 + (gainAt(parts, frequency).phase * 180) / Math.PI };
}

const ON = (TARGET / SUPPLY) * PERIOD;
/** How far the current of the inductor goes up and down in a period. */
export const currentRipple = ({ l }: Parts) => (TARGET * (PERIOD - ON)) / l;

/** The resistance of the capacitor makes most of it. The capacitor adds something where its voltage has a peak between the edges. */
export function voltageRipple(parts: Parts): number {
  const tau = R_CAPACITOR * parts.c;
  const added = [ON, PERIOD - ON].map((time) => Math.max(time / 2 - tau, 0) ** 2 / time);
  return currentRipple(parts) * (R_CAPACITOR + added.reduce((sum, one) => sum + one, 0) / (2 * parts.c));
}

interface Course {
  time: Float64Array;
  output: Float64Array;
  /** Of the inductor. */
  current: Float64Array;
}

function courseOf(result: SimulationResult): Course {
  const set = table(result, "tran");
  const time = Float64Array.from(set?.scale?.real ?? []);
  return { time, output: column(set, "v(out)"), current: column(set, "i(l1)") };
}

/** The lowest and the highest of the values between two times. */
export function limits(time: Float64Array, values: Float64Array, from = -Infinity, to = Infinity): [number, number] {
  let [least, most] = [Infinity, -Infinity];
  values.forEach((value, index) => {
    const at = time[index] ?? NaN;
    if (at < from || at > to) return;
    least = Math.min(least, value);
    most = Math.max(most, value);
  });
  return [least, most];
}

const degrees = (value: number) => `${value.toFixed(1).replace("-", "−")}°`;
/** A time in more digits than a value of a part has. */
const seconds = (time: number) => `${Number((time * 1e6).toPrecision(6))}u`;
const unit = (name: string, digits: number) => (value: number) => engineering(value, name, digits);
const gain = (value: number) => (value === 0 ? "0" : value.toPrecision(2));

const knobs: ChipDemo["knobs"] = [
  { label: "Load", from: 1, to: 4, value: 2, channel: 3, format: unit("A", 2) },
  { label: "KP", from: 0.02, to: 0.2, value: 0.05, log: true, channel: 1, format: gain },
  { label: "KI", from: 0.004, to: 0.04, value: 0.012, log: true, channel: 1, format: gain },
  { label: "KD", from: 0, to: 1.5, value: 0.7, channel: 1, format: gain },
  {
    ...{ label: "Dead time", from: 0, to: 1e-6, value: 200e-9, channel: 5 },
    format: (value) => `${Math.round(value * 1e9)} ns`,
  },
  { label: "L", from: 22e-6, to: 220e-6, value: 47e-6, log: true, channel: 2, format: unit("H", 2) },
  { label: "C", from: 47e-6, to: 470e-6, value: 100e-6, log: true, channel: 4, format: unit("F", 2) },
];

/** The averaged converter. Its loop is broken at `Vtest`, whose voltage is small. */
function averaged(parts: Parts): string {
  const { load, kp, ki, kd, l, c } = parts;
  return `.hdl "buck_averaged.va"
.model loop buck_averaged t_delay=${spice(delayOf(parts))}
+ kp=${spice(kp)} ki=${spice(ki)} kd=${spice(kd)} l_val=${spice(l)} c_val=${spice(c)}
Vin2  in2    0    12
N3    in2    out2 0 sense loop
Vtest sense  out2 dc 0 ac 1
Iload out2   0    ${spice(load)}
.ac dec 100 200 50k
.meas ac crossover when vdb(out2)=vdb(sense) cross=last
.meas ac after     find vp(out2)  when vdb(out2)=vdb(sense) cross=last
.meas ac before    find vp(sense) when vdb(out2)=vdb(sense) cross=last
.print ac v(out2) v(sense)`;
}

/** The converter with its switches. `drive` is the source whose volts are the amperes of the load. */
function switching(values: Values, drive: string): string {
  const { kp, ki, kd, dead, l, c } = partsOf(values);
  const names = Array.from({ length: COUNT }, (_, index) => `r${index + 1}`);
  const ripples = names.map((name, index) => {
    const from = HEAVY - (COUNT - index) * PERIOD;
    return `.meas tran ${name} pp v(out) from=${seconds(from)} to=${seconds(from + PERIOD)}`;
  });
  return `.hdl "buck_fast.vams"
Vin   vin  0 12
N1    out  0 hs ls buck_controller SOFT_START=80 t_dead=${spice(dead)}
+ kp=${spice(kp)} ki=${spice(ki)} kd=${spice(kd)}
N2    vin  sw 0 hs ls buck_switches
L1    sw   1 ${spice(l)}
Rdcr  1    out ${spice(R_COIL)}
C1    out  2 ${spice(c)}
Resr  2    0 ${spice(R_CAPACITOR)}
* An electronic load: at an output below 0.5 V it takes less
Vload load 0 ${drive}
Bload out  0 i={v(load)*min(max(v(out)/0.5,0),1)}
* The ripple of single periods, without the slow changes from one to the next
${ripples.join("\n")}
.meas tran ripple param='(${names.join("+")})/${COUNT}'`;
}

/** The phase from -180 to 180 degrees around half a turn. */
const nearHalf = (radians: number) => {
  const angle = (radians * 180) / Math.PI;
  return angle - 360 * Math.round(angle / 360);
};

/** `after` and `before` are the phases on both sides of the break. A minus sign is the half turn of the feedback. */
const measuredMargin = (result: SimulationResult) =>
  nearHalf(measured(result, "after") - measured(result, "before"));

const compareMargin = (result: SimulationResult, values: Values): Comparison => ({
  ...{ what: "Phase margin", formula: "PID, delay and filter; averaged", format: degrees },
  ...{ expected: loopOf(partsOf(values)).margin, found: measuredMargin(result) },
});

const compareRipple = (result: SimulationResult, values: Values): Comparison => ({
  ...{ what: "Ripple of the output", formula: "ΔI · ESR, and what C adds", format: unit("V", 3) },
  ...{ expected: voltageRipple(partsOf(values)), found: measured(result, "ripple") },
});

/** What is wrong with these values, if anything. */
function advice(values: Values): string {
  const parts = partsOf(values);
  const { margin } = loopOf(parts);
  // With small parts the gain falls to 1 near half the frequency of the PWM, where the delay costs more than KD gives.
  if (margin < 30 && loopOf({ ...parts, kd: 0.9 * parts.kd }).margin > margin) {
    return "KD is so large that the loop reacts to single periods of the PWM, and its delay leaves little phase margin. Less KD calms it.";
  }
  if (margin < 0) return "The phase margin is below zero, so the loop feeds its own swing. More KD or less KP and KI calm it.";
  if (parts.dead === 0) {
    return "No dead time: at each edge both switches short the supply for some nanoseconds. Real ones may not survive it.";
  }
  if (margin < 30) return "Little phase margin: the output rings after each step. More KD helps.";
  return "";
}

/** An axis for half of the screen, which begins at a whole division and has zero in it. */
export function fourDivisions([least, most]: [number, number], unit: string): Axis {
  const [low, high] = [Math.min(least, 0), Math.max(most, 0)];
  let division = roundUp((high - low) / 4 || 1);
  let from = Math.floor(low / division) * division;
  if (from + 4 * division < high) {
    division = roundUp(1.01 * division);
    from = Math.floor(low / division) * division;
  }
  return { from, to: from + 4 * division, unit };
}

/** What the first view shows before the load goes up. */
const LEAD = 0.1e-3;

const load: ChipDemo = {
  id: "buck-load",
  title: "Load step",
  label: "Output voltage, current of the inductor and load of the buck converter, while the load goes up and down again",
  ...{ isSlow: true, sharesValues: true, knobs },
  deck: (values) => `A buck converter follows steps of its load
${switching(values, `pulse(${LIGHT_LOAD} ${spice(partsOf(values).load)} ${spice(HEAVY)} 1u 1u ${spice(LIGHT - HEAVY)} 1)`)}
.tran 1u ${spice(END)}
.meas tran wander pp v(out) from=${seconds(HEAVY - 0.2e-3)} to=${seconds(HEAVY)}
.print tran v(out) i(L1) v(load)
* The same loop for small signals, with an average in place of the switches
${averaged(partsOf(values))}
.end
`,
  picture(result) {
    const { time, output, current } = courseOf(result);
        const [least, most] = limits(time, output, HEAVY - LEAD);
    const size = roundUp(Math.max(1.05 * Math.max(TARGET - least, most - TARGET), 0.5));
    const y = { from: TARGET - size, to: TARGET + size, unit: "V" };
    const axis = fourDivisions(limits(time, current, HEAVY - LEAD), "A");
    const x = time.map((one) => one - HEAVY);
    return {
      ...{ x: { from: -LEAD, to: END - HEAVY, unit: "s" }, y, unlabelled: true },
      traces: [
        { name: "output", channel: 1, axis: y, band: [0, 0.5], x, y: output },
        { name: "inductor", channel: 2, axis, band: [0.5, 1], x, y: current },
        {
          ...{ name: "load", channel: 3, axis, band: [0.5, 1] },
          x,
          y: column(table(result, "tran"), "v(load)"),
        },
      ],
    };
  },
  compare(result, values) {
    const parts = partsOf(values);
    const { time, output } = courseOf(result);
    const [least] = limits(time, output, HEAVY, LIGHT);
    return [
      compareMargin(result, values),
      {
        ...{ what: "Dip after the step", formula: "about ΔI / (2π · crossover · C)", format: unit("V", 2) },
        expected: (parts.load - LIGHT_LOAD) / (2 * Math.PI * loopOf(parts).crossover * parts.c),
        found: TARGET - least,
      },
      compareRipple(result, values),
    ];
  },
  remark(values, result) {
    const { time, output } = courseOf(result);
    const [least, most] = limits(time, output, HEAVY);
    const [low, high] = [least, most].map((value) => engineering(value, "V", 3).replace("-", "−"));
    const seen = `The output goes from ${low} to ${high}.`;
    const text = advice(values);
    if (text) return `${text} ${seen}`;
    // A swing that is larger than the ripple and a few steps of the PWM.
    if (measured(result, "wander") > voltageRipple(partsOf(values)) + 0.06) {
      return `${seen} It is not at rest yet, although the margin is good: KI is small, or the duty cycle was at its limit.`;
    }
    return `${seen} The loop comes to rest. Turn KD down to see it swing.`;
  },
};

/** What the second view shows: a period and a half, from 2 us before a pulse. */
const [WIDTH, BEFORE] = [15e-6, 2e-6];

const period: ChipDemo = {
  id: "buck-period",
  title: "One period",
  label: "Both gate signals, the current of the inductor and the output of the buck converter over one period and a half",
  ...{ isSlow: true, sharesValues: true, knobs },
  deck: (values) => `One period of a buck converter
${switching(values, spice(partsOf(values).load))}
.tran 20n ${seconds(HEAVY)} ${seconds(HEAVY - (COUNT + 1) * PERIOD)} 1u
.print tran v(hs) v(ls) i(L1) v(out)
* The same loop for small signals, with an average in place of the switches
${averaged(partsOf(values))}
.end
`,
  picture: periodPicture,
  compare(result, values) {
    const { time, current } = courseOf(result);
    const [least, most] = limits(time, current, HEAVY - PERIOD);
    return [
      {
        ...{ what: "Ripple of the current, ΔI", formula: "V · (1 − D) · T / L", format: unit("A", 3) },
        ...{ expected: currentRipple(partsOf(values)), found: most - least },
      },
      compareRipple(result, values),
      compareMargin(result, values),
    ];
  },
  remark: (values) =>
    advice(values) ||
    "In the dead time both gates are low. The current rises while hs is high, and the resistance of C turns that into ripple.",
};

function periodPicture(result: SimulationResult): Picture {
  const { time, output, current } = courseOf(result);
  const set = table(result, "tran");
  const gates = ["hs", "ls"].map((name) => column(set, `v(${name})`));
  const upper = gates[0] ?? output;
  // The picture begins at a pulse, so that it stands still while a knob turns.
  const rise = time.findIndex((one, index) => one > (time[0] ?? 0) + BEFORE && (upper[index] ?? 0) > 0.5 && (upper[index - 1] ?? 1) <= 0.5);
  const start = (time[Math.max(rise, 0)] ?? 0) - BEFORE;
  const x = time.map((one) => one - start);
  const around = (values: Float64Array, unit: string, least: number): Axis => {
    const [low, high] = limits(x, values, 0, WIDTH);
    const size = roundUp(Math.max(high - low, least));
    const middle = (low + high) / 2;
    // Two divisions and a half
    return { from: middle - size / 1.6, to: middle + size / 1.6, unit };
  };
  const gate: Axis = { from: -0.1, to: 1.1, unit: "" };
  const y = around(output, "V", 5e-3);
  const traces: Trace[] = [
    { name: "hs", channel: 1, axis: gate, band: [0, 0.16], x, y: gates[0] ?? [] },
    { name: "ls", channel: 5, axis: gate, band: [0.18, 0.34], x, y: gates[1] ?? [] },
    { name: "inductor", channel: 2, axis: around(current, "A", 0.05), band: [0.36, 0.6725], x, y: current },
    { name: "output", channel: 3, axis: y, band: [0.6875, 1], x, y: output },
  ];
  return { x: { from: 0, to: WIDTH, unit: "s" }, y, unlabelled: true, traces };
}

const loop: ChipDemo = {
  id: "buck-loop",
  title: "Loop, averaged",
  label: "Gain of the averaged loop in decibels, and its phase above minus 180 degrees, over the frequency",
  ...{ sharesValues: true, knobs },
  deck: (values) => `The loop of a buck converter, averaged over the periods of its PWM
${averaged(partsOf(values))}
.end
`,
  picture(result) {
    const set = table(result, "ac");
    const [output, sense] = ["v(out2)", "v(sense)"].map((name) => set?.waves.find((wave) => wave.name === name));
    const phase = (index: number) => {
      const [a, b] = [output, sense].map((wave) => Math.atan2(wave?.imaginary?.[index] ?? NaN, wave?.real[index] ?? NaN));
      return nearHalf((a ?? NaN) - (b ?? NaN));
    };
    const [above, below] = [column(set, "v(out2)", "decibels"), column(set, "v(sense)", "decibels")];
    const x = set?.scale?.real ?? [];
    return {
      x: { from: 200, to: 50e3, unit: "Hz", log: true },
      y: { from: -60, to: 60, unit: "dB", format: (value) => `${value.toFixed(0).replace("-", "−")} dB` },
      traces: [
        { name: "gain", channel: 1, x, y: above.map((value, index) => value - (below[index] ?? NaN)) },
        {
          ...{ name: "phase above −180°", channel: 2, axis: { from: -180, to: 180, unit: "°" } },
          ...{ x, y: above.map((_, index) => phase(index)) },
        },
      ],
    };
  },
  compare: (result, values) => [
    {
      ...{ what: "Crossover, gain 0 dB", formula: "PID, delay and filter", format: unit("Hz", 3) },
      ...{ expected: loopOf(partsOf(values)).crossover, found: measured(result, "crossover") },
    },
    compareMargin(result, values),
  ],
  remark: (values) =>
    `Averaged: this view has no switches, so it follows the knobs at once. ${advice(values) || "The margin is the phase where the gain crosses 0 dB, in the middle. 45° or more is calm."}`,
};

export const BUCKS = [load, period, loop];
