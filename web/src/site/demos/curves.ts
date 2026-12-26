/** The curve tracer: families of curves of one device each. */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import type { Axis } from "../controls/axis";
import type { KnobOptions } from "../controls/knob";
import { spice } from "../controls/spice";
import type { Picture } from "../controls/tube";
import { table, trace } from "./read";

export interface CurveDemo {
  id: "npn" | "njf" | "nmos" | "zener";
  title: string;
  model: string;
  knob: Omit<KnobOptions, "onChange">;
  deck: (value: number) => string;
  picture: (result: SimulationResult) => Picture;
}

const milliamperes = (from: number, to: number): Axis => ({ from, to, unit: "A" });

const family = (result: SimulationResult, name: string, x: Axis, y: Axis): Picture => ({
  x,
  y,
  traces: [trace(table(result, "dc"), name, 2, { scale: -1, label: "current" })],
});

export const CURVES: CurveDemo[] = [
  {
    id: "npn",
    title: "Bipolar",
    model: "Gummel-Poon model. Collector current over collector voltage, for 10 to 50 µA into the base.",
    knob: {
      label: "Gain bf",
      ...{ from: 50, to: 300, value: 200, channel: 2 },
      format: (value) => value.toFixed(0),
    },
    deck: (gain) => `Curves of a bipolar transistor
Q1 c b 0 n
Vc c 0 0
Ib 0 b 0
.model n npn(is=10f bf=${spice(gain)} vaf=60 rc=2)
.dc Vc 0 10 0.1 Ib 10u 50u 10u
.print dc i(Vc)
.end
`,
    picture: (result) =>
      family(result, "i(vc)", { from: 0, to: 10, unit: "V" }, milliamperes(0, 16e-3)),
  },
  {
    id: "njf",
    title: "JFET",
    model: "Shichman-Hodges model. Drain current over drain voltage, for −2 to 0 V at the gate.",
    knob: {
      label: "Threshold vto",
      ...{ from: -4, to: -1, value: -2, channel: 2 },
      format: (value) => `${value.toFixed(1)} V`,
    },
    deck: (threshold) => `Curves of a junction field-effect transistor
J1 d g 0 n
Vd d 0 0
Vg g 0 0
.model n njf(vto=${spice(threshold)} beta=1m lambda=20m)
.dc Vd 0 10 0.1 Vg -2 0 0.5
.print dc i(Vd)
.end
`,
    picture: (result) =>
      family(result, "i(vd)", { from: 0, to: 10, unit: "V" }, milliamperes(0, 16e-3)),
  },
  {
    id: "nmos",
    title: "MOSFET",
    model: "Level 1 model. Drain current over drain voltage, for 1 to 3 V at the gate.",
    knob: {
      label: "Width w",
      ...{ from: 2e-6, to: 20e-6, value: 10e-6, channel: 2 },
      format: (value) => engineering(value, "m", 2),
    },
    deck: (width) => `Curves of a MOS transistor
M1 d g 0 0 n w=${spice(width)} l=1u
Vd d 0 0
Vg g 0 0
.model n nmos(level=1 vto=0.7 kp=110u lambda=0.04)
.dc Vd 0 5 0.05 Vg 1 3 0.5
.print dc i(Vd)
.end
`,
    picture: (result) =>
      family(result, "i(vd)", { from: 0, to: 5, unit: "V" }, milliamperes(0, 8e-3)),
  },
  {
    id: "zener",
    title: "Zener diode",
    model: "Junction diode with breakdown. Current over voltage at 0, 50 and 100 °C.",
    knob: {
      label: "Breakdown bv",
      ...{ from: 3, to: 7, value: 5.1, channel: 2 },
      format: (value) => `${value.toFixed(1)} V`,
    },
    deck: (breakdown) => `Curves of a Zener diode
D1 a 0 z
Va a 0 0
.model z d(is=1n n=1.8 rs=4 bv=${spice(breakdown)} ibv=1m)
.dc Va -8 1.2 0.02 temp 0 100 50
.print dc i(Va)
.end
`,
    picture: (result) =>
      family(result, "i(va)", { from: -8, to: 2, unit: "V" }, milliamperes(-40e-3, 40e-3)),
  },
];
