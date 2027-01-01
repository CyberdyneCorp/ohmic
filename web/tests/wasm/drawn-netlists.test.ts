/** Netlists become drawings, and those the same netlists again, in the real simulator. */

import { beforeAll, describe, expect, test } from "vitest";
import type { ElementText, NetlistDocument, NetlistOutline, SchematicDocument, SimulationResult } from "../../src/contracts";
import { EXAMPLES } from "../../src/examples/decks";
import { SCHEMATIC_EXAMPLES } from "../../src/schematic/examples";
import { drawOutline } from "../../src/schematic/layout";
import { findCollisions } from "../../src/schematic/layout/measure";
import { randomNumbers } from "../../src/schematic/layout/place";
import { wordsOf } from "../../src/schematic/layout/words";
import { GATES_TEXT } from "../../src/schematic/model/gates";
import { generateNetlist } from "../../src/schematic/model/netlist";
import { parseSchematic, readSchematic } from "../../src/schematic/model/read";
import { loadWasm, request, simulate } from "./load";

let wasm: Awaited<ReturnType<typeof loadWasm>>;

beforeAll(async () => {
  wasm = await loadWasm();
});

type Files = NetlistDocument["files"];
const outlineOf = (text: string, files: Files = {}): NetlistOutline => wasm.outline(request(text, { files }));

