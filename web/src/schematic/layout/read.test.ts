import { expect, test } from "vitest";
import type { ElementText, NetlistOutline } from "../../contracts";
import { drawOutline } from "./index";
import { planOf } from "./read";
import { wordsOf } from "./words";

/** An element with `nodes` words of nodes after its name. */
function element(text: string, nodes: number, more: Partial<ElementText> = {}): ElementText {
  const [name = ""] = text.split(" ");
  const pieces: string[] = [];
  const found: ElementText["nodes"] = [];
  let rest = text.slice(name.length);
  let before = name;
  for (let count = 0; count < nodes; count++) {
    const [, space = "", node = ""] = /^(\s+)(\S+)/.exec(rest) ?? [];
    pieces.push(before + space);
    found.push({ name: node.toLowerCase(), port: null });
    before = "";
    rest = rest.slice(space.length + node.length);
  }
  return { name, line: 1, pieces: [...pieces, rest], nodes: found, model: null, kind: null, comments: [], ...more };
}

const plan = (elements: ElementText[], rest: string[] = [], hidden: NetlistOutline["hidden"] = []) =>
  planOf({ diagnostics: [], title: "t", elements, hidden, rest });
const first = (one: ElementText, rest: string[] = []) => plan([one], rest).parts[0];

test("words keep brackets and quotes together", () => {
  expect(wordsOf("sin(0 1 {f * 2}), ac 1")).toEqual(["sin(0 1 {f * 2})", "ac", "1"]);
  expect(wordsOf("v='a, b' x=\"(\" c")).toEqual(["v='a, b'", 'x="("', "c"]);
});

test.each([
  ["R1 a 0 {r1*2}", "resistor", { value: "{r1*2}", more: "" }],
  ["R1 a 0 4.7k tc=1m", "resistor", { value: "4.7k", more: "tc=1m" }],
  ["R1 a 0 r=2k", "resistor", { value: "", more: "r=2k" }],
  ["C1 a 0 1u ic = 2", "capacitor", { value: "1u", ic: "2", more: "" }],
  ["V1 a 0 dc 1 ac 2", "voltage-source", { wave: "DC", value: "1", ac: "2" }],
  ["V1 a 0", "voltage-source", { wave: "DC", value: "0", ac: "" }],
  ["V1 a 0 SIN (0 1 1k) ac 1", "voltage-source", { wave: "sine", amplitude: "1", ac: "1" }],
  ["V1 a 0 dc 1 sin(0 1 1k 1m)", "voltage-source", { wave: "custom", custom: "dc 1 sin(0 1 1k 1m)" }],
  ["I1 a 0 pwl(0 0 1u 1)", "current-source", { wave: "pwl", points: "0 0 1u 1" }],
])("%s becomes a part with its values as written", (text, kind, values) => {
  expect(first(element(text, 2))).toMatchObject({ kind, values });
});

test("a model decides which part it is", () => {
  const model = { model: "m1", kind: "pnp" };
  expect(first(element("Q1 c b e m1 2", 3, model))).toMatchObject({
    ...{ kind: "pnp", values: { model: "m1", more: "2" }, nodes: { c: "c", b: "b", e: "e" } },
  });
  // The symbol has no pin for the substrate.
  expect(first(element("Q1 c b e s m1", 4, model))?.kind).toBe("block");
  const channel = { model: "mn", kind: "nmos" };
  const sized = { kind: "nmos", values: { model: "mn", w: "10u", l: "1u", more: "m=2" } };
  expect(first(element("M1 d g s s mn w = 10u L=1u m=2", 4, channel))).toMatchObject(sized);
  expect(first(element("M1 d g s b mn", 4, channel))?.kind).toBe("nmos-body");
  expect(first(element("M1 d g s b mn", 4, { model: "mn", kind: "bsim4" }))?.kind).toBe("block");
});

test("everything else becomes a block that keeps its statement", () => {
  const { kind, values, nodes } = first(element("E1 o 0 a b {k$}", 4)) ?? {};
  expect({ kind, values, nodes }).toEqual({
    kind: "block",
    values: { statement: "$3 $4 $1 $2 {k$$}", pins: "in+ in- | out+ out- |  | " },
    nodes: { "out+": "o", "out-": "0", "in+": "a", "in-": "b" },
  });
});

test("models that the editor wrote become values again, unless something else needs them", () => {
  const card = ".model npn_1 npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)";
  const transistor = element("Q1 c b e npn_1", 3, { kind: "npn" });
  const alone = plan([transistor], [card]);
  expect(alone.directives).toBe("");
  expect(alone.parts[0]?.values).toMatchObject({ bf: "200", vaf: "80" });
  expect(plan([transistor], [card, ".alter npn_1"]).directives).toContain(card);
});

test("two resistors of a potentiometer become one again", () => {
  const { parts } = plan([element("RV1a a w 2500", 2), element("RV1b w b 7500", 2)]);
  expect(parts).toEqual([
    {
      ...{ kind: "potentiometer", name: "RV1", values: { value: "10k", position: "25" } },
      nodes: { a: "a", wiper: "w", b: "b" },
    },
  ]);
});

test("signals that probes can show become probes", () => {
  const elements = [element("V1 in 0 1", 2), element("V_R1 in r1_a_i 0", 2), element("R1 r1_a_i 0 1k", 2)];
  const { parts, probes, directives } = plan(elements, [".save v(in) i(v_r1)", ".save @r1[p]", ".op"]);
  // The source of 0 V was only there to measure.
  expect(parts.map(({ name, nodes }) => [name, nodes["a"] ?? nodes["plus"]])).toEqual([["V1", "in"], ["R1", "in"]]);
  expect(probes).toEqual([{ node: "in" }, { part: parts[1], pin: "a" }]);
  expect(directives).toBe(".save @r1[p]\n.op");
});

test("tells what is not in the drawing, and what moved", () => {
  const hidden = [{ name: "r9", file: null }, { name: "r8", file: "part.lib" }];
  const { notes, directives } = plan([element("R1 a 0 1k", 2, { comments: ["; the load"] })], [], hidden);
  expect(notes).toHaveLength(3);
  expect(notes.join(" ")).toMatch(/r9.*part\.lib has them: r8.*Comments/);
  expect(directives).toBe("* R1: the load");
});

test("gnd is ground, and gets a symbol instead of labels everywhere", () => {
  const outline = (ground: string): NetlistOutline => ({
    ...{ diagnostics: [], title: "Divider", hidden: [], rest: [".op"] },
    elements: [
      element(`V1 a ${ground} 1`, 2),
      element("R1 a b 1k", 2),
      element(`R2 b ${ground} 1k`, 2),
    ],
  });
  expect(drawOutline(outline("gnd")).document).toEqual(drawOutline(outline("0")).document);
});

test("a drawing that could not be opened again is refused with the reason", () => {
  const outline = (tail: string): NetlistOutline => ({
    ...{ diagnostics: [], title: "x".repeat(500), hidden: [], rest: [".op"] },
    elements: [element(`V1 a 0 ${tail}`, 2)],
  });
  const long = (points: number) => `pwl(${Array.from({ length: points }, (_, at) => `${at}u 1`).join(" ")}) r=0`;
  expect(drawOutline(outline(long(5000))).document.title).toHaveLength(500);
  expect(() => drawOutline(outline(long(150_000)))).toThrow("too long");
});
