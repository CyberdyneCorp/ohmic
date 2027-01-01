import { expect, test } from "vitest";
import type { SimulationResult } from "../../contracts";
import { loadFixture } from "../../fixtures";
import { sine, unevenTimes } from "../dsp/testing";
import { firstState } from "../model/state";
import { hertz, resultOf, sceneFrom, seconds, wave } from "../testing";
import { plotOf } from "./index";
import type { ImagePlot, LinesPlot, PlanePlot } from "./plot";
import { loopOf } from "./response";
import { mainSpectrum } from "./spectrum";
import { noiseWithin } from "./sweep";
import { originOf, triggerOf } from "./time";

const times = unevenTimes(5001, 0.01);
const tone = resultOf("tran", seconds(times), [
  wave("v(in)", times.map(sine(1, 1000))),
  wave("v(out)", times.map((t) => 2 * sine(1, 1000)(t) + 0.02 * sine(1, 3000)(t))),
]);

test("the trigger puts an edge at the origin", () => {
  const trigger = { on: true, channel: 1, level: null, rising: true, event: 3 };
  const scene = sceneFrom(tone, { trigger });
  expect(triggerOf(scene)!.edges).toHaveLength(9);
  expect(originOf(scene)).toBeCloseTo(0.004, 5);
  const falling = sceneFrom(tone, { trigger: { ...trigger, rising: false, event: 99 } });
  expect(triggerOf(falling)!.event).toBe(9);
  expect(originOf(falling)).toBeCloseTo(0.0095, 5);
  const moved = plotOf(sceneFrom(tone, { trigger, ranges: { time: [-1e-3, 2e-3] } })) as LinesPlot;
  expect(moved.axis.low).toBeCloseTo(0.003, 5);
  expect(moved.trigger!.channel.id).toBe(1);
});

test("the spectrum finds the level and the distortion", () => {
  const scene = sceneFrom(tone, { view: "spectrum" });
  const { found, channel } = mainSpectrum(scene)!;
  expect(channel.id).toBe(2);
  expect(found.periods).toBe(10);
  expect(found.window).toBe("rectangular");
  const { fundamental, thd } = found.quality.quality!;
  expect(fundamental.level).toBeCloseTo(Math.SQRT2, 4);
  expect(thd).toBeCloseTo(0.01, 5);
  const plot = plotOf(scene) as LinesPlot;
  expect(plot.axis).toMatchObject({ log: true, unit: "Hz" });
  expect(plot.panes[0]!.unit).toBe("dBV");
  expect(plot.panes[0]!.marks[0]).toMatchObject({ text: "1", channel: 2 });
  expect(plot.panes[0]!.marks[0]!.y).toBeCloseTo(3.01, 2);
});

test("the distortion agrees with the .four of the simulator", async () => {
  const result = await loadFixture("distortion");
  const fourier = result.points[0]!.analyses.flatMap(({ fourier }) => fourier)[0]!;
  const spectrum = { ...firstState().spectrum, harmonics: fourier.harmonics.length };
  const { quality } = mainSpectrum(sceneFrom(result, { view: "spectrum", spectrum }))!.found.quality;
  expect(100 * quality!.thd).toBeCloseTo(fourier.distortion!, 2);
  const peak = quality!.fundamental.level * Math.SQRT2;
  expect(peak / fourier.harmonics[0]!.magnitude).toBeCloseTo(1, 3);
});

test("scales of the spectrum", () => {
  const top = (scale: "linear" | "carrier" | "density") => {
    const spectrum = { ...firstState().spectrum, scale };
    const plot = plotOf(sceneFrom(tone, { view: "spectrum", spectrum })) as LinesPlot;
    const { traces, unit } = plot.panes[0]!;
    const strong = traces.find(({ channel }) => channel === 2)!;
    return { unit, most: strong.y.slice(1).reduce((a, b) => Math.max(a, b)) };
  };
  expect(top("linear").most).toBeCloseTo(Math.SQRT2, 4);
  expect(top("carrier")).toMatchObject({ unit: "dBc" });
  expect(top("carrier").most).toBeCloseTo(0, 6);
  // A power of 2 V² in one bin of 100 Hz.
  expect(top("density").most).toBeCloseTo(10 * Math.log10(2 / 100), 3);
});

test("the spectrum can be limited to the cursors of the time view", () => {
  const spectrum = { ...firstState().spectrum, range: "cursors" as const, whole: false };
  const cursors = { time: [0.004, 0.002] as [number, number] };
  const { found } = mainSpectrum(sceneFrom(tone, { view: "spectrum", spectrum, cursors }))!;
  expect([found.from, found.to]).toEqual([0.002, 0.004]);
  expect(found.window).toBe("hann");
});

test("a spectrogram has its range and levels", () => {
  const plot = plotOf(sceneFrom(tone, { view: "spectrogram" })) as ImagePlot;
  expect(plot.kind).toBe("image");
  expect(plot.levels).toHaveLength(plot.times.length * plot.bins);
  // Pieces are shorter than a period, so their peaks stay below 3 dBV.
  expect(plot.top).toBe(0);
});

test("XY draws one channel against the other", () => {
  const plot = plotOf(sceneFrom(tone, { view: "xy" })) as PlanePlot;
  expect(plot.xTitle).toBe("v(in)");
  expect(plot.traces.map(({ name }) => name)).toEqual(["v(out)"]);
  expect(plot.full.x[0]).toBeCloseTo(-1.12, 2);
});

