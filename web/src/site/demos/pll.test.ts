import { expect, test } from "vitest";
import { loadRecording } from "../records";
import { dampingOf, formulasOf, frequencies, linearLoop, lockTime, partsOf, PLLS } from "./pll";

const [loop] = PLLS;
const START = [4, 100e-6, 2e3, 5e-9, 100e-12];

test("the formulas have the values of a loop by hand", () => {
  // √(100 µA · 2.5 MHz/V / (4 · 5 nF)) = 111.8 krad/s
  const { natural, damping, bandwidth } = formulasOf(partsOf(START));
  expect(natural).toBeCloseTo(111_803, 0);
  expect(damping).toBeCloseTo(0.559, 3);
  expect(bandwidth).toBeCloseTo(19_894, 0);
});

test("the averaged loop ends at the voltage of the new frequency, and swings as its damping says", () => {
  // Hardly a second capacitor, as in the formula.
  const { voltage } = linearLoop(partsOf([4, 100e-6, 2e3, 5e-9, 20e-12]));
  expect(voltage.at(-1)).toBeCloseTo((4 * 20e3) / 2.5e6, 6);
  // Less damping takes longer.
  expect(linearLoop(partsOf([4, 100e-6, 1.5e3, 5e-9, 50e-12])).lock).toBeGreaterThan(
    linearLoop(partsOf([4, 100e-6, 4e3, 5e-9, 50e-12])).lock,
  );
});

test("frequency, damping and time to lock come from the bench", async () => {
  const result = await loadRecording("pll-step");
  expect(frequencies(result).at(-1)?.frequency).toBeCloseTo(4.08e6, -3);
  expect(lockTime(result) / linearLoop(partsOf(START)).lock).toBeCloseTo(1, 1);
  expect(lockTime({ ...result, points: [] })).toBeNaN();
  const [, damping] = loop!.compare(result, START);
  expect(damping?.found).toBeCloseTo(0.56, 1);
  // Nothing goes beyond the last value after the end.
  expect(dampingOf(result, 1)).toBeNaN();
});

test("the netlist has whole numbers for the divider", () => {
  expect(loop?.deck([4.6, 100e-6, 2e3, 5e-9, 100e-12])).toMatch(/DIV_N=5 I_CP=100u\n\+ R_LP=2k C1_LP=5n C2_LP=100p/);
});

test("the remark names what the values do", async () => {
  const result = await loadRecording("pll-step");
  const remark = (values: number[]) => loop?.remark(values, result);
  expect(remark(START)).toMatch(/^The loop goes to its new frequency/);
  expect(remark([8, 50e-6, 1.5e3, 5e-9, 100e-12])).toMatch(/^Little damping/);
  expect(remark([8, 200e-6, 8e3, 10e-9, 100e-12])).toMatch(/^Much damping/);
  expect(remark([2, 200e-6, 10e3, 2e-9, 100e-12])).toMatch(/^The loop is fast .* 2\.0 V/);
});
