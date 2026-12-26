/** The examples that stand alone: sweep, measurements, mixed signal and ports. */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import { spice } from "../controls/spice";
import { SMITH_RANGE } from "../controls/smith";
import type { Channel, Picture } from "../controls/tube";
import { column, measured, NOTHING, table, trace } from "./read";

export const sweepDeck = `Resonance with five resistors
.param r=20
V1 in  0   ac 1
R1 in  a   {r}
L1 a   out 10m
C1 out 0   100n
.step param r list 20 50 100 200 500
.ac dec 100 1k 25k
.meas ac peak max vdb(out)
.print ac v(out)
.end
`;

export const sweepPicture = (result: SimulationResult): Picture => ({
  x: { from: 1e3, to: 25e3, unit: "Hz", log: true },
  y: { from: -40, to: 40, unit: "dB", format: (value) => `${value} dB` },
  traces: result.points.map(({ label, index }) =>
    trace(table(result, "ac", index), "v(out)", ((index % 6) + 1) as Channel, { part: "decibels", label }),
  ),
});

/** The load of the inverter and the capacitor of the filter, before anyone turns a knob. */
export const LOAD = 40e-15;
export const CENTRE = 63.7e-12;

export const inverterDeck = (load: number) => `CMOS inverter
Vdd vdd 0  1.8
Vin in  0  pulse(0 1.8 100p 50p 50p 400p 1n)
Mp  out in vdd vdd pch w=2.5u l=0.18u
Mn  out in 0   0   nch w=1u   l=0.18u
Cl  out 0  ${spice(load)}
.model nch nmos(level=1 vto=0.45  kp=250u lambda=0.1)
.model pch pmos(level=1 vto=-0.45 kp=100u lambda=0.1)
.tran 1p 1n 0 1p
.meas tran fall trig v(in) val=0.9 rise=1 targ v(out) val=0.9 fall=1
.meas tran rise trig v(in) val=0.9 fall=1 targ v(out) val=0.9 rise=1
.meas tran low  min v(out)
.meas tran mean avg i(vdd)
.print tran v(in) v(out)
.end
`;

/** The input passes 0.9 V in the middle of its two edges. */
const EDGES = { fall: 125e-12, rise: 575e-12 };

export function inverterPicture(result: SimulationResult): Picture {
  const spans = (["fall", "rise"] as const).map((name) => {
    const [from, delay] = [EDGES[name], measured(result, name)];
    return { from, to: from + delay, y: 0.9, text: engineering(delay, "s", 3) };
  });
  return {
    x: { from: 0, to: 1e-9, unit: "s" },
    y: { from: -0.6, to: 2.6, unit: "V", format: (value) => `${value.toFixed(1)} V` },
    traces: [trace(table(result, "tran"), "v(in)", 1), trace(table(result, "tran"), "v(out)", 2)],
    spans: spans.filter(({ to }) => Number.isFinite(to)),
  };
}

export const mixedDeck = `Relaxation oscillator with digital parts
A1 [cap]  [level]  trigger
A2 level  back     inverter
A3 [back] [drive]  output
A4 nq level null null q nq divider
R1 drive cap 1k
C1 cap   0   100p
.model trigger  adc_bridge(in_low=2 in_high=1)
.model inverter d_inverter(rise_delay=1n fall_delay=1n)
.model output   dac_bridge(out_low=0 out_high=3)
.model divider  d_dff(clk_delay=1n)
.ic v(cap)=0
.tran 1n 1u uic
.meas tran period trig v(level) val=0.5 rise=2 targ v(level) val=0.5 rise=3
.print tran v(cap) v(drive) v(level) v(q)
.end
`;

export const mixedPicture = (result: SimulationResult): Picture => {
  const set = table(result, "tran");
  const logic = { from: -0.1, to: 1.1, unit: "" };
  return {
    x: { from: 0, to: 1e-6, unit: "s" },
    y: { from: 0, to: 1, unit: "" },
    unlabelled: true,
    traces: [
      trace(set, "v(cap)", 1, { axis: { from: 0, to: 3, unit: "V" }, band: [0.03, 0.42] }),
      trace(set, "v(drive)", 3, { axis: { from: 0, to: 3, unit: "V" }, band: [0.47, 0.62] }),
      trace(set, "v(level)", 2, { axis: logic, band: [0.66, 0.79] }),
      trace(set, "v(q)", 4, { axis: logic, band: [0.83, 0.96] }),
    ],
  };
};

export const portsDeck = (centre: number) => `Low-pass filter between two 50 ohm ports
.param r=50 wc={2*pi*100meg}
V1 in  0   portnum 1 z0 {r}
L1 in  mid {r/wc}
C1 mid 0   ${spice(centre)}
L2 mid out {r/wc}
V2 out 0   portnum 2 z0 {r}
.sp dec 60 10meg 1g
.meas sp corner find db(s_2_1) at=100meg
.print sp s_2_1 s_1_1
.end
`;

export const portsPicture = (result: SimulationResult): Picture => ({
  x: { from: 1e7, to: 1e9, unit: "Hz", log: true },
  y: { from: -60, to: 20, unit: "dB", format: (value) => `${value} dB` },
  traces: [
    trace(table(result, "sp"), "s_2_1", 2, { part: "decibels" }),
    trace(table(result, "sp"), "s_1_1", 1, { part: "decibels" }),
  ],
});

export function smithPicture(result: SimulationResult): Picture {
  const set = table(result, "sp");
  const axis = { from: -SMITH_RANGE, to: SMITH_RANGE, unit: "" };
  const y = set?.waves.find(({ name }) => name === "s_1_1")?.imaginary ?? NOTHING;
  return { x: axis, y: axis, smith: true, traces: [{ name: "s_1_1", channel: 1, x: column(set, "s_1_1"), y }] };
}
