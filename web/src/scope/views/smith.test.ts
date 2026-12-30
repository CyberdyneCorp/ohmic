import { expect, test } from "vitest";
import type { SimulationResult, WaveformSet } from "../../contracts";
import { loadFixture } from "../../fixtures";
import { csvOf } from "../export";
import { tablesOf } from "../model/curves";
import { chosenQuantities, holesOf, optimumOf, QUANTITIES, referenceOf, valueAtPlace } from "../model/pull";
import { firstState, type SmithState } from "../model/state";
import { resultOf, sceneFrom, wave } from "../testing";
import { resultsOf } from "../ui/results";
import { plotOf } from "./index";
import type { SmithPlot } from "./plot";
import { impedanceText, readChart, reflectionText, valueText } from "./smith";

const smith = (part: Partial<SmithState>): SmithState => ({ ...firstState().smith, ...part });
const [POWER, GAIN] = QUANTITIES;
const plain = (name: string, values: Iterable<number>) => wave(name, values, { quantity: "other", unit: "" });

/** The same result without some columns, or without a table. */
function without(result: SimulationResult, drop: (name: string, set: WaveformSet) => boolean): SimulationResult {
  const sets = result.sets.map((set) => ({ ...set, waves: set.waves.filter(({ name }) => !drop(name, set)) }));
  return { ...result, sets: sets.filter(({ waves }) => waves.length > 0) };
}

test("a load-pull opens as a Smith chart and keeps its curves", async () => {
  const result = await loadFixture("load-pull");
  expect(tablesOf(result).map(({ kind }) => kind)).toEqual(["pull", "values"]);
  const plot = plotOf(sceneFrom(result)) as SmithPlot;
  expect(plot).toMatchObject({ kind: "smith", reference: 50 });
  expect(plot.points).toHaveLength(121);
  expect(plot.holes).toEqual([]);
  expect(plot.legend.map(({ text }) => text)).toEqual(["Output power  every 1 dB", "Efficiency  every 5 %"]);
  expect(plot.sets.map(({ dashed }) => dashed)).toEqual([false, true]);
  expect(plot.sets[0]!.contours[0]!.level).toBe(25);
  expect(plot.sets[1]!.contours[0]!.level).toBe(50);
  for (const { contours } of plot.sets) for (const { lines } of contours) expect(lines.length).toBeGreaterThan(0);
  expect(plotOf(sceneFrom(result, { view: "sweep" }))).toMatchObject({ kind: "lines" });
});

test("the best places are those that the simulator searched", async () => {
  const { curve } = sceneFrom(await loadFixture("load-pull"));
  const best = optimumOf(curve, POWER!)!;
  // The values in the head of `load_pull.cir`: 0.4 W at 25 + j4 ohms.
  expect(valueText(best.value, "dBm")).toBe("26.04 dBm");
  expect(impedanceText(best.place, 50)).toMatch(/^24\.5\d \+ j3\.92\d Ω$/);
  expect(reflectionText(best.place)).toBe("0.345 ∠ 168.2°");
  expect(best).toMatchObject({ isAtEdge: false, isSearched: true });
  // The gain is 10 log10(0.4015 W / 10 mW), at the same place.
  expect(optimumOf(curve, GAIN!)!.value).toBeCloseTo(16.04, 2);
  // Between the points, the surface comes close to that solution.
  expect(valueAtPlace(curve, POWER!, best.place)).toBeCloseTo(best.value, 0);
  expect(plotPeaks(await loadFixture("load-pull"))).toEqual(["26.04 dBm", "53.52 %"]);
});

const plotPeaks = (result: SimulationResult) =>
  (plotOf(sceneFrom(result)) as SmithPlot).peaks.filter(({ strong }) => strong).map(({ text }) => text);

test("without the table of the best places, the best point of the grid counts", async () => {
  const result = without(await loadFixture("load-pull"), (_, { name }) => name === "loadpullinfo");
  const { curve } = sceneFrom(result);
  const best = optimumOf(curve, POWER!)!;
  expect(best.isSearched).toBe(false);
  expect(best.value).toBeCloseTo(25.889, 3);
  expect(referenceOf(curve)).toBeCloseTo(50, 6);
});