/** What an element says, whatever the order of its options and the spaces. */
function meaning({ name, pieces, nodes, model }: ElementText): string {
  const own = pieces.map((piece, index) => (index === 0 ? piece.slice(name.length) : piece));
  // `sin ( 0 1 1k )` is `sin(0 1 1k)`, and micro has two letters.
  const plain = own.map((piece) => piece.replace(/(\w)\s+\(/g, "$1(").replace(/\(\s+/g, "(").replace(/\s+\)/g, ")"));
  const words = plain.flatMap((piece) => wordsOf(piece.replace(/\s*=\s*/g, "=").replaceAll("µ", "u")));
  const options = words.map((word) => word.toLowerCase()).filter((word) => word !== "dc");
  // A source without a value has 0 V.
  if (/^[vi]/i.test(name) && options.length === 0) options.push("0");
  const ports = nodes.map((node) => (node.name === "gnd" ? "0" : node.name)).join(" ");
  return `${name.toLowerCase()} (${ports}) ${model ?? ""} ${options.sort().join(" ")}`;
}

const isSave = (line: string): boolean => /^\.save\s/i.test(line);
const statements = ({ rest }: NetlistOutline): string[] =>
  rest.filter((line) => line.trim() !== "" && !line.startsWith("*") && !isSave(line));
const signals = ({ rest }: NetlistOutline): string[] =>
  rest.filter(isSave).flatMap((line) => wordsOf(line.toLowerCase()).slice(1));

/** Reading a saved drawing gives wires new ids. */
const withoutIds = ({ wires, ...document }: SchematicDocument) => ({
  ...document,
  wires: wires.map(({ from, to }) => JSON.stringify([from, to])).sort(),
});

interface Options {
  /** The drawing before. */
  old?: SchematicDocument;
  /** Random circuits may be nonsense, such as a source with both ends together. */
  isRandom?: boolean;
  files?: Files;
}

/** Draws a netlist and returns the netlist of the drawing. */
function thereAndBack(text: string, { old, isRandom = false, files }: Options = {}): string {
  const before = outlineOf(text, files);
  expect(before.diagnostics.filter(({ severity }) => severity === "error")).toEqual([]);
  const { document } = drawOutline(before, old, files);
  expect(withoutIds(parseSchematic(JSON.stringify(document)))).toEqual(withoutIds(document));
  const { text: again, files: own, problems } = generateNetlist(document);
  if (!isRandom) expect(problems.filter(({ severity }) => severity === "error")).toEqual([]);
  const after = outlineOf(again, { ...files, ...own });
  expect(after.title).toBe(before.title);
  expect(after.elements.map(meaning).sort()).toEqual(before.elements.map(meaning).sort());
  expect(statements(after).sort()).toEqual(statements(before).sort());
  expect(signals(after)).toEqual(signals(before));
  expect(after.hidden).toEqual(before.hidden);
  return again;
}

function compare(before: SimulationResult, after: SimulationResult): void {
  expect(after.status).toBe(before.status);
  expect(after.sets.map(({ name }) => name)).toEqual(before.sets.map(({ name }) => name));
  before.sets.forEach((set, index) => {
    const waves = new Map(after.sets[index]?.waves.map((wave) => [wave.name, wave]));
    for (const { name, real } of set.waves) {
      const other = waves.get(name)?.real ?? new Float64Array();
      expect(other.length, name).toBe(real.length);
      const peak = real.reduce((most, value) => Math.max(most, Number.isFinite(value) ? Math.abs(value) : 0), 1e-9);
      // Some results have no number at all, such as a division by zero.
      const between = (a: number, b: number) => (Object.is(a, b) ? 0 : Math.abs(a - b));
      const apart = real.reduce((most, value, at) => Math.max(most, between(value, other[at] ?? NaN)), 0);
      expect(apart / peak, name).toBeLessThan(1e-5);
    }
  });
  const measured = ({ points }: SimulationResult) =>
    points.flatMap(({ analyses }) => analyses.flatMap(({ measurements }) => measurements));
  const [old, own] = [measured(before), measured(after)];
  expect(own.map(({ name }) => name)).toEqual(old.map(({ name }) => name));
  own.forEach(({ value }, index) => {
    const wanted = old[index]?.value ?? null;
    if (wanted === null || value === null) expect(value).toBe(wanted);
    else expect(Math.abs(value - wanted)).toBeLessThanOrEqual(1e-4 * Math.abs(wanted) + 1e-15);
  });
}

const PAGE_DECKS = EXAMPLES.flatMap(([, entries]) => entries.map(({ path, netlist }) => [path, netlist] as const));

describe("the examples of the page", () => {
  test.each(PAGE_DECKS)("%s stays the same circuit", { timeout: 120_000 }, (_, { text, files }) => {
    const again = thereAndBack(text, { files });
    compare(simulate(text, { files }), simulate(again, { files }));
  });
});

describe("the netlists of drawings", () => {
  test.each(SCHEMATIC_EXAMPLES)("$id gives the same netlist", { timeout: 60_000 }, ({ document }) => {
    const { text, files } = generateNetlist(document);
    const again = thereAndBack(text, { files });
    const lines = (netlist: string) => netlist.split("\n").filter((line) => line !== "");
    expect(lines(again).sort()).toEqual(lines(text).sort());
  });
});

describe("digital parts", () => {
  const source = `module mix #(parameter n = 2) (input [n-1:0] a, input en, output [n:0] y);
    assign y = en ? a + 1 : 0;
endmodule`;
  const deck = (...lines: string[]) => ["Digital", '.hdl "mix.v"', "V1 in 0 pulse(0 5 1u 1n 1n 1u 2u)", ...lines, "R1 s2 0 1k", ".tran 10n 5u", ".end"].join("\n");
  const kindsOf = (text: string, files: Files) =>
    drawOutline(outlineOf(text, files), undefined, files).document.components.flatMap(({ kind, name }) => (/^n/i.test(name) ? [kind] : []));
  const files = { "mix.v": source };

  test("a module in a file becomes a part with its ports as pins, and back", () => {
    const text = deck("N1 [0 in] in s2 s1 s0 mix vhigh=3.3", "N2 in 0 in 0 q3 q2 q1 q0 mix n=3", "R2 q0 0 1k");
    const { document } = drawOutline(outlineOf(text, files), undefined, files);
    const [first, second] = document.components.filter(({ kind }) => kind === "module");
    expect(first?.values).toMatchObject({ module: "mix", file: "mix.v", source, vhigh: "3.3", vlow: "0", more: "" });
    expect(second?.values).toMatchObject({ more: "n=3" });
    expect(document.directives).not.toContain(".hdl");
    const { text: again, files: own, problems } = generateNetlist(document);
    expect(problems.filter(({ severity }) => severity === "error")).toEqual([]);
    expect(own).toEqual(files);
    compare(simulate(text, { files }), simulate(again, { files: own }));
  });

  test("upper case in the netlist does not matter", () => {
    const text = deck("N1 in 0 in 0 s2 s1 s0 MIX N=3");
    const four = { "mix.v": source.replace("[n:0] y", "[n-1:0] y") };
    const { document } = drawOutline(outlineOf(text, four), undefined, four);
    expect(document.components.find(({ kind }) => kind === "module")?.values).toMatchObject({ module: "mix", more: "N=3" });
    const { text: again, files: own } = generateNetlist(document);
    compare(simulate(text, { files: four }), simulate(again, { files: own }));
  });

  test("a gate keeps its delay to the last digit", () => {
    const gates = { "gates.v": GATES_TEXT };
    const delays = ["1500", "1234567", "12345678"];
    const text = deck(...delays.map((delay, index) => `N${index} in y${index} inverter delay=${delay}`)).replace("mix.v", "gates.v");
    expect(kindsOf(text, gates)).toEqual(["inverter", "module", "module"]);
    const again = thereAndBack(text, { files: gates });
    for (const delay of delays) expect(again).toContain(`delay=${delay}`);
  });

  test("a module whose ports cannot be told stays a block, and so do the gates of another file", () => {
    const odd = { "mix.v": source.replace("[n-1:0] a", "[wide(n)-1:0] a") };
    expect(kindsOf(deck("N1 in in in s2 s1 s0 mix"), files)).toEqual(["module"]);
    const text = deck("N1 in in in s2 s1 s0 mix");
    const { elements, ...outline } = outlineOf(text, files);
    const { document } = drawOutline({ ...outline, elements }, undefined, odd);
    expect(document.components.find(({ name }) => name === "N1")?.kind).toBe("block");
    expect(document.directives).toContain('.hdl "mix.v"');
    const own = { "mix.v": "module inverter(input a, output y); assign y = ~a; endmodule" };
    expect(kindsOf(deck("N1 in s2 inverter"), own)).toEqual(["module"]);
  });

  test("delays and levels can be expressions", () => {
    const { values: _, ...inverter } = SCHEMATIC_EXAMPLES.flatMap(({ document }) => document.components).find(({ kind }) => kind === "inverter")!;
    const parts = [
      { ...inverter, name: "N1", at: { x: 10, y: 0 }, values: { delay: "{td*2}", vhigh: "5", vlow: "0" } },
      { ...inverter, id: "v", kind: "voltage-source" as const, name: "V1", at: { x: 0, y: 0 }, rotation: 90 as const, values: { wave: "pulse", delay: "150n", rise: "1n", fall: "1n", width: "1u", period: "2u" } },
      { ...inverter, id: "g", kind: "ground" as const, name: "0", at: { x: 0, y: 4 }, values: {} },
      { ...inverter, id: "r", kind: "resistor" as const, name: "R1", at: { x: 14, y: 0 }, values: { value: "1k" } },
      { ...inverter, id: "h", kind: "ground" as const, name: "0", at: { x: 18, y: 0 }, values: {} },
      { ...inverter, id: "o", kind: "label" as const, name: "out", at: { x: 14, y: 0 }, values: {} },
    ];
    const document = readSchematic({
      ...{ version: 3, title: "Delay", components: parts, wires: [{ from: { x: 0, y: 0 }, to: { x: 10, y: 0 } }] },
      directives: ".param td=50n\n.tran 1n 300n\n.meas tran fall when v(out)=2.5 fall=1",
    });
    const { text, files: own, problems } = generateNetlist(document);
    expect(problems).toEqual([]);
    expect(text).toContain("inverter delay={(td*2)*1e12}");
    const [measured] = simulate(text, { files: own }).points.flatMap(({ analyses }) => analyses.flatMap(({ measurements }) => measurements));
    expect(Math.abs((measured?.value ?? NaN) - 250.5e-9)).toBeLessThan(1.5e-9);
    const drawn = drawOutline(outlineOf(text, own), document, own).document;
    expect(drawn.components.find(({ kind }) => kind === "inverter")?.values["delay"]).toBe("{td*2}");
  });
});

/** Each has something that a drawing could change without a word. */
const HARD: [what: string, lines: string[]][] = [
  ["names with signs", ["V1 a/b 0 1", "R/2 a/b c.d 1k", "R.3 c.d n+ 1k", "R-4 n+ 0 1", "R5 net[0] n+ 1", "R6 net[0] 0 1"]],
  ["nodes called like those of the editor", ["V1 r1_b 0 1", "R1 r1_b q 1k", "R2 q r1_a 1k", "R3 r1_a 0 1k"]],
  ["models called like those of the editor", ["V1 a 0 1", "R1 a b 1k", "Q1 b b 0 npn_1", ".model npn_1 npn(bf=33)"]],
  ["a meter that something else needs", ["V1 a 0 1", "V_r1 a r1_a_i 0", "R1 r1_a_i 0 1k", "B1 z 0 v=i(v_r1)*1k", "R2 z 0 1", ".save i(v_r1) v(z)"]],
  ["a subcircuit called like the op-amp", ["V1 a 0 1", "X1 a b b opamp", "R1 b 0 1k", ".subckt opamp p n o", "E1 o 0 p n 1e5", ".ends"]],
  ["ground called gnd", ["V1 a GND 1", "R1 a b 1k", "R2 b gnd 1k", "C1 b 0 1n"]],
  ["letters that only we would take for the same", ["V1 Я 0 1", "R1 Я я 1k", "R2 я 0 2k", "RЖ AbЯ 0 1k", "Rж abЯ Я 1"]],
  ["three coupled coils", ["V1 a 0 1", "R0 a c 1", "L1 c 0 1m", "L2 b 0 1m", "L3 d 0 1m", "R1 b 0 1", "R2 d 0 1", "K1 L1 L2 L3 0.9"]],
];

describe("netlists that are hard to keep", () => {
  test.each(HARD)("%s", { timeout: 60_000 }, (_, lines) => {
    const text = ["Hard", ...lines, ".op", ".end"].join("\n");
    compare(simulate(text), simulate(thereAndBack(text)));
  });
});

const TAILS: [prefix: string, nodes: number, tails: string[]][] = [
  ["R", 2, ["1k", "{r1*2}", "4.7k tc=1m,2u", "r=2k", "1k m=2"]],
  ["C", 2, ["100n", "1u ic=1", "c={cc}", "10p"]],
  ["L", 2, ["1m", "10u ic=1m"]],
  ["V", 2, ["5", "dc 1 ac 1", "sin(0 1 1k)", "pulse(0 1 0 1n 1n 1u 2u)", "pwl(0 0 1u 1)", ""]],
  ["I", 2, ["1m", "dc 1u ac 1 90", "sin (0 1m 1k) ac 1", "exp(0 1m 1u 1u)"]],
  ["D", 2, ["dx", "dx 2", "dx area=2"]],
  ["Q", 3, ["qn", "qp 2"]],
  ["Q", 4, ["qn"]],
  ["M", 4, ["mn w=10u l=1u", "mp l = 1u w=20u m=2", "mn"]],
  ["J", 3, ["jn"]],
  ["S", 4, ["sx"]],
  ["E", 4, ["10"]],
  ["G", 4, ["1m"]],
  ["B", 2, ["i=v(vcc)*1u", "v={2*v(vcc, 0)}"]],
  ["T", 4, ["z0=50 td=1n"]],
  ["X", 3, ["part", "part g=2"]],
];

function randomNetlist(count: number, seed: number): string {
  const random = randomNumbers(seed);
  const pick = <Kind>(from: Kind[]): Kind => from[Math.floor(random() * from.length)] as Kind;
  const node = () => pick(["0", "vcc", ...Array.from({ length: count }, (_, at) => `n${(at >> 1) + 1}`)]);
  const lines = Array.from({ length: count }, (_, index) => {
    const [prefix, nodes, tails] = pick(TAILS);
    const ports = Array.from({ length: nodes }, node);
    return `${prefix}${index} ${ports.join(" ")} ${pick(tails)}`;
  });
  return [
    `Random ${seed}`,
    "Vcc vcc 0 12",
    ...lines,
    ".param r1=1k cc=1n",
    ".model dx d(is=1e-14)",
    ".model qn npn(bf=100)",
    ".model qp pnp(bf=50)",
    ".model mn nmos(vto=1)",
    ".model mp pmos(vto=-1)",
    ".model jn njf(vto=-2)",
    ".model sx sw(vt=1 vh=0.1)",
    ".subckt part a b out g=1",
    "R1 a out 1k",
    "E1 b 0 a out {g}",
    ".ends",
    ".op",
    ".end",
  ].join("\n");
}

describe("random circuits", () => {
  test.each(Array.from({ length: 60 }, (_, seed) => seed))("number %i", { timeout: 60_000 }, (seed) => {
    const text = randomNetlist(4 + ((seed * 7) % 45), seed);
    // Some have a node that no element connects to.
    if (outlineOf(text).diagnostics.some(({ severity }) => severity === "error")) return;
    const [before, after] = [simulate(text), simulate(thereAndBack(text, { isRandom: true }))];
    // Many of them have no solution, which must stay so.
    expect(after.status).toBe(before.status);
    if (before.points.every(({ error }) => error === null)) compare(before, after);
  });
});

describe("drawings", () => {
  test.each(PAGE_DECKS)("nothing covers anything in %s", { timeout: 60_000 }, (_, { text, files }) => {
    const { document } = drawOutline(outlineOf(text, files), undefined, files);
    expect(findCollisions(document).map(({ names }) => names.join(" on "))).toEqual([]);
  });
});

/** The kinds that are no part of the circuit. */
const MARKS = ["ground", "label", "voltage-probe", "current-probe"];
const places = ({ components }: SchematicDocument) =>
  new Map(
    components
      .filter(({ kind }) => !MARKS.includes(kind))
      .map(({ name, at, rotation, mirrored }) => [name, { at, rotation, mirrored }]),
  );
const isElementLine = (line: string, index: number) => index > 0 && /^[a-z]/i.test(line);

describe("changes of a netlist", () => {
  test.each(SCHEMATIC_EXAMPLES)("nothing moves in $id without one", ({ document }) => {
    const { text, files } = generateNetlist(document);
    const again = drawOutline(outlineOf(text, files), document, files);
    expect(again.isChange).toBe(true);
    const placed = ({ components, wires }: SchematicDocument) =>
      [...components, ...wires].map((one) => JSON.stringify({ ...one, id: "", values: {} })).sort();
    expect(placed(again.document)).toEqual(placed(document));
  });

  test.each(SCHEMATIC_EXAMPLES)("$id keeps its places when lines come and go", { timeout: 60_000 }, ({ document }) => {
    const { text: written, files } = generateNetlist(document);
    const lines = written.split("\n");
    const wired = lines.find((line, index) => isElementLine(line, index) && / 0( |$)/.test(line)) ?? "";
    const node = wired.split(" ").slice(1, 3).find((name) => name !== "0") ?? "";
    const first = lines.findIndex(isElementLine);
    const added = ["Radded added 0 1k", `Cadded ${node} added 1n`];
    const versions = [
      [...lines.slice(0, first), ...added, ...lines.slice(first)],
      lines.filter((line) => line !== wired),
      lines.flatMap((line) => (line === wired ? [line.replace(` ${node} `, " moved "), `Rmoved moved ${node} 1`] : [line])),
    ];
    const old = places(document);
    for (const text of versions.map((version) => version.join("\n"))) {
      const outline = outlineOf(text, files);
      // Without the line, a current that is asked for may not be there.
      if (outline.diagnostics.some(({ severity }) => severity === "error")) continue;
      thereAndBack(text, { old: document, files });
      const { document: changed, isChange } = drawOutline(outline, document, files);
      expect(isChange).toBe(true);
      const moved = [...places(changed)].filter(([name, place]) => {
        const before = old.get(name);
        return before && JSON.stringify(before) !== JSON.stringify(place);
      });
      // One part may touch another one that is somewhere else now.
      expect(moved.length).toBeLessThanOrEqual(1);
    }
  });

  test("another circuit is drawn anew", () => {
    const [one, other] = [SCHEMATIC_EXAMPLES[0], SCHEMATIC_EXAMPLES.find(({ id }) => id === "led-flasher")];
    if (!one || !other) throw new Error("there are too few examples");
    expect(drawOutline(outlineOf(generateNetlist(other.document).text), one.document).isChange).toBe(false);
  });
});
