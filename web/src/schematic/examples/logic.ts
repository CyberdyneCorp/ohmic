/** Circuits with gates and with Verilog, beside analog parts. */

import { DOWN, draw, ground, label, part, UP, voltage } from "./draw";

const clock = (period: string, width: string) => ({ wave: "pulse", delay: width, rise: "1n", fall: "1n", width, period });

const lights = [3, 2, 1, 0];

const counter = draw(
  "led-counter",
  "Counter with LEDs",
  "Four lines of Verilog count the clock, and the LEDs show the number in binary.",
  [".tran 5m 8"],
  [
    part("voltage-source", "V1", 0, 0, clock("500m", "250m")),
    part("module", "N1", 7, 0),
    ground(0, 4),
    label("q", 19, 0),
    voltage(17, 0),
    ...lights.flatMap((bit, index) => {
      const x = 2 + 7 * index;
      return [
        label(`q${bit}`, x, 9, 270),
        part("resistor", `R${bit}`, x, 9, { value: "330" }, DOWN),
        part("led", `D${bit}`, x, 13, {}, DOWN),
        ground(x, 17),
      ];
    }),
  ],
  [
    [0, 0, 7, 0],
    [15, 0, 19, 0],
  ],
);

const converter = draw(
  "r-2r-converter",
  "Digital-to-analog converter",
  "A counter drives a ladder of resistors, which adds its bits up to a staircase.",
  [".tran 1u 1m", ".meas tran highest max v(out)"],
  [
    part("voltage-source", "V1", 0, 0, clock("20u", "10u")),
    part("module", "N1", 7, 0),
    ground(0, 4),
    label("q", 19, 0),
    voltage(17, 0),
    ground(2, 7),
    part("resistor", "R1", 2, 7, { value: "20k" }),
    ...[0, 1, 2, 3].flatMap((bit) => {
      const x = 7 + 6 * bit;
      return [
        part("resistor", `R${bit + 2}`, x, 11, { value: "20k" }, UP),
        label(`q${bit}`, x, 11, 90),
        ...(bit < 3 ? [part("resistor", `R${bit + 6}`, x + 1, 7, { value: "10k" })] : []),
      ];
    }),
    part("capacitor", "C1", 29, 7, { value: "100p" }, DOWN),
    ground(29, 11),
    label("out", 32, 7),
    voltage(30, 7),
  ],
  [
    [0, 0, 7, 0],
    [15, 0, 19, 0],
    [6, 7, 8, 7],
    [12, 7, 14, 7],
    [18, 7, 20, 7],
    [24, 7, 32, 7],
  ],
);

const ring = draw(
  "ring-oscillator",
  "Oscillator with gates",
  "Three gates in a ring cannot come to rest once V1 lets them go. R1 and C1 set the pace.",
  [".tran 2n 5u", ".meas tran period trig v(out) val=0.5 rise=3 targ v(out) val=0.5 rise=4"],
  [
    part("voltage-source", "V1", 0, 0, {
      ...{ wave: "pulse", delay: "1u", rise: "1n", fall: "1n", width: "10u", period: "20u" },
    }),
    part("nand", "N1", 6, 0),
    part("inverter", "N2", 13, 1),
    part("inverter", "N3", 19, 1),
    part("resistor", "R1", 25, 1, { value: "1k" }),
    part("capacitor", "C1", 29, 1, { value: "220p" }, DOWN),
    part("buffer", "N4", 34, 1),
    ground(0, 4),
    ground(29, 5),
    label("start", 0, 0, 270),
    label("drive", 24, 1, 270),
    label("ramp", 18, 8, 90),
    label("out", 41, 1),
    voltage(30, 1),
    voltage(39, 1),
  ],
  [
    [0, 0, 6, 0],
    [11, 1, 13, 1],
    [17, 1, 19, 1],
    [23, 1, 25, 1],
    [29, 1, 34, 1],
    [32, 1, 32, 8, 4, 8, 4, 2, 6, 2],
    [38, 1, 41, 1],
  ],
);

const gates = draw(
  "gates",
  "Four gates compared",
  "A flip-flop halves the clock, so that both together go through every pair of inputs.",
  [".tran 5u 8m"],
  [
    part("voltage-source", "V1", -4, 0, clock("1m", "500u")),
    part("flipflop", "N1", 6, -2),
    part("and", "N2", 22, 0),
    part("or", "N3", 22, 6),
    part("xor", "N4", 22, 12),
    part("nor", "N5", 22, 18),
    ground(-4, 4),
    label("a", -4, 0, 270),
    label("b", 20, -2, 270),
    voltage(-3, 0),
    voltage(15, -2),
    ...["and", "or", "xor", "nor"].flatMap((name, index) => [
      label(name, 30, 1 + 6 * index),
      voltage(28, 1 + 6 * index),
    ]),
  ],
  [
    [-4, 0, 6, 0],
    [3, 0, 3, 6, 22, 6],
    [18, 0, 18, 18],
    [11, -2, 20, -2, 20, 20],
    [11, 0, 13, 0, 13, -5, 5, -5, 5, -2, 6, -2],
    ...[0, 6, 12, 18].flatMap((y) => [
      [18, y, 22, y],
      [20, y + 2, 22, y + 2],
      [27, y + 1, 30, y + 1],
    ]),
  ],
);

export const LOGIC_EXAMPLES = [counter, converter, ring, gates];
