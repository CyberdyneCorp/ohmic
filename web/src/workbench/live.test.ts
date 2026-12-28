import { expect, test } from "vitest";
import { Live, SLOW } from "./live";

test("only a circuit that ran, and ran quickly, runs again by itself", () => {
  const live = new Live();
  expect(live.isDue(0)).toBe(false);
  live.started();
  // Loading the simulator says nothing about the circuit.
  expect(live.isDue(10 * SLOW)).toBe(true);
  live.began(0);
  expect(live.isDue(SLOW)).toBe(true);
  expect(live.isDue(SLOW + 1)).toBe(false);
  live.ended(100);
  expect(live.isDue(1e6)).toBe(true);
  live.isOn = false;
  expect(live.isDue(1e6)).toBe(false);
  live.isOn = true;
  live.started();
  live.began(0);
  live.ended(SLOW + 1);
  expect(live.isDue(1e6)).toBe(false);
});

test("stopping ends it until the next run", () => {
  const live = new Live();
  live.started();
  live.halt();
  expect(live.isDue(1)).toBe(false);
});
