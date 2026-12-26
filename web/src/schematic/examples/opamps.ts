/** Circuits with an op-amp. */

import { DOWN, draw, ground, label, part, voltage } from "./draw";

const volume = draw(
  "volume-control",
  "Amplifier with volume control",
  "Turn the potentiometer up to 100 % and the output meets the supply limits.",
  [".op", ".tran 2u 4m", ".ac dec 30 10 10meg", ".four 1k v(out)"],
  [
    part("voltage-source", "V1", 0, 0, { wave: "sine", amplitude: "1.5", ac: "1" }),
    part("potentiometer", "RV1", 15, 0, { value: "10k", position: "50" }, DOWN),
    part("opamp", "X1", 20, 0, { vp: "12", vn: "-12" }),
    part("resistor", "R1", 14, -5, { value: "1k" }),
    part("resistor", "R2", 21, -5, { value: "10k" }),
    ground(0, 4),
    ground(15, 4),
    ground(14, -5),
    label("in", 0, 0, 270),
    label("out", 29, 1),
    voltage(1, 0),
    voltage(26, 1),
  ],
  [
    [0, 0, 15, 0],
    [17, 2, 20, 2],
    [18, -5, 21, -5],
    [20, -5, 20, 0],
    [25, -5, 25, 1, 29, 1],
  ],
);

const oscillator = draw(
  "wien-bridge",
  "Wien bridge oscillator",
  "It makes a sine of 1 kHz by itself. The diodes keep its size steady.",
  [".tran 5u 40m uic", ".four 995 v(out)"],
  [
    part("opamp", "X1", 11, 0),
    part("resistor", "R1", 12, 8, { value: "10k" }),
    part("capacitor", "C1", 17, 8, { value: "16n" }),
    part("resistor", "R2", 9, 8, { value: "10k" }, DOWN),
    part("capacitor", "C2", 3, 8, { value: "16n", ic: "100m" }, DOWN),
    part("resistor", "R3", 5, -4, { value: "10k" }),
    part("resistor", "R4", 11, -4, { value: "18k" }),
    part("resistor", "R5", 17, -4, { value: "5.6k" }),
    part("diode", "D1", 17, -7),
    part("diode", "D2", 21, -10, {}, { rotation: 180 }),
    ground(5, -4),
    ground(3, 12),
    label("out", 21, 1),
    voltage(17, 1),
  ],
  [
    [16, 1, 21, 1],
    [21, -10, 21, 8],
    [3, 8, 12, 8],
    [16, 8, 17, 8],
    [3, 12, 9, 12],
    [11, 2, 9, 2, 9, 8],
    [9, -4, 11, -4],
    [11, 0, 11, -4],
    [15, -4, 17, -4],
    [17, -4, 17, -10],
  ],
);

const filter = draw(
  "sallen-key",
  "Sallen-Key low-pass filter",
  "A second-order filter of 1 kHz. The response falls by 40 dB in every decade.",
  [".op", ".ac dec 50 10 1meg", ".tran 5u 5m", ".meas ac corner when vdb(out)=-3 fall=1"],
  [
    part("voltage-source", "V1", 0, 2, {
      wave: "pulse",
      high: "1",
      width: "2m",
      period: "4m",
      ac: "1",
    }),
    part("resistor", "R1", 7, 2, { value: "10k" }),
    part("resistor", "R2", 15, 2, { value: "10k" }),
    part("capacitor", "C1", 17, -5, { value: "22n" }),
    part("capacitor", "C2", 21, 4, { value: "11n" }, DOWN),
    part("opamp", "X1", 23, 0),
    ground(0, 6),
    ground(21, 8),
    label("in", 0, 2, 270),
    label("out", 34, 1),
    voltage(1, 2),
    voltage(31, 1),
  ],
  [
    [0, 2, 7, 2],
    [11, 2, 15, 2],
    [13, 2, 13, -5, 17, -5],
    [21, -5, 30, -5, 30, 1],
    [19, 2, 23, 2],
    [21, 2, 21, 4],
    [23, 0, 23, -2, 29, -2, 29, 1],
    [28, 1, 34, 1],
  ],
);

export const OPAMP_EXAMPLES = [volume, oscillator, filter];
