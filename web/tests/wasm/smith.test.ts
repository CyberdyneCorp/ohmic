/** The Smith chart with results of the simulator that have a closed form. */

import { beforeAll, expect, test } from "vitest";
import type { Curve } from "../../src/scope/model/curves";
import { contoursOf, optimumOf, QUANTITIES, referenceOf, valueAtPlace } from "../../src/scope/model/pull";
import { sceneFrom } from "../../src/scope/testing";
import { plotOf } from "../../src/scope/views";
import type { SmithPlot } from "../../src/scope/views/plot";
import { loadWasm, simulate } from "./load";

const POWER = QUANTITIES[0]!;

/** An ideal amplifier with an input of 50 ohms, whose output current follows its input voltage. */
const amplifier = (more: string) => `Amplifier without limits
.param zref=50
V1 in 0 portnum 1 z0 {zref} pwr 20u freq 1g
Rin in 0 50
Gd 0 out in 0 0.02
Rout out 0 100
V2 out 0 portnum 2 z0 {zref}
${more}
.end
`;

beforeAll(async () => {
  await loadWasm();
});

test("a source-pull into a matched input has circles around the middle", () => {
  const grid = "polar 10 0 0.9 24 0 345 fund=1g harmonics=2";
  const scene = sceneFrom(simulate(amplifier(`.loadpull V2 V1 ${grid} pull=source`)));
  const best = optimumOf(scene.curve, POWER)!;
  expect(Math.hypot(best.place.re, best.place.im)).toBeLessThan(1e-6);
  // The input takes the share 1 - |Γ|² of the power, and the output follows it.
  const { contours } = contoursOf(scene, POWER);
  expect(contours.length).toBeGreaterThan(3);
  for (const { level, lines } of contours) {
    const radius = Math.sqrt(1 - 10 ** ((level - best.value) / 10));
    expect(lines).toHaveLength(1);
    lines[0]!.x.forEach((re, i) => expect(Math.hypot(re, lines[0]!.y[i]!)).toBeCloseTo(radius, 4));
  }
});

test("steps of z0 have charts of their own, with the best load at the same impedance", () => {
  const pull = ".loadpull V2 V1 polar 11 0 1 24 0 345 fund=1g harmonics=2 search=1e-5";
  const result = simulate(amplifier(`.step param zref list 25 50 200\n${pull}`));
  const { curves } = sceneFrom(result);
  expect(curves.map(referenceOf)).toEqual([25, 50, 200]);
  // The power goes with that at the input, 4 z0 Rin / (z0 + Rin)², and is largest at Rout = 100 ohms.
  const most = (z0: number) => 10 * Math.log10((1e3 * 10e-6 * ((4 * z0 * 50) / (z0 + 50) ** 2) * 50 * 2 * 0.02 ** 2 * 100) / 8);
  const best = (curve: Curve) => optimumOf(curve, POWER)!;
  curves.forEach((curve, i) => {
    const z0 = [25, 50, 200][i]!;
    expect(best(curve).value).toBeCloseTo(most(z0), 3);
    expect(best(curve).place.re).toBeCloseTo((100 - z0) / (100 + z0), 2);
    // A load of z0 itself takes less, by the mismatch to Rout.
    const share = (4 * z0 * 100) / (z0 + 100) ** 2;
    expect(valueAtPlace(curve, POWER, { re: 0, im: 0 })).toBeCloseTo(most(z0) + 10 * Math.log10(share), 5);
    const plot = plotOf(sceneFrom(result, { curve: i })) as SmithPlot;
    for (const { place } of plot.peaks) expect(place.re).toBeCloseTo((100 - z0) / (100 + z0), 2);
  });
});
