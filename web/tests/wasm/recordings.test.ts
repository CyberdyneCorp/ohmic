/** Keeps the recorded results of the page equal to what the simulator gives now. */

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, expect, test } from "vitest";
import type { SimulationResult, Waveform, WaveformSet } from "../../src/contracts";
import { ANALYSES, stage } from "../../src/site/demos/analyses";
import { BUCKS, loopOf, partsOf as buckOf } from "../../src/site/demos/buck";
import { CHECK_DECKS, CHECKS } from "../../src/site/demos/checks";
import { CHIP_FILES, type ChipDemo, limitsOf, OPAMPS, TIMERS } from "../../src/site/demos/chips";
import { CIRCUITS } from "../../src/site/demos/circuits";
import { CONVERTERS } from "../../src/site/demos/converter";
import { CURVES } from "../../src/site/demos/curves";
import { CENTRE, inverterDeck, LOAD, mixedDeck, portsDeck, sweepDeck } from "../../src/site/demos/more";
import { formulasOf, partsOf, PLLS } from "../../src/site/demos/pll";
import type { RecordingName } from "../../src/site/records";
import { loadWasm, root, simulate } from "./load";

const DECKS = Object.fromEntries([
  ...CIRCUITS.map(({ id, deck, knobs }) => [id, deck(knobs[0].value, knobs[1].value)]),
  ...ANALYSES.map(({ id, statements }) => [`analysis-${id}`, stage(statements)]),
  ...CURVES.map(({ id, deck, knob }) => [`curves-${id}`, deck(knob.value)]),
  ["sweep", sweepDeck],
  ["inverter", inverterDeck(LOAD)],
  ["mixed", mixedDeck],
  ["ports", portsDeck(CENTRE)],
  ...[...TIMERS, ...OPAMPS, ...CONVERTERS, ...PLLS, ...BUCKS].map(({ id, deck, knobs }) => [id, deck(knobs.map(({ value }) => value))]),
  ...Object.entries(CHECK_DECKS),
]) as Record<RecordingName, string>;

/** Rows of a recording. More would not show on a screen. */
const MOST_ROWS = 700;

beforeAll(loadWasm);

/** Keeps what the page shows: the requested signals, in fewer rows and five digits. */
function thin(name: string, { currents: _none, notes: _notes, ...result }: SimulationResult): Omit<SimulationResult, "currents" | "notes"> {
  // The checks only read measurements and single values.
  const shown = result.sets.filter(({ length }) => !name.startsWith("check-") || length === 1);
  const sets = shown.map((set) => {
    const step = Math.ceil(set.length / MOST_ROWS);
    const pick = (values: Float64Array) => values.filter((_, row) => row % step === 0 || row === set.length - 1);
    const cut = (wave: Waveform): Waveform => ({
      ...wave,
      real: pick(wave.real),
      imaginary: wave.imaginary && pick(wave.imaginary),
    });
    const asked = set.waves.filter(({ requested }) => requested);
    const waves = (asked.length > 0 ? asked : set.waves).map(cut);
    const scale = set.scale && cut(set.scale);
    return { ...set, scale, outer: [], waves, length: waves[0]?.real.length ?? 0 };
  });
  return { ...result, sets };
}

function store(name: string, result: SimulationResult): string {
  const replace = (_key: string, value: unknown) => {
    if (value instanceof Float64Array) return Array.from(value, (one) => Number(one.toPrecision(5)));
    return typeof value === "number" ? Number(value.toPrecision(9)) : value;
  };
  return `${JSON.stringify(thin(name, result), replace)}\n`;
}

/** Everything but the waveforms, of which the number of time steps may differ a little. */
function outline(text: string): unknown {
  const skip = ["real", "imaginary", "length"];
  return JSON.parse(text, (key, value) => {
    if (skip.includes(key)) return undefined;
    return typeof value === "number" ? Number(value.toPrecision(5)) : value;
  });
}

const largest = ({ waves }: WaveformSet) =>
  waves.map(({ real }) => real.reduce((most, value) => Math.max(most, Math.abs(value)), 0));

test.for(Object.keys(DECKS) as RecordingName[])("%s", (name) => {
  const result = simulate(DECKS[name], { files: CHIP_FILES });
  expect(result.status).toBe("done");
  expect(result.diagnostics).toEqual([]);
  const file = join(root, "web/src/site/records", `${name}.json`);
  if (process.env["UPDATE_FIXTURES"]) writeFileSync(file, store(name, result));
  const stored = readFileSync(file, "utf8");
  expect(outline(store(name, result)), "run `npm run fixtures`").toEqual(outline(stored));
  const kept = JSON.parse(stored) as SimulationResult;
  thin(name, result).sets.forEach((set, index) => {
    const before = largest(kept.sets[index] as WaveformSet);
    largest(set).forEach((size, wave) => {
      expect(Math.abs(size - (before[wave] ?? NaN))).toBeLessThanOrEqual(1e-3 * size + 1e-12);
    });
  });
});

