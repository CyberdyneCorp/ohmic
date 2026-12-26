/** The three circuits of the instrument at the top of the page. */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import type { KnobOptions } from "../controls/knob";
import { spice } from "../controls/spice";
import type { Picture } from "../controls/tube";
import { table, trace } from "./read";

type Setting = Omit<KnobOptions, "onChange">;

export interface Circuit {
  id: "ringing" | "clipping" | "astable";
  title: string;
  knobs: [Setting, Setting];
  deck: (first: number, second: number) => string;
  picture: (result: SimulationResult) => Picture;
}

const ohms = (value: number) => engineering(value, "Ω", 2);
const farads = (value: number) => engineering(value, "F", 2);
const volts = (value: number) => engineering(value, "V", 2);

export const CIRCUITS: Circuit[] = [
  {
    id: "ringing",
    title: "Ringing",
    knobs: [
      { label: "Resistance", from: 5, to: 2000, value: 39, log: true, channel: 1, format: ohms },
      { label: "Capacitance", from: 10e-9, to: 1e-6, value: 100e-9, log: true, channel: 2, format: farads },
    ],
    deck: (r, c) => `A pulse makes a resonant circuit ring
V1 in  0   pulse(0 5 100u 1u 1u 1m 2.5m)
R1 in  a   ${spice(r)}
L1 a   out 10m
C1 out 0   ${spice(c)}
.tran 2u 2m 0 2u
.print tran v(in) v(out)
.end
`,
    picture: (result) => ({
      x: { from: 0, to: 2e-3, unit: "s" },
      y: { from: -6, to: 10, unit: "V" },
      unlabelled: true,
      traces: [
        trace(table(result, "tran"), "v(in)", 1, { axis: { from: -6, to: 10, unit: "V" } }),
        trace(table(result, "tran"), "v(out)", 2, { axis: { from: -6, to: 10, unit: "V" } }),
      ],
    }),
  },
  {
    id: "clipping",
    title: "Clipping",
    knobs: [
      { label: "Drive", from: 0.2, to: 8, value: 4, log: true, channel: 1, format: volts },
      { label: "Capacitance", from: 1e-9, to: 220e-9, value: 10e-9, log: true, channel: 2, format: farads },
    ],
    deck: (drive, c) => `Three diodes clip a sine
V1 in  0   sin(0 ${spice(drive)} 1k)
R1 in  out 2.2k
C1 out 0   ${spice(c)}
D1 out 0   small
D2 0   mid small
D3 mid out small
.model small d(is=4n n=1.8 rs=2 cjo=4p tt=10n)
.tran 5u 2m 0 5u
.print tran v(in) v(out)
.end
`,
    picture: (result) => ({
      x: { from: 0, to: 2e-3, unit: "s" },
      y: { from: -8, to: 8, unit: "V" },
      unlabelled: true,
      traces: [
        trace(table(result, "tran"), "v(in)", 1, { axis: { from: -8, to: 8, unit: "V" } }),
        trace(table(result, "tran"), "v(out)", 2, { axis: { from: -2, to: 2, unit: "V" } }),
      ],
    }),
  },
  {
    id: "astable",
    title: "Oscillating",
    knobs: [
      { label: "Resistance", from: 20e3, to: 100e3, value: 47e3, log: true, channel: 1, format: ohms },
      { label: "Capacitance", from: 4.7e-9, to: 22e-9, value: 10e-9, log: true, channel: 2, format: farads },
    ],
    deck: (r, c) => `Two transistors switch each other
Vcc vcc 0  5
R1  vcc c1 1k
R2  vcc c2 1k
R3  vcc b1 ${spice(r)}
R4  vcc b2 ${spice(r)}
C1  c1  b2 ${spice(c)}
C2  c2  b1 ${spice(c)}
Q1  c1  b1 0 small
Q2  c2  b2 0 small
.model small npn(is=1e-15 bf=200 vaf=80 ikf=0.1 cje=8p
+  cjc=4p tf=0.4n tr=50n rb=20 re=0.2 rc=1)
* A short current starts the oscillation.
I1  0   b1 pulse(0 0.5m 10u 1u 1u 50u 1)
.tran 4u 4m 1m 4u
.print tran v(c1) v(b2)
.end
`,
    picture: (result) => ({
      x: { from: 1e-3, to: 4e-3, unit: "s" },
      y: { from: -8, to: 8, unit: "V" },
      unlabelled: true,
      traces: [
        trace(table(result, "tran"), "v(c1)", 1, { axis: { from: -9, to: 7, unit: "V" } }),
        trace(table(result, "tran"), "v(b2)", 2, { axis: { from: -5, to: 11, unit: "V" } }),
      ],
    }),
  },
];
