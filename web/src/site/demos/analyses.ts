/** One transistor stage, and the ten analyses that it can be asked for. */

import type { AnalysisName, SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import type { Axis } from "../controls/axis";
import type { Picture, Reading } from "../controls/tube";
import { table, trace } from "./read";

export interface Analysis {
  id: AnalysisName;
  title: string;
  /** The lines that ask for it. */
  statements: string[];
  explanation: string;
  show: (result: SimulationResult) => Picture | { caption: string; readings: Reading[] };
}

export const stage = (statements: string[]) => `One transistor stage between two 50 ohm ports
Vcc  vcc 0   12
Vin  in  0   dc 0 ac 1 sin(0 10m 1meg)
+            distof1 10m portnum 1 z0 50
Cin  in  b   100n
R1   vcc b   47k
R2   b   0   10k
Q1   c   b   e   small
Rc   vcc c   1k
Re   e   0   470
Ce   e   0   1u
Co   c   out 100n
Vout out 0   dc 0 portnum 2 z0 50
.model small npn(is=10f bf=200 vaf=100
+                cje=10p cjc=4p tf=400p)
${statements.join("\n")}
.end
`;

const decades = (from: number, to: number): Axis => ({ from, to, unit: "Hz", log: true });
const linear = (from: number, to: number, unit: string): Axis => ({ from, to, unit });
const decibels = (from: number, to: number): Axis => ({
  ...linear(from, to, "dB"),
  format: (value) => `${value} dB`,
});

/** The values of a table with a single row. */
function row(result: SimulationResult, name: string): Reading[] {
  const waves = table(result, name)?.waves ?? [];
  return waves.map((wave) => {
    const [real = NaN, imaginary] = [wave.real[0], wave.imaginary?.[0]];
    if (!imaginary) return [wave.name, engineering(real, wave.unit)];
    return [wave.name, `${engineering(real)} ${imaginary < 0 ? "−" : "+"} j ${engineering(Math.abs(imaginary))}`];
  });
}

export const ANALYSES: Analysis[] = [
  {
    id: "tran",
    title: ".tran",
    statements: [".tran 10n 4u 0 10n", ".print tran v(in) v(out)"],
    explanation: "Waveforms over time. The simulator chooses its own time steps, up to a limit that you give.",
    show: (result) => ({
      x: linear(0, 4e-6, "s"),
      y: linear(-0.08, 0.08, "V"),
      unlabelled: true,
      traces: [
        trace(table(result, "tran"), "v(in)", 1, { axis: linear(-0.04, 0.04, "V") }),
        trace(table(result, "tran"), "v(out)", 2, { axis: linear(-0.08, 0.08, "V") }),
      ],
    }),
  },
  {
    id: "op",
    title: ".op",
    statements: [".op", ".print op v(vcc) v(b) v(e) v(c) i(vcc)"],
    explanation:
      "The operating point: every voltage and current at rest. When Newton’s method fails, gmin stepping, source stepping and a pseudo-transient take over by themselves.",
    show: (result) => ({ caption: "Operating point at 27 °C", readings: row(result, "op") }),
  },
  {
    id: "dc",
    title: ".dc",
    statements: [".dc temp -40 125 1", ".print dc v(c) v(b) v(e)"],
    explanation:
      "Operating points over a source, a resistor or, as here, the temperature. A second sweep can run around the first.",
    show: (result) => ({
      x: { ...linear(-40, 125, "°C"), format: (value) => `${Math.round(value)} °C` },
      y: linear(0, 12, "V"),
      traces: (["v(c)", "v(b)", "v(e)"] as const).map((name, index) =>
        trace(table(result, "dc"), name, ([2, 1, 3] as const)[index] ?? 1),
      ),
    }),
  },
  {
    id: "ac",
    title: ".ac",
    statements: [".ac dec 20 1k 1g", ".print ac v(out) v(b)"],
    explanation: "Small-signal response over frequency, linearised at the operating point.",
    show: (result) => ({
      x: decades(1e3, 1e9),
      y: decibels(-40, 40),
      traces: [
        trace(table(result, "ac"), "v(out)", 2, { part: "decibels", label: "vdb(out)" }),
        trace(table(result, "ac"), "v(b)", 1, { part: "decibels", label: "vdb(b)" }),
      ],
    }),
  },
  {
    id: "noise",
    title: ".noise",
    statements: [".noise v(out) Vin dec 20 1k 1g", ".print noise onoise_spectrum inoise_spectrum"],
    explanation:
      "Noise density at the output, and referred to the input. A second table has the totals over the sweep.",
    show: (result) => ({
      x: decades(1e3, 1e9),
      y: { ...linear(0, 8e-9, ""), format: (value) => `${(value * 1e9).toFixed(0)} nV/√Hz` },
      traces: [
        trace(table(result, "noise"), "onoise_spectrum", 2, { label: "output" }),
        trace(table(result, "noise"), "inoise_spectrum", 1, { label: "referred to the input" }),
      ],
    }),
  },
  {
    id: "tf",
    title: ".tf",
    statements: [".tf v(c) Vcc"],
    explanation: "DC gain from a source to an output, here from the supply, with input and output resistance.",
    show: (result) => ({ caption: "From Vcc to v(c)", readings: row(result, "tf") }),
  },
  {
    id: "sens",
    title: ".sens",
    statements: [".sens v(c)"],
    explanation:
      "How much the output changes per unit of every value, down to the parameters of the transistor model. Also over frequency.",
    show: (result) => ({
      caption: "Change of v(c) per unit",
      readings: row(result, "sens").filter(([name]) => !/^v|^q1_|:(cj|tf|vaf|is)/.test(name)).slice(0, 7),
    }),
  },
  {
    id: "pz",
    title: ".pz",
    statements: [".pz in 0 out 0 vol pz"],
    explanation: "Poles and zeros of the transfer from one pair of nodes to another, in radians per second.",
    show: (result) => ({ caption: "Radians per second", readings: row(result, "pz") }),
  },
  {
    id: "sp",
    title: ".sp",
    statements: [".sp dec 20 10k 1g", ".print sp s_2_1 s_1_1 s_2_2"],
    explanation: "S, Y and Z parameters between ports, with noise figure on request. The command line writes them as Touchstone files.",
    show: (result) => ({
      x: decades(1e4, 1e9),
      y: decibels(-40, 40),
      traces: (["s_2_1", "s_1_1", "s_2_2"] as const).map((name, index) =>
        trace(table(result, "sp"), name, ([2, 1, 4] as const)[index] ?? 1, { part: "decibels" }),
      ),
    }),
  },
  {
    id: "disto",
    title: ".disto",
    statements: [".disto dec 10 10k 100meg", ".print disto v(out)"],
    explanation: "Weak distortion of small signals from the curvature of the circuit: harmonics of one tone, or the products of two.",
    show: (result) => ({
      x: decades(1e4, 1e8),
      y: { ...linear(-140, -40, "dB"), format: (value) => `${value} dBV` },
      traces: [
        trace(table(result, "disto2"), "v(out)", 1, { part: "decibels", label: "second harmonic" }),
        trace(table(result, "disto3"), "v(out)", 3, { part: "decibels", label: "third harmonic" }),
      ],
    }),
  },
];