test("places may come as magnitude and angle, and without places there is no chart", async () => {
  const result = await loadFixture("load-pull");
  const polar = sceneFrom(without(result, (name) => name === "re" || name === "im"));
  expect((plotOf(polar) as SmithPlot).points).toHaveLength(121);
  const none = without(result, (name) => ["re", "im", "mag"].includes(name));
  expect(tablesOf(none)[0]!.kind).toBe("sweep");
});

test("quantities that are missing or chosen twice", async () => {
  const result = await loadFixture("load-pull");
  const titles = (scene: ReturnType<typeof sceneFrom>) => chosenQuantities(scene).map(({ title }) => title);
  expect(titles(sceneFrom(result, { smith: smith({ second: "" }) }))).toEqual(["Output power"]);
  expect(titles(sceneFrom(result, { smith: smith({ second: "pout_dbm" }) }))).toEqual(["Output power"]);
  const poor = without(result, (name) => ["pout_dbm", "efficiency"].includes(name));
  expect(titles(sceneFrom(poor))).toEqual(["Transducer gain"]);
  const bare = sceneFrom(without(result, (name) => !["re", "im"].includes(name)));
  expect(plotOf(bare)).toMatchObject({ sets: [], peaks: [], legend: [] });
});

test("steps share their levels, and the measured one has the contours", async () => {
  const result = await loadFixture("load-pull-steps");
  const chart = (curve: number) => plotOf(sceneFrom(result, { curve, smith: smith({ second: "" }) })) as SmithPlot;
  const [low, high] = [chart(0), chart(2)];
  const levels = (plot: SmithPlot) => plot.sets[0]!.contours.map(({ level }) => level);
  expect(levels(low)).toEqual(levels(high));
  expect(low.sets[0]!.contours[0]!.lines).toEqual([]);
  expect(high.sets[0]!.contours[0]!.lines).not.toEqual([]);
  expect(low.peaks.map(({ text, strong }) => [text, strong])).toEqual([
    ["vcc=6", false],
    ["vcc=7", false],
    ["23.98 dBm", true],
  ]);
  // Here two angles failed at every magnitude, one of them at the seam of the circle.
  expect(low.holes).toHaveLength(10);
  expect(low.points).toHaveLength(81);
});

test("points that did not converge have no value around them", async () => {
  const scene = sceneFrom(await loadFixture("load-pull-steps"));
  const plot = plotOf(scene) as SmithPlot;
  for (const hole of plot.holes) expect(valueAtPlace(scene.curve, POWER!, hole)).toBeNaN();
  expect(readChart(scene, plot, plot.holes[0]!).values).toEqual(["–", "–"]);
});

test("a source-pull that never asks for the rim still marks what failed", () => {
  const steps = Array.from({ length: 11 }, (_, i) => (i - 5) / 5);
  const inside = steps.flatMap((re) => steps.map((im) => [re, im] as const)).filter(([re, im]) => Math.hypot(re, im) < 1 - 1e-9);
  const isGone = (i: number) => inside[i]![0] === 0.2 && inside[i]![1] === 0.4;
  const numbers = inside.map((_, i) => i + 1).filter((number) => !isGone(number - 1));
  const at = (part: 0 | 1) => numbers.map((number) => inside[number - 1]![part]);
  const scene = sceneFrom(
    resultOf("loadpull", plain("point", numbers), [
      plain("re", at(0)),
      plain("im", at(1)),
      plain("pout_dbm", at(0)),
    ]),
  );
  expect(holesOf(scene.curve)).toEqual([{ re: expect.closeTo(0.2, 9), im: expect.closeTo(0.4, 9) }]);
});

/** A load-pull whose power is `1 - |Γ|²` milliwatts, 0 at the rim. */
function matched(): SimulationResult {
  const ring = (size: number) =>
    Array.from({ length: 12 }, (_, i) => [size * Math.cos((i * Math.PI) / 6), size * Math.sin((i * Math.PI) / 6)]);
  const places = [[0, 0], ...[0.25, 0.5, 0.75, 1].flatMap(ring)];
  const power = places.map(([re, im]) => Math.max(0, 1 - Math.round(1e9 * (re! ** 2 + im! ** 2)) / 1e9));
  return resultOf("loadpull", plain("point", places.keys()), [
    plain("re", places.map(([re]) => re!)),
    plain("im", places.map(([, im]) => im!)),
    plain("pout_dbm", power.map((value) => 10 * Math.log10(value))),
  ]);
}

