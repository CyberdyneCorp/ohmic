import { expect, test } from "vitest";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { generateNetlist } from "./netlist";
import { parseSchematic, ReadError, readSchematic } from "./read";

const base = { version: 1, title: "t", components: [], wires: [], directives: "" };
const resistor = {
  id: "a",
  kind: "resistor",
  name: "R1",
  at: { x: 0, y: 0 },
  rotation: 0,
  mirrored: false,
  values: {},
};

test("every example survives saving", () => {
  for (const { document } of SCHEMATIC_EXAMPLES) {
    const read = parseSchematic(JSON.stringify(document));
    expect(read.components).toEqual(document.components);
    expect(generateNetlist(read).text).toBe(generateNetlist(document).text);
  }
});

test.each([
  ["no JSON", "not a saved drawing", "{"],
  ["a list", "damaged", []],
  ["another version", "version 3", { ...base, version: 3 }],
  ["no components", "no components", { ...base, components: undefined }],
  [
    "an unknown kind",
    "no component of kind",
    { ...base, components: [{ ...resistor, kind: "tube" }] },
  ],
  [
    "an unknown value",
    "no value called",
    { ...base, components: [{ ...resistor, values: { x: "1" } }] },
  ],
  [
    "a value that is no text",
    "not text",
    { ...base, components: [{ ...resistor, values: { value: 1 } }] },
  ],
  [
    "a place between",
    "not on the grid",
    { ...base, components: [{ ...resistor, at: { x: 0.5, y: 0 } }] },
  ],
  ["an odd angle", "quarter", { ...base, components: [{ ...resistor, rotation: 45 }] }],
  [
    "a slanted wire",
    "not straight",
    { ...base, wires: [{ from: { x: 0, y: 0 }, to: { x: 1, y: 1 } }] },
  ],
  ["too many wires", "more than", { ...base, wires: Array(20_001).fill({}) }],
])("%s is refused", (_name, message, data) => {
  const read = () => (typeof data === "string" ? parseSchematic(data) : readSchematic(data));
  expect(read).toThrow(ReadError);
  expect(read).toThrow(message);
});

test("a drawing of version 1 opens, and is saved as version 2", () => {
  const nets = { from: { x: 0, y: 0 }, to: { x: 4, y: 0 } };
  const document = readSchematic({ ...base, version: 1, components: [resistor], wires: [nets] });
  expect(document.version).toBe(2);
  expect(document.components).toEqual([resistor]);
  expect(readSchematic(JSON.parse(JSON.stringify(document)))).toEqual(document);
});

test("equal ids are made different", () => {
  const { components } = readSchematic({
    ...base,
    components: [resistor, { ...resistor, name: "R2" }],
  });
  expect(new Set(components.map(({ id }) => id)).size).toBe(2);
});

test("no id reaches the prototype of all objects", () => {
  for (const id of ["__proto__", "constructor", "toString"]) {
    const source = { ...resistor, id, kind: "current-source", name: "I1" };
    const ground = { ...resistor, id: "g", kind: "ground", name: "0", at: { x: 4, y: 0 } };
    const document = parseSchematic(
      JSON.stringify({ ...base, components: [source, ground, { ...resistor, id: "r" }] }),
    );
    const { text, nodes } = generateNetlist(document);
    expect(({} as Record<string, unknown>)["from"]).toBeUndefined();
    expect(text).toContain("I1 i1_from 0 dc 1m");
    expect(Object.keys(nodes)).toContain(id);
  }
});

test("a waveform in the value of a source moves to its own field", () => {
  const source = {
    ...resistor,
    kind: "voltage-source",
    name: "V1",
    values: { value: "sin(0 1 1k)" },
  };
  const document = readSchematic({ ...base, components: [source] });
  expect(generateNetlist(document).text).toContain("V1 v1_plus v1_minus sin(0 1 1k)");
});
