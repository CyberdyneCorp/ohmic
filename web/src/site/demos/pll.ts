/**
 * The PLL with its test bench from `examples`, after a step of its reference. The model is the same, but the reference
 * has 1 MHz and not 10, so that a run takes a fraction of a second.
 */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import { spice } from "../controls/spice";
import type { ChipDemo } from "./chips";
import { column, table, trace } from "./read";

type Values = readonly number[];

const REFERENCE = 1e6;
const STEP = 0.02;
/** The oscillator has 5 MHz at 1.65 V, the middle of its range, and this gain in Hz/V. */
const GAIN = 2.5e6;
const FREE = 5e6;
const MIDDLE = 1.65;
/** The first edge of the reference, and the reset of the bench. */
const START = 0.2e-6;
/** The bench calls the loop locked after so many good periods, with these limits for the phase and the frequency. */
const [COUNT, PHASE, FREQUENCY] = [20, 0.01, 0.001];
const LONGEST = 500e-6;

interface Parts {
  divider: number;
  current: number;
  r: number;
  c1: number;
  c2: number;
}

export const partsOf = ([divider = 4, current = 0, r = 0, c1 = 0, c2 = 0]: Values): Parts => ({
  ...{ divider: Math.round(divider), current, r, c1, c2 },
});

/** The formulas for a loop without its second capacitor. */
export function formulasOf({ divider, current, r, c1 }: Parts): { natural: number; damping: number; bandwidth: number } {
  const natural = Math.sqrt((current * GAIN) / (divider * c1));
  return { natural, damping: (natural * r * c1) / 2, bandwidth: (current * r * GAIN) / divider / (2 * Math.PI) };
}

interface Course {
  time: number[];
  /** Change of the control voltage. */
  voltage: number[];
  /** From the step until the bench would call the loop locked. */
  lock: number;
}

/** The averaged loop with both capacitors after the step: phase error in periods and two voltages, in small steps of time. */
export function linearLoop({ divider, current, r, c1, c2 }: Parts): Course {
  const period = 1 / (REFERENCE * (1 + STEP));
  // The fastest time constant is that of the resistor and the smaller capacitor.
  const steps = Math.ceil(Math.max(20, (4 * period) / (r * c2)));
  const dt = period / steps;
  const course: Course = { time: [0], voltage: [0], lock: 0 };
  let [phase, control, first] = [0, 0, 0];
  for (let count = 1; count * period < LONGEST; count++) {
    const before = phase;
    for (let step = 0; step < steps; step++) {
      const through = (control - first) / r;
      // The voltages first, and the phase from the new one, so that the sum stays stable.
      control += (dt * (current * phase - through)) / c2;
      first += (dt * through) / c1;
      phase += dt * (REFERENCE * STEP - (GAIN / divider) * control);
    }
    course.time.push(count * period);
    course.voltage.push(control);
    if (Math.abs(phase) > PHASE || Math.abs(phase - before) > FREQUENCY) course.lock = (count + COUNT) * period;
  }
  return course;
}

/** Time before and after the step. */
const settling = (lock: number): number => Math.min(Math.max(1.3 * lock + 20e-6, 60e-6), LONGEST);

const messages = (result: SimulationResult): string[] =>
  result.points.flatMap(({ analyses }) => analyses.flatMap(({ texts }) => texts));

/** The mean frequency over each period of the divided clock, from the messages of the bench. */
export function frequencies(result: SimulationResult): { time: number; frequency: number }[] {
  const lines = messages(result).map((line) => line.split(","));
  return lines
    .filter(([name]) => name === "TRACE")
    .map(([, time, , megahertz]) => ({ time: Number(time), frequency: Number(megahertz) * 1e6 }));
}

/** How long the loop needed after the step, or nothing if it was not locked at the end. */
export function lockTime(result: SimulationResult): number {
  const lines = messages(result);
  const step = lines.findIndex((line) => line.startsWith("f_out"));
  const locked = lines.slice(step + 1).findLast((line) => line.startsWith("locked"));
  return step < 0 || !locked ? NaN : Number(locked.split(" ")[1]) * 1e-6;
}

/** The damping that belongs to how far the first capacitor goes beyond its new voltage. */
export function dampingOf(result: SimulationResult, step: number): number {
  const set = table(result, "tran");
  const times = set?.scale?.real ?? [];
  const voltages = column(set, "v(n1#dut.n_lp)");
  const start = times.findIndex((time) => time >= step);
  const [from, to] = [voltages[start] ?? NaN, voltages.at(-1) ?? NaN];
  const highest = voltages.subarray(start).reduce((most, value) => Math.max(most, value), 0);
  const beyond = (highest - to) / (to - from);
  // Less is not a swing, but what one pulse of the pump does.
  if (!(beyond > 0.005)) return NaN;
  const depth = Math.log(beyond);
  return -depth / Math.hypot(Math.PI, depth);
}

