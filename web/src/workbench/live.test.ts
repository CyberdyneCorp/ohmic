import { expect, test } from "vitest";
import { Live, SLOW } from "./live";

test("only a circuit that ran, and ran quickly, runs again by itself", () => {
  const live = new Live();
  expect(live.isDue(0)).toBe(false);
  live.started(0);
  expect(live.isDue(SLOW)).toBe(true);
  expect(live.isDue(SLOW + 1)).toBe(false);
  live.ended(100);
  expect(live.isDue(1e6)).toBe(true);
  live.isOn = false;
  expect(live.isDue(1e6)).toBe(false);
  live.isOn = true;
  live.started(0);
  live.ended(SLOW + 1);
  expect(live.isDue(1e6)).toBe(false);
});

test("stopping ends it until the next run", () => {
  const live = new Live();
  live.started(0);
  live.halt();
  expect(live.isDue(1)).toBe(false);
});