const turned = [
  ...CIRCUITS.flatMap(({ title, deck, knobs: [a, b] }) =>
    [a.from, a.to].flatMap((first) =>
      [b.from, b.to].map((second): [string, string] => [`${title} ${first} ${second}`, deck(first, second)]),
    ),
  ),
  ...CURVES.flatMap(({ title, deck, knob }) =>
    [knob.from, knob.to].map((value): [string, string] => [`${title} ${value}`, deck(value)]),
  ),
  ...[5e-15, 150e-15].map((load): [string, string] => [`Inverter ${load}`, inverterDeck(load)]),
  ...[20e-12, 200e-12].map((centre): [string, string] => [`Filter ${centre}`, portsDeck(centre)]),
];

test.for(turned)("knobs at their ends: %s", ([, deck]) => {
  const result = simulate(deck);
  expect(result.status).toBe("done");
  expect(result.diagnostics).toEqual([]);
  const failed = result.points.flatMap(({ analyses }) => analyses.flatMap(({ measurements }) => measurements));
  expect(failed.filter(({ error }) => error !== null)).toEqual([]);
});

test.for(CHECKS)("theory agrees: $what", ({ deck, expected, read }) => {
  const found = read(simulate(CHECK_DECKS[deck]));
  expect(Math.abs(found / expected - 1)).toBeLessThan(2e-4);
});

/** Every combination of the ends and the middle of all knobs. */
const cornersOf = (chips: readonly ChipDemo[]) => chips.flatMap((chip) => {
  const all = chip.knobs.reduce<number[][]>(
    (sofar, { from, to, value }) => sofar.flatMap((values) => [from, value, to].map((one) => [...values, one])),
    [[]],
  );
  return all.map((values): [string, typeof chip, number[]] => [`${chip.title} ${values.join(" ")}`, chip, values]);
});
const corners = cornersOf([...TIMERS, ...OPAMPS]);

/** Close to the slew rate the current of the input stage bends slowly, and an output at the supply is no sine. */
function isBetween(values: number[]): boolean {
  const { steepness, wanted } = limitsOf(values);
  const ratio = steepness / (values[1] ?? NaN);
  return (ratio > 0.2 && ratio < 5) || wanted > 13;
}

/** What a view of the converter compares, with these values of its knobs. */
const compareConverter = (index: number, values: number[]) => {
  const demo = CONVERTERS[index]!;
  const result = simulate(demo.deck(values), { files: CHIP_FILES });
  expect(result.status).toBe("done");
  expect(result.diagnostics).toEqual([]);
  return demo.compare(result, values);
};

test("the search finds the code that the formula says, from 0 V to the reference", () => {
  const { from, to } = CONVERTERS[0]!.knobs[0]!;
  const inputs = Array.from({ length: 101 }, (_, place) => from + (place / 100) * (to - from));
  for (const input of [...inputs, 3.3]) {
    const [code, error] = compareConverter(0, [input, 0, 1]);
    expect(code?.found, `${input} V`).toBe(code?.expected);
    // At the reference itself the error is that of the last code.
    expect(error?.found).toBeLessThanOrEqual(0.505);
  }
});

test("the staircase is even without mismatch, and not with it", () => {
  const [even] = compareConverter(1, [0, 7]);
  expect(Math.abs((even?.found ?? NaN) - 1)).toBeLessThan(0.13);
  const errors = [1, 2, 3, 4, 5, 6, 7, 8].map((chip) => compareConverter(1, [0.002, chip])[1]!);
  const rms = Math.sqrt(errors.reduce((sum, { found }) => sum + found ** 2, 0) / errors.length);
  expect(rms / errors[0]!.expected).toBeGreaterThan(0.5);
  expect(rms / errors[0]!.expected).toBeLessThan(1.6);
});

test("the spectrum has the effective bits of the formula until the switch leaks or the weights are off", { timeout: 60_000 }, () => {
  const line = 1 / (256 * 600e-9);
  const bits = (values: number[]) => compareConverter(2, values)[1]!;
  for (const cycles of [1, 7, 101, 127]) {
    const { expected, found } = bits([cycles * line, 0, 1e12]);
    expect(Math.abs(found - expected), `${cycles} cycles`).toBeLessThan(0.15);
  }
  expect(bits([101 * line, 0, 10e6]).found).toBeLessThan(8);
  expect(bits([7 * line, 0.005, 1e12]).found).toBeLessThan(9.5);
});

