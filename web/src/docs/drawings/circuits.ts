/**
 * The circuits of the tutorial. `npm run drawings` writes them to `docs/tutorial`.
 * A test compares each with the netlist that follows it in the text.
 */

import { DOWN, draw, ground, label, part, UP } from "../../schematic/examples/draw";
import type { Block, Drawing } from "./drawing";

type Part = Parameters<typeof draw>[4][number];

function drawing(
  file: string,
  parts: Part[],
  lines: number[][],
  { blocks = [], captions = {} }: { blocks?: Block[]; captions?: Record<string, string> } = {},
): Drawing {
  return { file, document: draw(file, file, "", [], parts, lines).document, blocks, captions };
}

/** A waveform as the netlist has it. */
const custom = (text: string) => ({ wave: "custom", custom: text });
const LEFT = { rotation: 180 } as const;

const divider = drawing(
  "divider",
  [
    part("voltage-source", "V1", 0, 0, { value: "9" }),
    part("resistor", "R1", 4, 0, { value: "2k" }),
    part("resistor", "R2", 12, 0, { value: "1k" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 12, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 12, 0],
    [0, 4, 12, 4],
  ],
);

const bridge = drawing(
  "bridge",
  [
    part("voltage-source", "Vbat", 0, 3, { value: "5" }),
    part("resistor", "R1", 7, 0, { value: "1k" }, DOWN),
    part("resistor", "R2", 7, 6, { value: "2.2k" }, DOWN),
    part("resistor", "R3", 23, 0, { value: "1k" }, DOWN),
    part("resistor", "R4", 23, 6, { value: "3.3kohm" }, DOWN),
    part("voltage-source", "Vsense", 12, 5, { value: "0" }, { rotation: 0 }),
    part("resistor", "R5", 18, 5, { value: "470" }),
    ground(0, 10),
    label("top", 0, 0, 270),
    label("left", 7, 5, 180),
    label("x", 17, 5, 270),
    label("right", 23, 5),
  ],
  [
    [0, 3, 0, 0, 23, 0],
    [0, 7, 0, 10, 23, 10],
    [7, 4, 7, 5, 7, 6],
    [23, 4, 23, 5, 23, 6],
    [7, 5, 12, 5],
    [16, 5, 18, 5],
    [22, 5, 23, 5],
  ],
  { captions: { R4: "3.3 kΩ" } },
);

const sources = drawing(
  "sources",
  [
    part("voltage-source", "V1", 0, 0, custom("pulse(0 5 1m 0.1m 0.1m 2m 5m)")),
    part("resistor", "R1", 6, 0, { value: "1k" }, DOWN),
    part("voltage-source", "V2", 14, 0, custom("sin(1 2 500)")),
    part("resistor", "R2", 20, 0, { value: "1k" }, DOWN),
    ground(0, 4),
    ground(14, 4),
    label("step", 6, 0, 270),
    label("wave", 20, 0, 270),
  ],
  [
    [0, 0, 6, 0],
    [0, 4, 6, 4],
    [14, 0, 20, 0],
    [14, 4, 20, 4],
  ],
  { captions: { V1: "pulse", V2: "sine" } },
);

const charging = drawing(
  "charging",
  [
    part("voltage-source", "V1", 0, 0, custom("pulse(0 5 0 1u 1u 5m 10m)")),
    part("resistor", "R1", 4, 0, { value: "1k" }),
    part("capacitor", "C1", 12, 0, { value: "1u" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 12, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 12, 0],
    [0, 4, 12, 4],
  ],
  { captions: { V1: "0 / 5 V" } },
);

const ringing = drawing(
  "ringing",
  [
    part("voltage-source", "V1", 0, 0, custom("pulse(0 1 0 10n 10n 1 2)")),
    part("resistor", "R1", 4, 0, { value: "20" }),
    part("inductor", "L1", 10, 0, { value: "1m" }),
    part("capacitor", "C1", 17, 0, { value: "100n" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("a", 9, 0, 270),
    label("out", 17, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 10, 0],
    [14, 0, 17, 0],
    [0, 4, 17, 4],
  ],
  { captions: { V1: "0 / 1 V" } },
);

const lowPass = drawing(
  "low-pass",
  [
    part("voltage-source", "V1", 0, 0, { value: "0", ac: "1" }),
    part("resistor", "R1", 4, 0, { value: "1k" }),
    part("capacitor", "C1", 12, 0, { value: "100n" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 12, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 12, 0],
    [0, 4, 12, 4],
  ],
  { captions: { V1: "1 V AC" } },
);

const diode = drawing(
  "diode",
  [
    part("voltage-source", "V1", 0, 0, { value: "5" }),
    part("resistor", "R1", 4, 0, { value: "1k" }),
    part("diode", "D1", 12, 0, {}, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("a", 12, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 12, 0],
    [0, 4, 12, 4],
  ],
);

const MAINS = custom("sin(0 10 50)");

const halfWave = drawing(
  "half-wave",
  [
    part("voltage-source", "V1", 0, 0, MAINS),
    part("diode", "D1", 4, 0),
    part("capacitor", "C1", 11, 0, { value: "1000u" }, DOWN),
    part("resistor", "R1", 18, 0, { value: "100" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 18, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 18, 0],
    [0, 4, 18, 4],
  ],
  { captions: { V1: "10 V, 50 Hz" } },
);

const fullWave = drawing(
  "full-wave",
  [
    part("voltage-source", "V1", 0, 0, MAINS),
    part("diode", "D1", 7, 0, {}, UP),
    part("diode", "D2", 12, 0, {}, UP),
    part("diode", "D3", 7, 8, {}, UP),
    part("diode", "D4", 12, 8, {}, UP),
    part("capacitor", "C1", 17, 0, { value: "1000u" }, DOWN),
    part("resistor", "R1", 25, 0, { value: "100" }, DOWN),
    ground(17, 8),
    label("a", 0, 0, 270),
    label("b", 0, 4, 90),
    label("out", 25, -4),
  ],
  [
    [0, 0, 7, 0, 7, 4],
    [0, 4, 4, 4, 4, 2, 12, 2],
    [12, 0, 12, 4],
    [7, -4, 25, -4, 25, 0],
    [7, 8, 25, 8, 25, 4],
    [17, -4, 17, 0],
    [17, 4, 17, 8],
  ],
  { captions: { V1: "10 V, 50 Hz" } },
);

const amplifier = drawing(
  "amplifier",
  [
    part("voltage-source", "V1", 0, 10, custom("dc 0 ac 1 sin(0 10m 1k)")),
    part("capacitor", "C1", 3, 10, { value: "10u" }),
    part("resistor", "R1", 10, 3, { value: "47k" }, DOWN),
    part("resistor", "R2", 10, 13, { value: "10k" }, DOWN),
    part("npn", "Q1", 13, 10),
    part("resistor", "RC", 16, 3, { value: "4.7k" }, DOWN),
    part("resistor", "RE", 16, 13, { value: "1k" }, DOWN),
    part("capacitor", "CE", 21, 13, { value: "100u" }, DOWN),
    part("voltage-source", "VCC", 27, 7, { value: "12" }),
    ground(16, 18),
    label("in", 0, 10, 270),
    label("b", 8, 10, 270),
    label("c", 16, 8),
    label("e", 21, 13, 270),
    label("vcc", 27, 1, 270),
  ],
  [
    [0, 10, 3, 10],
    [7, 10, 10, 10, 13, 10],
    [10, 7, 10, 13],
    [10, 3, 10, 1, 27, 1, 27, 7],
    [16, 1, 16, 3],
    [16, 7, 16, 8],
    [16, 12, 16, 13, 21, 13],
    [0, 14, 0, 18, 27, 18, 27, 11],
    [10, 17, 10, 18],
    [16, 17, 16, 18],
    [21, 17, 21, 18],
  ],
  { captions: { V1: "10 mV, 1 kHz" } },
);

const inverter = drawing(
  "inverter",
  [
    part("voltage-source", "V1", 0, 9, custom("pulse(0 3.3 1n 0.1n 0.1n 5n 10n)")),
    part("pmos", "M2", 8, 4),
    part("nmos", "M1", 8, 12),
    part("capacitor", "CL", 17, 9, { value: "50f" }, DOWN),
    part("voltage-source", "VDD", 24, 6, { value: "3.3" }),
    ground(11, 16),
    label("in", 0, 8, 270),
    label("out", 17, 8),
    label("vdd", 24, 0, 270),
  ],
  [
    [0, 9, 0, 8, 6, 8],
    [8, 4, 6, 4, 6, 12, 8, 12],
    [11, 6, 11, 10],
    [11, 8, 17, 8, 17, 9],
    [11, 2, 11, 0, 24, 0, 24, 6],
    [0, 13, 0, 16, 24, 16, 24, 10],
    [11, 14, 11, 16],
    [17, 13, 17, 16],
  ],
  { captions: { V1: "0 / 3.3 V" } },
);

const feedback = drawing(
  "feedback",
  [
    part("voltage-source", "V1", 0, 2, { value: "0.1", ac: "1" }),
    part("opamp", "X1", 9, 0),
    part("resistor", "R1", 6, -5, { value: "1k" }, LEFT),
    part("resistor", "R2", 14, -5, { value: "9k" }, LEFT),
    ground(0, 6),
    ground(2, -5),
    label("in", 0, 2, 180),
    label("fb", 7, -5, 270),
    label("out", 17, 1),
  ],
  [
    [0, 2, 9, 2],
    [9, 0, 7, 0, 7, -5],
    [6, -5, 10, -5],
    [14, -5, 17, -5, 17, 1, 14, 1],
  ],
);

const load = drawing(
  "load",
  [
    part("voltage-source", "V1", 0, 0, { value: "10" }),
    part("resistor", "R1", 4, 0, { value: "50" }),
    part("resistor", "R2", 12, 0, { value: "{load}" }, DOWN),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 12, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 12, 0],
    [0, 4, 12, 4],
  ],
);

const clipper = drawing(
  "clipper",
  [
    part("voltage-source", "V1", 0, 0, custom("sin(0 1 1k)")),
    part("resistor", "R1", 4, 0, { value: "1k" }),
    part("diode", "D1", 11, 0, {}, DOWN),
    part("diode", "D2", 16, 4, {}, UP),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 16, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 16, 0],
    [0, 4, 16, 4],
  ],
  { captions: { V1: "1 V, 1 kHz" } },
);

const floating = drawing(
  "floating",
  [
    part("current-source", "I1", 0, 4, { value: "1m" }, UP),
    part("capacitor", "C1", 7, 0, { value: "1n" }, DOWN),
    ground(0, 4),
    label("a", 7, 0, 270),
  ],
  [
    [0, 0, 7, 0],
    [0, 4, 7, 4],
  ],
);

const zener = drawing(
  "zener",
  [
    part("voltage-source", "V1", 0, 0, custom("SINE(0 5 1k)")),
    part("resistor", "R1", 4, 0, { value: "4k7" }),
    part("capacitor", "C1", 11, 0, { value: "10n" }, DOWN),
    part("zener", "D1", 17, 4, {}, UP),
    ground(0, 4),
    label("in", 0, 0, 270),
    label("out", 17, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 17, 0],
    [0, 4, 17, 4],
  ],
  { captions: { V1: "5 V, 1 kHz", R1: "4.7 kΩ", D1: "4.7 V" } },
);

const cable = drawing(
  "cable",
  [
    part("voltage-source", "V1", 0, 0, custom("pulse(0 5 1n 0.1n 0.1n 100n 200n)")),
    part("resistor", "R1", 4, 0, { value: "10" }),
    part("resistor", "R2", 23, 0, { value: "1meg" }, DOWN),
    ground(0, 4),
    ground(23, 4),
    label("in", 0, 0, 270),
    label("a", 9, 0, 270),
    label("b", 23, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 11, 0],
    [19, 0, 23, 0],
    [0, 4, 11, 4],
    [19, 4, 23, 4],
  ],
  {
    captions: { V1: "0 / 5 V" },
    blocks: [
      {
        ...{ name: "T1", text: "50 Ω, 5 ns", box: { left: 11, top: -0.8, right: 19, bottom: 4.8 } },
        pins: [
          [11, 0],
          [11, 4],
          [19, 0],
          [19, 4],
        ],
      },
    ],
  },
);

const board = drawing(
  "board",
  [
    part("voltage-source", "V1", -2, 0, custom("pulse(0 1 1n 0.1n 0.1n 15n 30n)")),
    ground(-2, 4),
    label("in", -2, 0, 270),
    label("vdd", 7, -4, 270),
    ground(7, 4),
    label("pin", 12, 0, 270),
    ground(14, 3),
    ground(20, 3),
    label("rx", 22, 0, 270),
    label("vdd", 27, -4, 270),
    ground(27, 4),
    label("level", 33, 0),
  ],
  [
    [-2, 0, 4, 0],
    [7, -4, 7, -3],
    [7, 3, 7, 4],
    [10, 0, 14, 0],
    [20, 0, 24, 0],
    [27, -4, 27, -3],
    [27, 3, 27, 4],
    [30, 0, 33, 0],
  ],
  {
    captions: { V1: "0 / 1" },
    blocks: [
      {
        ...{ name: "B1", text: "driver", box: { left: 4, top: -3, right: 10, bottom: 3 } },
        pins: [
          [7, -3],
          [7, 3],
          [10, 0],
          [4, 0],
        ],
      },
      {
        ...{ name: "T1", text: "50 Ω, 1 ns", box: { left: 14, top: -0.8, right: 20, bottom: 3 } },
        pins: [
          [14, 0],
          [14, 3],
          [20, 0],
          [20, 3],
        ],
      },
      {
        ...{ name: "B2", text: "receiver", box: { left: 24, top: -3, right: 30, bottom: 3 } },
        pins: [
          [27, -3],
          [27, 3],
          [24, 0],
          [30, 0],
        ],
      },
    ],
  },
);

const flipFlop = (name: string, x: number): Block => ({
  ...{ name, text: "flip-flop", box: { left: x, top: -2, right: x + 7, bottom: 5 } },
  pins: [
    [x, -1, "D"],
    [x, 4, "clk"],
    [x + 7, -1, "Q"],
    [x + 7, 4, "not Q"],
  ],
});

const counter = drawing(
  "counter",
  [
    part("voltage-source", "V1", 0, 6, custom("pulse(0 5 1u 10n 10n 1u 2u)")),
    ground(0, 10),
    label("clk", 0, 4, 270),
    label("q0", 16, -1),
    label("q1", 28, -1),
  ],
  [
    [0, 6, 0, 4, 2, 4],
    [7, 4, 9, 4],
    [16, 4, 19, 4, 19, -4, 8, -4, 8, -1, 9, -1],
    [19, 4, 21, 4],
    [28, 4, 31, 4, 31, -4, 20, -4, 20, -1, 21, -1],
  ],
  {
    captions: { V1: "0 / 5 V" },
    blocks: [
      {
        ...{ name: "A1", text: "to logic", box: { left: 2, top: 2.4, right: 7, bottom: 5.6 } },
        pins: [
          [2, 4],
          [7, 4],
        ],
      },
      flipFlop("A2", 9),
      flipFlop("A3", 21),
    ],
  },
);

const matching = drawing(
  "matching",
  [
    part("voltage-source", "V1", 0, 0, custom("portnum 1 z0 50")),
    part("inductor", "L1", 4, 0, { value: "13.78n" }),
    part("capacitor", "C1", 11, 0, { value: "1.378p" }, DOWN),
    part("resistor", "R1", 17, 0, { value: "200" }, DOWN),
    ground(0, 4),
    label("p1", 0, 0, 270),
    label("a", 11, 0, 270),
  ],
  [
    [0, 0, 4, 0],
    [8, 0, 17, 0],
    [0, 4, 17, 4],
  ],
  { captions: { V1: "port, 50 Ω" } },
);

const timer = drawing(
  "timer",
  [
    part("voltage-source", "Vcc", 0, 6, custom("pwl(0 0 1u 5)")),
    part("resistor", "Ra", 9, 0, { value: "10k" }, DOWN),
    part("resistor", "Rb", 9, 7, { value: "10k" }, DOWN),
    part("capacitor", "Ctime", 9, 12, { value: "100n" }, DOWN),
    part("capacitor", "Ccont", 31, 10, { value: "10n" }, DOWN),
    ground(0, 16),
    label("vcc", 0, 0, 270),
    label("disch", 9, 6, 180),
    label("cap", 9, 12, 180),
    label("cont", 31, 10, 0),
    label("out", 29, 8, 0),
  ],
  [
    [0, 6, 0, 0, 31, 0, 31, 6, 25, 6],
    [31, 4, 25, 4],
    [9, 4, 9, 7],
    [9, 6, 15, 6],
    [9, 11, 9, 12, 15, 12],
    [15, 9, 13, 9, 13, 12],
    [25, 8, 29, 8],
    [25, 10, 31, 10],
    [25, 12, 29, 12, 29, 16],
    [0, 10, 0, 16, 31, 16, 31, 14],
  ],
  {
    captions: { Vcc: "5 V" },
    blocks: [
      {
        ...{ name: "N1", text: "timer 555", box: { left: 15, top: 2, right: 25, bottom: 14 } },
        pins: [
          [25, 12, "gnd"],
          [15, 12, "trig"],
          [25, 8, "out"],
          [25, 6, "rst"],
          [25, 10, "cont"],
          [15, 9, "thrs"],
          [15, 6, "disch"],
          [25, 4, "vcc"],
        ],
      },
    ],
  },
);

const gainOfTwo = drawing(
  "gain-of-two",
  [
    part("voltage-source", "Vin", 0, 3, custom("pulse(0 5 10u 100n 100n 60u 1m)")),
    part("resistor", "Rf", 12, 11, { value: "10k" }, LEFT),
    part("resistor", "Rg", 4, 12, { value: "10k" }, DOWN),
    part("resistor", "Rl", 23, 6, { value: "10k" }, DOWN),
    part("voltage-source", "Vcc", 31, 1, { value: "15" }),
    part("voltage-source", "Vee", 37, 1, { value: "-15" }),
    ...[ground(0, 7), ground(4, 16), ground(23, 10), ground(31, 5), ground(37, 5)],
    label("in", 0, 3, 270),
    label("inm", 4, 11, 180),
    label("out", 23, 4, 0),
    ...[label("vcc", 15, 1, 0), label("vee", 15, 7, 0), label("vcc", 31, 1, 270), label("vee", 37, 1, 270)],
  ],
  [
    [0, 3, 6, 3],
    [6, 6, 4, 6, 4, 12],
    [4, 11, 8, 11],
    [12, 11, 20, 11, 20, 4],
    [14, 4, 23, 4, 23, 6],
    [14, 1, 15, 1],
    [14, 7, 15, 7],
  ],
  {
    captions: { Vin: "0 / 5 V" },
    blocks: [
      {
        ...{ name: "N1", text: "741", box: { left: 6, top: -0.5, right: 14, bottom: 8.5 } },
        pins: [
          [6, 3, "+"],
          [6, 6, "−"],
          [14, 4, "out"],
          [14, 1, "vcc"],
          [14, 7, "vee"],
        ],
      },
    ],
  },
);

const regulator = drawing(
  "regulator",
  [
    part("voltage-source", "V1", 0, 8, { value: "12" }),
    part("resistor", "R3", 7, 1, { value: "1k" }, DOWN),
    part("nmos", "M1", 11, 6),
    part("resistor", "R1", 19, 8, { value: "3.3k" }, DOWN),
    part("resistor", "R2", 19, 13, { value: "10k" }, DOWN),
    part("capacitor", "C1", 25, 8, { value: "47u" }, DOWN),
    part("resistor", "R4", 25, 13, { value: "0.2" }, DOWN),
    part("resistor", "RL", 31, 10, { value: "11" }, DOWN),
    part("current-source", "I1", 37, 10, custom("pulse( 0 0.2 1m 1u 1u 1m 10m )")),
    ground(7, 17),
    label("/in", 0, 0, 270),
    label("/gate", 7, 6, 180),
    label("/ref", 15, 12.5, 270),
    label("/out", 37, 8, 0),
  ],
  [
    [0, 8, 0, 0, 14, 0, 14, 4],
    [7, 0, 7, 1],
    [7, 5, 7, 10],
    [7, 6, 11, 6],
    [14, 8, 37, 8, 37, 10],
    [31, 8, 31, 10],
    [10, 12.5, 19, 12.5],
    [19, 12, 19, 13],
    [25, 12, 25, 13],
    [0, 12, 0, 17, 37, 17, 37, 14],
    [7, 15, 7, 17],
    [19, 17, 25, 17],
    [31, 14, 31, 17],
  ],
  {
    captions: { V1: "12 V", I1: "0 / 0.2 A" },
    blocks: [
      {
        ...{ name: "XU1", text: "VR25", box: { left: 4, top: 10, right: 10, bottom: 15 } },
        pins: [
          [7, 10],
          [7, 15],
          [10, 12.5],
        ],
      },
    ],
  },
);

export const DRAWINGS: Drawing[] = [
  ...[divider, bridge, sources, charging, ringing, lowPass, diode, halfWave, fullWave, amplifier, inverter],
  ...[feedback, load, clipper, floating, zener, cable, board, counter, matching, timer, gainOfTwo, regulator],
];