function remark(values: Values): string {
  const parts = partsOf(values);
  const { damping, bandwidth } = formulasOf(parts);
  if (bandwidth > REFERENCE / 10) {
    const jump = engineering(parts.current * parts.r, "V", 2);
    return `The loop is fast for a reference of 1 MHz: each pulse of the pump pushes ${jump} at R, which C2 has to smooth.`;
  }
  if (damping < 0.5) return "Little damping: the voltage swings around its new value. More resistance or current calms it.";
  if (damping > 2) return "Much damping: the voltage is close to its new value soon, but the last part of the way takes long.";
  return "The loop goes to its new frequency without much of a swing. Turn R down to see it ring.";
}

const loop: ChipDemo = {
  id: "pll-step",
  title: "Step",
  label: "Output frequency and control voltage of the PLL after its reference became 2 % faster, and what the formulas say",
  isSlow: true,
  knobs: [
    { label: "Divider", from: 2, to: 8, value: 4, channel: 1, format: (value) => Math.round(value).toFixed(0) },
    { label: "Current", from: 50e-6, to: 200e-6, value: 100e-6, log: true, channel: 4, format: (value) => engineering(value, "A", 2) },
    { label: "R", from: 1.5e3, to: 10e3, value: 2e3, log: true, channel: 2, format: (value) => engineering(value, "Ω", 2) },
    { label: "C1", from: 2e-9, to: 10e-9, value: 5e-9, log: true, channel: 3, format: (value) => engineering(value, "F", 2) },
    { label: "C2", from: 50e-12, to: 500e-12, value: 100e-12, log: true, channel: 5, format: (value) => engineering(value, "F", 2) },
  ],
  deck(values) {
    const parts = partsOf(values);
    const { divider, current, r, c1, c2 } = parts;
    const start = MIDDLE + (divider * REFERENCE - FREE) / GAIN;
    const settle = settling(linearLoop(parts).lock);
    return `A PLL follows a step of its reference
.hdl "tb_pll_cp_intn.vams"
* The model of the 100 MHz example with a reference of 1 MHz
N1 tb_pll_cp_intn DIV_N=${divider} I_CP=${spice(current)}
+ R_LP=${spice(r)} C1_LP=${spice(c1)} C2_LP=${spice(c2)}
+ F_REF=${spice(REFERENCE)} STEP=${1 + STEP} F_FREE=${spice(FREE)} K_VCO=${spice(GAIN)} T_RST=20
+ V_START=${start.toFixed(4)} T_SETTLE=${settle.toPrecision(4)} TRACE=2 CHECK=0
.tran 100n 2m
.save v(n1#vctrl) v(n1#dut.n_lp)
.end
`;
  },
  picture(result, values) {
    const parts = partsOf(values);
    const { time, voltage, lock } = linearLoop(parts);
    const settle = settling(lock);
    const step = START + settle;
    const before = MIDDLE + (parts.divider * REFERENCE - FREE) / GAIN;
    const change = (parts.divider * REFERENCE * STEP) / GAIN;
    // Both curves have the same height, as the frequency follows the voltage.
    const around = (middle: number, size: number) => ({ from: middle - size, to: middle + 3 * size });
    const y = { ...around(before, change), unit: "V" };
    const axis = { ...around(parts.divider * REFERENCE, parts.divider * REFERENCE * STEP), unit: "Hz" };
    const measured = frequencies(result).filter(({ time }) => time > 0.8 * settle);
    const control = trace(table(result, "tran"), "v(n1#vctrl)", 2, { label: "voltage", axis: y, band: [0.5, 1] });
    return {
      x: { from: -0.1 * settle, to: 0.9 * settle, unit: "s" },
      y,
      unlabelled: true,
      traces: [
        {
          ...{ name: "frequency", channel: 1, axis, band: [0, 0.5] },
          ...{ x: measured.map(({ time }) => time - step), y: measured.map(({ frequency }) => frequency) },
        },
        { ...control, x: Float64Array.from(control.x, (time) => time - step) },
        { name: "formula", channel: 3, band: [0.5, 1], x: time, y: voltage.map((value) => before + value) },
      ],
    };
  },
  compare(result, values) {
    const parts = partsOf(values);
    const { lock } = linearLoop(parts);
    return [
      {
        ...{ what: "Output frequency", formula: "divider · 1.02 MHz", format: (value) => engineering(value, "Hz", 4) },
        ...{ expected: parts.divider * REFERENCE * (1 + STEP), found: frequencies(result).at(-1)?.frequency ?? NaN },
      },
      {
        ...{ what: "Damping", formula: "√(I · K / (n · C1)) · R · C1 / 2", format: (value) => value.toFixed(2) },
        ...{ expected: formulasOf(parts).damping, found: dampingOf(result, START + settling(lock)) },
      },
      {
        ...{ what: "Time to lock", formula: "averaged loop with C2", format: (value) => engineering(value, "s", 3) },
        ...{ expected: lock, found: lockTime(result) },
      },
    ];
  },
  remark,
};

export const PLLS = [loop];