/** A loop gain of 1000 with poles at 1 kHz, 1 MHz. */
function loop(sign = 1): SimulationResult {
  const f = Float64Array.from({ length: 801 }, (_, i) => 10 ** (1 + i / 100));
  const response = [...f].map((at) => {
    const [x, y] = [at / 1e3, at / 1e6];
    const [re, im] = [1 - x * y, x + y];
    const size = re * re + im * im;
    return [(1000 * sign * re) / size, (-1000 * sign * im) / size];
  });
  const imaginary = Float64Array.from(response, ([, im]) => im!);
  const more = { imaginary, requested: true, unit: "" };
  return resultOf("ac", hertz(f), [wave("t", response.map(([re]) => re!), more)]);
}

test.each([1, -1])("the margins of a loop, with sign %d", (sign) => {
  const response = { ...firstState().response, loop: 1, inverted: sign < 0 };
  const scene = sceneFrom(loop(sign), { response });
  const { margins } = loopOf(scene)!;
  // The gain is 1 where (1 + x²)(1 + y²) = 10^6.
  expect(margins.unityFrequency! / 786e3).toBeCloseTo(1, 2);
  expect(margins.phaseMargin).toBeCloseTo(51.9, 0);
  expect(margins.gainMargin).toBeNull();
  const { panes } = plotOf(scene) as LinesPlot;
  expect(panes.map(({ title }) => title)).toEqual(["Magnitude", "Phase"]);
  const [mark] = panes[1]!.marks;
  // The critical phase is half a turn from the loop gain, or a full one from its opposite.
  const critical = panes[1]!.levels[0]!.y;
  expect(mark!.y - critical).toBeCloseTo(margins.phaseMargin!, 6);
  expect(Math.abs(Math.cos((critical * Math.PI) / 180) + sign)).toBeLessThan(1e-3);
});

test("the group delay gets a pane, and Nyquist a mirror", () => {
  const response = { ...firstState().response, loop: 1, delay: true };
  const bode = plotOf(sceneFrom(loop(), { response })) as LinesPlot;
  const delay = bode.panes[2]!;
  expect(delay.title).toBe("Group delay");
  expect(delay.traces[0]!.y[1]! / (1 / (2 * Math.PI * 1e3))).toBeCloseTo(1, 2);
  const nyquist = plotOf(sceneFrom(loop(), { response, view: "nyquist" })) as PlanePlot;
  expect(nyquist).toMatchObject({ critical: true, square: true });
  expect(nyquist.traces.map(({ dashed }) => dashed ?? false)).toEqual([true, false]);
});

test("printed parts of a response keep their meaning", () => {
  const f = [1, 10, 100];
  const names: [string, number][] = [["vdb(a)", -20], ["vm(a)", 0.1], ["vp(a)", -Math.PI / 2], ["vr(a)", 0.3]];
  const waves = names.map(([name, value]) => wave(name, f.map(() => value), { requested: true }));
  const { panes } = plotOf(sceneFrom(resultOf("ac", hertz(f), waves))) as LinesPlot;
  const values = panes.map(({ title, traces }) => [title, ...traces.map(({ y }) => Math.round(y[0]! * 10) / 10)]);
  expect(values).toEqual([
    ["Magnitude", -20, -20],
    ["Phase", -90],
    ["Value", 0.3],
  ]);
});

test("the phase of a loop gain is in degrees already", () => {
  const f = [1, 10, 100];
  const waves = [wave("loop_gain", [10, 1, 0.1]), wave("phase", [0, -200, -380])];
  const { panes } = plotOf(sceneFrom(resultOf("stb", hertz(f), waves))) as LinesPlot;
  expect(panes.map(({ title, traces }) => [title, traces.length])).toEqual([["Magnitude", 1], ["Phase", 2]]);
  expect([...panes[1]!.traces[1]!.y]).toEqual([0, -200, -380]);
});

test("equal steps of frequency get a linear axis", async () => {
  const axis = async (name: "resonance" | "amplifier") =>
    (plotOf(sceneFrom(await loadFixture(name))) as LinesPlot).axis.log;
  expect([await axis("resonance"), await axis("amplifier")]).toEqual([false, true]);
});

test("a sweep has a pane for each unit, and may run down", () => {
  const down = wave("v-sweep", [3, 2, 1]);
  const waves = [
    wave("v(a)", [6, 4, 2], { requested: true }),
    wave("i(r)", [3, 2, 1], { requested: true, unit: "A", quantity: "current" }),
  ];
  const plot = plotOf(sceneFrom(resultOf("dc", down, waves))) as LinesPlot;
  expect(plot.panes.map(({ title }) => title)).toEqual(["Voltage", "Current"]);
  expect([...plot.panes[0]!.traces[0]!.x]).toEqual([1, 2, 3]);
  expect([...plot.panes[0]!.traces[0]!.y]).toEqual([2, 4, 6]);
  expect(plot.axis.title).toBe("Swept voltage");
});

test("the noise in a band agrees with the total of the simulator", async () => {
  const result = await loadFixture("noise");
  const scene = sceneFrom(result);
  const plot = plotOf(scene) as LinesPlot;
  expect(plot.panes[0]).toMatchObject({ log: true });
  const total = result.sets[1]!.waves[0]!.real[0]!;
  expect(noiseWithin(scene, plot.full)[0]!.rms / total).toBeCloseTo(1, 3);
});

test("one point or no channel is nothing to draw", () => {
  const point = resultOf("tran", seconds([0]), [wave("v(a)", [1])]);
  expect(plotOf(sceneFrom(point))).toBeNull();
  const off = [{ ...sceneFrom(tone).channels[0]!, on: false }];
  expect(plotOf(sceneFrom(tone, { channels: { tran: off } }))).toBeNull();
});