test("an open end has its place, no power, and values up to it", () => {
  const scene = sceneFrom(matched());
  const plot = plotOf(scene) as SmithPlot;
  expect(plot.points).toHaveLength(49);
  expect(plot.reference).toBeNull();
  const read = readChart(scene, plot, { re: 1, im: 0 });
  expect(read).toEqual({ place: ["1.000 ∠ 0.0°", "open (∞)"], values: ["−∞ dBm"] });
  expect(valueAtPlace(scene.curve, POWER!, { re: 0.9, im: 0 })).toBeCloseTo(10 * Math.log10(0.19), 6);
  expect(readChart(scene, plot, { re: 1.05, im: 0 }).values).toEqual(["–"]);
});

test("of the products of two tones the lowest are the best", () => {
  // They rise from -40 dBc at 0.2 + j0.1.
  const steps = [-0.6, -0.3, 0, 0.3, 0.6];
  const places = steps.flatMap((re) => steps.map((im) => [re, im] as const));
  const products = places.map(([re, im]) => 10 * Math.log10(1e-4 + 1e-2 * ((re - 0.2) ** 2 + (im - 0.1) ** 2)));
  const waves = [
    plain("re", places.map(([re]) => re)),
    plain("im", places.map(([, im]) => im)),
    plain("im3", products),
  ];
  const result = resultOf("loadpull", plain("point", places.keys()), waves);
  const plot = plotOf(sceneFrom(result)) as SmithPlot;
  expect(plot.legend.map(({ text }) => text)).toEqual([expect.stringMatching(/^Third-order products {2}every /)]);
  const levels = plot.sets[0]!.contours.map(({ level }) => level);
  expect(levels[0]).toBeLessThanOrEqual(-34);
  expect(levels).toEqual([...levels].sort((a, b) => a - b));
  for (const { lines } of plot.sets[0]!.contours) expect(lines.length).toBeGreaterThan(0);
  const quantity = QUANTITIES.find(({ column }) => column === "im3")!;
  const { curve } = sceneFrom(result);
  expect(optimumOf(curve, quantity)).toMatchObject({ place: { re: 0.3, im: 0 }, value: Math.min(...products) });
});

test("rings without any solution are holes, also before the table of the best places is there", () => {
  const all = matched();
  const [set] = all.sets;
  // Rings of 0.25 and 0.75: the points 2 to 13 and 26 to 37.
  const isKept = (_: number, i: number) => i === 0 || Math.floor((i - 1) / 12) % 2 === 1;
  const waves = set!.waves.map((wave) => ({ ...wave, real: wave.real.filter(isKept) }));
  const scene = sceneFrom(resultOf("loadpull", { ...set!.scale!, real: set!.scale!.real.filter(isKept) }, waves));
  expect(holesOf(scene.curve)).toHaveLength(24);
  expect(valueAtPlace(scene.curve, POWER!, { re: 0.3, im: 0.1 })).toBeNaN();
});

test("a single load is a chart with one point", () => {
  const point = resultOf("loadpull", plain("point", [1]), [
    plain("re", [0.2]),
    plain("im", [0]),
    plain("pout_dbm", [10]),
  ]);
  expect(plotOf(sceneFrom(point))).toMatchObject({ kind: "smith", points: [{ re: 0.2, im: 0 }] });
});

