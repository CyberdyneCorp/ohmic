import { expect, test } from "vitest";
import { engineering } from "./units";

test.for([
  [4700, "Ω", "4.700 kΩ"],
  [0.632121, "V", "632.1 mV"],
  [-1.5e-6, "A", "-1.500 µA"],
  [999.96, "", "1.000 k"],
  [0, "V", "0 V"],
  [1e15, "Hz", "1.000e15 Hz"],
  [Number.NaN, "V", "NaN"],
] as const)("%s %s is %s", ([value, unit, text]) => {
  expect(engineering(value, unit)).toBe(text);
});
