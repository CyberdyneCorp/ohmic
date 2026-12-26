/** Keeps the recorded results of the page equal to what the simulator gives now. */

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, expect, test } from "vitest";
import type { SimulationResult, Waveform, WaveformSet } from "../../src/contracts";
import { ANALYSES, stage } from "../../src/site/demos/analyses";
import { CHECK_DECKS, CHECKS } from "../../src/site/demos/checks";
import { CIRCUITS } from "../../src/site/demos/circuits";
import { CURVES } from "../../src/site/demos/curves";
import { CENTRE, inverterDeck, LOAD, mixedDeck, portsDeck, sweepDeck } from "../../src/site/demos/more";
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
  ...Object.entries(CHECK_DECKS),
]) as Record<RecordingName, string>;

/** Rows of a recording. More would not show on a screen. */
const MOST_ROWS = 700;

beforeAll(loadWasm);

/** Keeps what the page shows: the requested signals, in fewer rows and five digits. */
function thin(name: string, { currents: _none, ...result }: SimulationResult): Omit<SimulationResult, "currents"> {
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
  const result = simulate(DECKS[name]);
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