test("the chips agree with their formulas wherever their knobs are", { timeout: 60_000 }, () => {
  const far: string[] = [];
  for (const [name, chip, values] of corners) {
    const result = simulate(chip.deck(values), { files: CHIP_FILES });
    if (result.status !== "done" || result.diagnostics.length > 0) far.push(`${name}: ${JSON.stringify(result.diagnostics)}`);
    for (const { what, expected, found } of chip.compare(result, values)) {
      const ratio = found / expected;
      const least = what.endsWith("at most") && isBetween(values) ? 0.4 : 0.95;
      if (!(ratio > least && ratio < 1.02)) far.push(`${name}: ${what} ${found} / ${expected} = ${ratio.toFixed(3)}`);
    }
  }
  expect(far).toEqual([]);
});

test("the PLL locks when the averaged loop says so, wherever its knobs are", { timeout: 60_000 }, () => {
  // The ends of all knobs are enough: 32 loops.
  const ends = PLLS.flatMap(({ knobs }) =>
    knobs.reduce<number[][]>((sofar, { from, to }) => sofar.flatMap((one) => [[...one, from], [...one, to]]), [[]]),
  );
  const [demo] = PLLS;
  const start = demo!.knobs.map(({ value }) => value);
  for (const values of [start, ...ends]) {
    const result = simulate(demo!.deck(values), { files: CHIP_FILES });
    const name = values.join(" ");
    expect(result.status, name).toBe("done");
    expect(result.diagnostics, name).toEqual([]);
    const [frequency, damping, lock] = demo!.compare(result, values);
    expect(Math.abs(frequency!.found / frequency!.expected - 1), name).toBeLessThan(1e-3);
    // The bench decides once in each period of 1 us. An average says less about a loop whose bandwidth is above a tenth
    // of its reference.
    const parts = partsOf(values);
    const isFast = formulasOf(parts).bandwidth > 1e5;
    const limit = (isFast ? 0.2 : 0.03) * lock!.expected + 1e-6;
    expect(Math.abs(lock!.found - lock!.expected), name).toBeLessThan(limit);
    // The formula has no second capacitor, and nothing swings with much damping.
    if (formulasOf(parts).damping > 0.75 || parts.c2 > parts.c1 / 40) continue;
    expect(Math.abs(damping!.found - damping!.expected), name).toBeLessThan(0.05);
  }
});

/** All ends of the knobs of the buck converter: 128 loops. */
const loops = BUCKS[0]!.knobs.reduce<number[][]>(
  (sofar, { from, to }) => sofar.flatMap((one) => [[...one, from], [...one, to]]),
  [[]],
);

test("the averaged loop of the buck converter has the margin by hand, wherever its knobs are", () => {
  const demo = BUCKS[2]!;
  for (const values of [demo.knobs.map(({ value }) => value), ...loops]) {
    const result = simulate(demo.deck(values), { files: CHIP_FILES });
    expect(result.diagnostics, values.join(" ")).toEqual([]);
    const [crossover, margin] = demo.compare(result, values);
    expect(Math.abs(crossover!.found / crossover!.expected - 1), values.join(" ")).toBeLessThan(0.01);
    expect(Math.abs(margin!.found - margin!.expected), values.join(" ")).toBeLessThan(1);
  }
});

test("the buck converter runs wherever its knobs are, and comes to rest or swings as its margin says", { timeout: 60_000 }, () => {
  const [step, period] = BUCKS;
  const start = step!.knobs.map(({ value }) => value);
  const without = start.with(3, 0);
  // Each eleventh corner has both ends of every knob.
  for (const values of [start, without, ...loops.filter((_, index) => index % 11 === 0)]) {
    for (const demo of [step!, period!]) {
      const result = simulate(demo.deck(values), { files: CHIP_FILES });
      expect(result.status, values.join(" ")).toBe("done");
      expect(result.diagnostics, values.join(" ")).toEqual([]);
      const found = demo.compare(result, values).map(({ found }) => found);
      expect(found.every(Number.isFinite), values.join(" ")).toBe(true);
    }
  }
  const [margin, dip, ripple] = step!.compare(simulate(step!.deck(start), { files: CHIP_FILES }), start);
  expect(margin!.found).toBeCloseTo(68.8, 0);
  expect(dip!.found / dip!.expected).toBeGreaterThan(0.6);
  expect(dip!.found).toBeLessThan(dip!.expected);
  expect(Math.abs(ripple!.found / ripple!.expected - 1)).toBeLessThan(0.1);
  const swinging = simulate(step!.deck(without), { files: CHIP_FILES });
  expect(loopOf(buckOf(without)).margin).toBeLessThan(0);
  expect(step!.compare(swinging, without)[1]!.found).toBeGreaterThan(3 * dip!.found);
});