test("a ring of four angles has no contours, and the reason is told", () => {
  const ring = [45, 135, 225, 315].map((degrees) => (degrees * Math.PI) / 180);
  const waves = [
    plain("re", ring.map((angle) => 0.5 * Math.cos(angle))),
    plain("im", ring.map((angle) => 0.5 * Math.sin(angle))),
    plain("pout_dbm", [10, 14, 12, 11]),
  ];
  const scene = sceneFrom(resultOf("loadpull", plain("point", [1, 2, 3, 4]), waves));
  const plot = plotOf(scene) as SmithPlot;
  expect(plot.points).toHaveLength(4);
  expect(plot.sets[0]!.contours).toEqual([]);
  expect(plot.legend.map(({ text }) => text)).toEqual(["Output power"]);
  expect(readChart(scene, plot, { re: 0, im: 0 }).values).toEqual(["–"]);
  expect(readChart(scene, plot, plot.points[1]!).values).toEqual(["14.00 dBm"]);
  expect(resultsOf(scene, plot).remarks.join()).toContain("There are no contours: the points are too few");
  const whole = sceneFrom(matched());
  expect(resultsOf(whole, plotOf(whole)).remarks).toEqual([]);
});

test("a grid whose cells all have a hole has no contours, and the reason is told", () => {
  // Every second point of a grid of five by five was solved.
  const numbers = Array.from({ length: 13 }, (_, i) => 2 * i);
  const [re, im] = [numbers.map((n) => (Math.floor(n / 5) - 2) / 5), numbers.map((n) => ((n % 5) - 2) / 5)];
  const waves = [plain("re", re), plain("im", im), plain("pout_dbm", numbers.map((n) => 10 + (n % 7)))];
  const scene = sceneFrom(resultOf("loadpull", plain("point", numbers.map((n) => n + 1)), waves));
  const plot = plotOf(scene) as SmithPlot;
  expect(plot.holes).toHaveLength(12);
  expect(plot.sets[0]!.contours.flatMap(({ lines }) => lines)).toEqual([]);
  const remarks = resultsOf(scene, plot).remarks.join();
  expect(remarks).toContain("There are no contours: every cell of the grid lacks a point at one of its corners.");
  expect(remarks).not.toContain("are enough");
});

test("files have the points of every step on the screen", async () => {
  const scene = sceneFrom(await loadFixture("load-pull-steps"), { hiddenCurves: new Set(["vcc=6"]) });
  const lines = csvOf(plotOf(scene)!, scene.table).trimEnd().split("\n");
  expect(lines[0]).toBe(
    'step,"Reflection, real part","Reflection, imaginary part",Resistance (Ω),Reactance (Ω),' +
      "Output power (dBm),Efficiency (%)",
  );
  expect(lines).toHaveLength(1 + 81 + 81);
  expect(lines[1]!.split(",").slice(0, 5)).toEqual(["vcc=5", "0", "0", "50", "0"]);
});

test("reflections of .sp are traces over frequency", async () => {
  const result = await loadFixture("ports");
  const scene = sceneFrom(result, { view: "smith" });
  const plot = plotOf(scene) as SmithPlot;
  // The others that are on, such as s_2_1, are no reflections.
  expect(plot.traces.map(({ name }) => name)).toEqual(["s_1_1"]);
  expect(plot).toMatchObject({ reference: null, sets: [], points: [] });
  // A lossless filter reflects half of the power at its corner of 100 MHz.
  const corner = scene.curve.x.findIndex((f) => Math.abs(f / 1e8 - 1) < 1e-6);
  const place = { re: plot.traces[0]!.x[corner]!, im: plot.traces[0]!.y[corner]! };
  expect(Math.hypot(place.re, place.im)).toBeCloseTo(Math.SQRT1_2, 6);
  expect(readChart(scene, plot, place).values).toEqual(["nearest at 100.0 MHz"]);
  expect(readChart(scene, plot, { re: 0, im: 0.5 }).place[1]).toBe("(0.6 + j0.8) × z0");
  const [head] = csvOf(plot, scene.table).split("\n");
  expect(head).toBe("Frequency (Hz),s_1_1 real part,s_1_1 imaginary part");
  expect(sceneFrom(result).view).toBe("bode");
});

test("a best place at the end of the grid is told", async () => {
  const result = await loadFixture("load-pull");
  const sets = result.sets.map((set) => {
    const waves = set.waves.map((wave) => (wave.name === "pout_edge" ? { ...wave, real: Float64Array.of(1) } : wave));
    return { ...set, waves };
  });
  const scene = sceneFrom({ ...result, sets });
  const { remarks } = resultsOf(scene, plotOf(scene));
  expect(remarks).toEqual(["Output power is best at the end of the grid. A larger grid may have a better place."]);
});
