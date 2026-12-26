import { describe, expect, test } from "vitest";
import type { SchematicDocument } from "../../contracts";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { DOWN, draw, ground, part, voltage } from "../examples/draw";
import { type Box, bodyOf, overlap } from "../model/geometry";
import { probedSignals, readCircuit } from "../model/netlist";
import { arrange } from "./arrange";
import { boxOfWords, flagBox } from "./labels";
import { readingBox } from "./parts";
import { probeWords } from "./probes";

interface Thing {
  name: string;
  box: Box;
}

/**
 * Everything that covers something else, as pairs of names. `later` is written over all
 * values of parts and probes when the time has changed. The plates of nets rather stay on
 * their wires than have this room.
 */
function collisions(document: SchematicDocument, show: (signal: string) => string, later?: string): string[] {
  const circuit = readCircuit(document);
  const { components, wires } = document;
  const probes = components.filter(({ kind }) => kind.endsWith("probe"));
  const signals = new Map(
    probes.map((probe) => {
      const alone = { ...circuit, document: { ...document, components: [probe] } };
      return [probe.id, probedSignals(alone)[0] ?? ""];
    }),
  );
  const { words, readings } = arrange(circuit, signals, show);
  const texts: Thing[] = components.flatMap(({ id }) =>
    (words.get(id) ?? [])
      .map((line) => ({ ...line, text: line.signal && later ? later : line.text }))
      .map((line) => ({ name: line.text, box: boxOfWords(line) })),
  );
  const plates = readings.map((one) => ({ name: one.text, box: readingBox(one.text, one) }));
  const fixed: Thing[] = [
    // The name of an op-amp stands inside of it.
    ...components
      .filter(({ kind }) => kind !== "label" && kind !== "opamp")
      .map((one) => ({ name: `${one.kind} ${one.name}`, box: bodyOf(one) })),
    ...components
      .filter(({ kind }) => kind === "label")
      .map((one) => ({ name: `flag ${one.name}`, box: flagBox(one) })),
    ...probes.map((one) => {
      const signal = signals.get(one.id) ?? "";
      return { name: signal, box: boxOfWords(probeWords(one, later ?? signal)) };
    }),
  ];
  const lines = wires.map(({ from, to }) => ({
    name: "a wire",
    box: {
      ...{ left: Math.min(from.x, to.x) - 0.1, right: Math.max(from.x, to.x) + 0.1 },
      ...{ top: Math.min(from.y, to.y) - 0.1, bottom: Math.max(from.y, to.y) + 0.1 },
    },
  }));
  const found: string[] = [];
  const compare = (one: Thing, others: Thing[]) => {
    for (const other of others) {
      if (overlap(one.box, other.box) > 0.1) found.push(`${one.name} on ${other.name}`);
    }
  };
  texts.forEach((one, index) => compare(one, [...texts.slice(index + 1), ...plates, ...fixed, ...lines]));
  // The voltage of a net stands on a wire of that net.
  plates.forEach((one, index) => compare(one, [...plates.slice(index + 1), ...fixed]));
  return found;
}

/** The simulator knows the currents of voltage sources and inductors. */
const values = (signal: string) =>
  signal.startsWith("v(") ? "12.0 V" : /^i\([vl]/.test(signal) ? "-12.3 mA" : "";

describe("no words cover anything", () => {
  test.each(SCHEMATIC_EXAMPLES)("$id", ({ document }) => {
    expect(collisions(document, () => "")).toEqual([]);
    expect(collisions(document, values)).toEqual([]);
    const short = (signal: string) => (values(signal) === "" ? "" : "0 V");
    expect(collisions(document, short, "-88.8 mV")).toEqual([]);
  });

  test("in a non-inverting amplifier with its resistor above the op-amp", () => {
    const parts = [
      part("voltage-source", "V1", -6, 2),
      part("opamp", "X1", 0, 0),
      part("resistor", "R1", -5, 0, { value: "2.2k" }),
      part("resistor", "R2", 1, -4, { value: "10k" }),
      part("resistor", "R3", 7, 1, { value: "2.2k" }, DOWN),
      ...[ground(-6, 6), ground(-5, 0), ground(7, 5), voltage(7, 1)],
    ];
    const lines = [
      [-6, 2, 0, 2],
      [-1, 0, 0, 0],
      [0, 0, 0, -4, 1, -4],
      [5, -4, 5, 1, 7, 1],
    ];
    const { document } = draw("t", "T", "", [], parts, lines);
    expect(collisions(document, values)).toEqual([]);
  });
});

test("names and values of parts stay where they are when results arrive", () => {
  for (const { document } of SCHEMATIC_EXAMPLES) {
    const circuit = readCircuit(document);
    const before = arrange(circuit, new Map(), () => "").words;
    const after = arrange(circuit, new Map(), values).words;
    for (const [id, words] of before) expect(after.get(id)?.slice(0, words.length)).toEqual(words);
  }
});
