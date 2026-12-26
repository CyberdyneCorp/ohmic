/** Keeps the printed output on the page equal to what the native program prints now. */

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { root } from "./load";

const ohmic = (...args: string[]) =>
  execFileSync("cargo", ["run", "--locked", "--release", "--quiet", "-p", "ohmic-cli", "--", ...args], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 2 ** 28,
  });
const recorded = (name: string) => readFileSync(join(root, "web/src/site/records", name), "utf8");

test("the script", () => {
  expect(ohmic("run", "examples/script_load_sweep.cir"), "run `npm run record`").toBe(recorded("script.txt"));
});

test("the Monte Carlo analysis", () => {
  // The first runs do not depend on how many follow.
  const chance = ["--monte-carlo", "20", "--seed", "1", "--vary", "r=gauss:1%", "--vary", "c=gauss:2%"];
  const report = JSON.parse(ohmic("sweep", "examples/monte_carlo_filter.cir", "--json", ...chance));
  const lines = recorded("monte-carlo.txt").trim().split("\n");
  expect(lines).toHaveLength(500);
  expect(report.points).toHaveLength(20);
  report.points.forEach((point: { analyses: { measurements: { value: number }[] }[] }, index: number) => {
    expect(point.analyses[0]?.measurements[0]?.value).toBeCloseTo(Number(lines[index]), 7);
  });
});
