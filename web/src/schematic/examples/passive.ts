/** Filters, supplies and other circuits without amplifiers. */

import { current, DOWN, draw, ground, label, part, UP, voltage } from "./draw";

const lowPass = draw(
  "rc-low-pass",
  "RC low-pass filter",
  "A square wave charges a capacitor; the output rises to 63 % in one time constant.",
  [".op", ".tran 10u 8m", ".ac dec 50 1 1meg", ".meas tran t63 when v(out)=3.16 rise=1"],
  [
    part("voltage-source", "V1", 0, 0, {
      wave: "pulse",
      high: "5",
      width: "2m",
      period: "4m",
      ac: "1",
    }),
    part("resistor", "R1", 6, 0, { value: "1k" }),
    part("capacitor", "C1", 16, 0, { value: "470n" }, DOWN),
    label("in", 0, 0, 270),
    label("out", 16, 0),
    ground(0, 4),
    voltage(1, 0),
    voltage(12, 0),
  ],
  [
    [0, 0, 6, 0],
    [10, 0, 16, 0],
    [0, 4, 16, 4],
  ],
);

const resonance = draw(
  "rlc-resonance",
  "Series resonance",
  "The peak of a resonant circuit for three resistors, with .step.",
  [".param r=20", ".step param r list 10 30 100", ".ac dec 200 1k 100k", ".tran 1u 1m"],
  [
    part("voltage-source", "V1", 0, 0, { wave: "pulse", high: "1", width: "500u", ac: "1" }),
    part("resistor", "R1", 3, 0, { value: "{r}" }),
    part("inductor", "L1", 11, 0, { value: "1m" }),
    part("capacitor", "C1", 21, 0, { value: "100n" }, DOWN),
    label("out", 21, 0),
    ground(0, 4),
    voltage(17, 0),
    current(11, 0, "left"),
  ],
  [
    [0, 0, 3, 0],
    [7, 0, 11, 0],
    [15, 0, 21, 0],
    [0, 4, 21, 4],
  ],
);

const rectifier = draw(
  "bridge-rectifier",
  "Bridge rectifier",
  "A transformer, four diodes and a smoothing capacitor turn the mains into 15 V.",
  [".op", ".tran 50u 100m", ".meas tran ripple pp v(out) from=60m to=100m"],
  [
    part("voltage-source", "V1", 0, 0, { wave: "sine", amplitude: "170", frequency: "60" }),
    part("transformer", "K1", 9, 0, { primary: "10", secondary: "100m", coupling: "0.999" }),
    part("diode", "D1", 18, 0, {}, UP),
    part("diode", "D2", 23, 0, {}, UP),
    part("diode", "D3", 18, 8, {}, UP),
    part("diode", "D4", 23, 8, {}, UP),
    part("capacitor", "C1", 28, 0, { value: "470u" }, DOWN),
    part("resistor", "R1", 34, 0, { value: "220" }, DOWN),
    ground(0, 4),
    ground(28, 8),
    label("mains", 0, 0, 270),
    label("out", 34, -4),
    voltage(30, -4),
    current(18, 0, "left"),
  ],
  [
    [0, 0, 9, 0],
    [0, 4, 9, 4],
    [13, 0, 18, 0, 18, 4],
    [13, 4, 15, 4, 15, 2, 23, 2],
    [23, 0, 23, 4],
    [18, -4, 34, -4, 34, 0],
    [18, 8, 34, 8, 34, 4],
    [28, -4, 28, 0],
    [28, 4, 28, 8],
  ],
);

const zener = draw(
  "zener-regulator",
  "Zener regulator",
  "A Zener diode takes the ripple off a poor supply.",
  [".op", ".tran 20u 30m", ".meas tran before pp v(raw)", ".meas tran after pp v(out)"],
  [
    part("voltage-source", "V1", 0, 0, {
      wave: "sine",
      offset: "12",
      amplitude: "2",
      frequency: "100",
    }),
    part("resistor", "R1", 6, 0, { value: "330" }),
    part("zener", "D1", 20, 4, { bv: "5.1" }, UP),
    part("resistor", "R2", 26, 0, { value: "1k" }, DOWN),
    label("raw", 0, 0, 270),
    label("out", 26, 0),
    ground(0, 4),
    voltage(1, 0),
    voltage(22, 0),
    current(20, 0, "left"),
  ],
  [
    [0, 0, 6, 0],
    [10, 0, 26, 0],
    [0, 4, 26, 4],
  ],
);

const buck = draw(
  "buck-converter",
  "Buck converter",
  "A switch, a diode and a coil turn 12 V into 5 V. Watch the current of the coil.",
  [".tran 100n 1.5m", ".meas tran vavg avg v(out) from=1.2m to=1.5m"],
  [
    part("voltage-source", "V1", 0, 0, { value: "12" }),
    part("switch", "S1", 3, 0),
    part("voltage-source", "V2", 4, 3, {
      wave: "pulse",
      rise: "50n",
      fall: "50n",
      width: "4.6u",
      period: "10u",
    }),
    part("diode", "D1", 13, 6, { is: "100n", n: "1.05", rs: "20m" }, UP),
    part("inductor", "L1", 18, 0, { value: "47u" }),
    part("capacitor", "C1", 25, 2, { value: "47u" }, DOWN),
    part("resistor", "R1", 31, 2, { value: "5" }, DOWN),
    label("vin", 0, 0, 270),
    label("out", 31, 0),
    ground(0, 8),
    ground(6, 2),
    voltage(27, 0),
    current(18, 0, "left"),
  ],
  [
    [0, 0, 3, 0],
    [0, 4, 0, 8, 31, 8, 31, 6],
    [4, 2, 4, 3],
    [4, 7, 4, 8],
    [7, 0, 18, 0],
    [13, 0, 13, 2],
    [13, 6, 13, 8],
    [22, 0, 31, 0, 31, 2],
    [25, 0, 25, 2],
    [25, 6, 25, 8],
  ],
);

export const PASSIVE_EXAMPLES = [lowPass, resonance, rectifier, zener, buck];
