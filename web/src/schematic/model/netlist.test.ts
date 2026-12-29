import { describe, expect, test } from "vitest";
import type { ComponentKind, SchematicDocument } from "../../contracts";
import { emptySchematic } from "../../contracts";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { current, DOWN, ground, label, part, voltage } from "../examples/draw";
import { CATALOGUE } from "./catalogue";
import { generateNetlist } from "./netlist";
import { drawing } from "./testing";

const lines = (document: SchematicDocument) => generateNetlist(document).text.split("\n");
const statement = (document: SchematicDocument, name: string) =>
  lines(document).find((line) => line.startsWith(`${name} `));
const messages = (document: SchematicDocument) =>
  generateNetlist(document).problems.map(({ message }) => message);

/** One part alone, whose nodes have the names of its pins. */
const alone = (kind: ComponentKind, name: string, values = {}) =>
  drawing([part(kind, name, 0, 0, values)]);

/** 5 V across R1, without a mistake. */
const source = part("voltage-source", "V1", 0, 0);
const load = part("resistor", "R1", 0, 0, {}, DOWN);
const complete = [part("voltage-source", "V1", -5, 0), load, ground(0, 4)];
const loop = [
  [-5, 0, 0, 0],
  [-5, 4, 0, 4],
];

describe("statements", () => {
  test.each<[ComponentKind, string, Record<string, string>, string]>([
    ["resistor", "R1", { value: "4.7k" }, "R1 r1_a r1_b 4.7k"],
    ["capacitor", "C1", { value: "10µ", ic: "2" }, "C1 c1_a c1_b 10u ic=2"],
    ["inductor", "L1", { value: "1m" }, "L1 l1_a l1_b 1m"],
    ["voltage-source", "V1", { value: "5", ac: "1" }, "V1 v1_plus v1_minus dc 5 ac 1"],
    [
      "current-source",
      "I1",
      { wave: "sine", offset: "1", amplitude: "2", frequency: "3" },
      "I1 i1_from i1_to sin(1 2 3)",
    ],
    [
      "voltage-source",
      "V1",
      { wave: "pwl", points: "0 0 1 1" },
      "V1 v1_plus v1_minus pwl(0 0 1 1)",
    ],
    [
      "voltage-source",
      "V1",
      { wave: "custom", custom: "am(1 1 1 1 1)" },
      "V1 v1_plus v1_minus am(1 1 1 1 1)",
    ],
    ["switch", "S1", {}, "S1 s1_a s1_b s1_on s1_ref switch_1"],
    ["diode", "D1", {}, "D1 d1_anode d1_cathode diode_1"],
    ["zener", "D1", {}, "D1 d1_anode d1_cathode zener_1"],
    ["led", "D1", {}, "D1 d1_anode d1_cathode led_1"],
    ["npn", "Q1", {}, "Q1 q1_c q1_b q1_e npn_1"],
    ["pnp", "Q1", { model: "mine" }, "Q1 q1_c q1_b q1_e mine"],
    ["nmos", "M1", { w: "10u", l: "2u" }, "M1 m1_d m1_g m1_s m1_s nmos_1 w=10u l=2u"],
    ["pmos", "M1", {}, "M1 m1_d m1_g m1_s m1_s pmos_1 w=100u l=1u"],
    ["njf", "J1", {}, "J1 j1_d j1_g j1_s njf_1"],
    ["pjf", "J1", {}, "J1 j1_d j1_g j1_s pjf_1"],
  ])("%s", (kind, name, values, expected) => {
    expect(statement(alone(kind, name, values), name)).toBe(expected);
  });

  test("a pulse has all seven numbers", () => {
    const pulse = {
      wave: "pulse",
      low: "1",
      high: "2",
      delay: "3",
      rise: "4",
      fall: "5",
      width: "6",
      period: "7",
    };
    expect(statement(alone("voltage-source", "V1", pulse), "V1")).toContain("pulse(1 2 3 4 5 6 7)");
  });

  test("a potentiometer is two resistors that are never zero", () => {
    const at = (position: string, value = "10k") => {
      const text = lines(alone("potentiometer", "RV1", { position, value }));
      return text.filter((line) => line.startsWith("RV1"));
    };
    expect(at("25")).toEqual(["RV1a rv1_a rv1_wiper 2500", "RV1b rv1_wiper rv1_b 7500"]);
    expect(at("0")[0]).toBe("RV1a rv1_a rv1_wiper 0.001");
    expect(at("50", "{r}")[1]).toBe("RV1b rv1_wiper rv1_b {max((r)*0.5, 0.001)}");
  });

  test("coupled inductors are three elements", () => {
    expect(lines(alone("transformer", "K1", { coupling: "0.5" })).slice(2, 5)).toEqual([
      "LK1p k1_p1 k1_p2 10m",
      "LK1s k1_s1 k1_s2 10m",
      "K1 LK1p LK1s 0.5",
    ]);
  });

  test("op-amps share one subcircuit", () => {
    const text = lines(
      drawing([part("opamp", "X1", 0, 0), part("opamp", "X2", 0, 20, { gain: "10" })]),
    );
    expect(text.filter((line) => line.startsWith(".subckt"))).toHaveLength(1);
    // Other simulators do not know this name in expressions.
    expect(text.join("\n")).not.toMatch(/\bpi\b/);
    expect(text).toContain(
      "X2 x2_plus x2_minus x2_out opamp gain=10 gbw=1meg slew=500k vp=15 vn=-15 rout=75",
    );
  });

  test("equal models are written once", () => {
    const diodes = [
      part("diode", "D1", 0, 0),
      part("diode", "D2", 0, 5),
      part("diode", "D3", 0, 10, { rs: "2" }),
    ];
    const text = lines(drawing(diodes));
    expect(text.filter((line) => line.startsWith(".model"))).toHaveLength(2);
    expect(text).toContain("D2 d2_anode d2_cathode diode_1");
    expect(text).toContain("D3 d3_anode d3_cathode diode_2");
  });

  test("text stays on its line", () => {
    const document = {
      ...alone("resistor", "R1", { value: "1k\n.include secret" }),
      title: "A\nB",
    };
    expect(lines(document)[0]).toBe("A B");
    expect(statement(document, "R1")).toBe("R1 r1_a r1_b 1k .include secret");
  });
});

describe("node names", () => {
  const nodes = (document: SchematicDocument) => generateNetlist(document).nodes;

  test("come from labels, then from the most telling pin", () => {
    const parts = [part("resistor", "R1", 0, 0), part("npn", "Q1", 4, 0)];
    expect(nodes(drawing(parts))["c1"]).toEqual({ a: "r1_a", b: "r1_b" });
    const collector = [part("resistor", "R1", 3, -2), part("npn", "Q1", 0, 0)];
    expect(nodes(drawing(collector))["c1"]?.["a"]).toBe("q1_c");
    expect(nodes(drawing([...collector, label("Load", 3, -2)]))["c1"]?.["a"]).toBe("load");
  });

  test("stay the same when parts are added", () => {
    const before = nodes(drawing(complete, loop));
    const after = nodes(drawing([...complete, part("capacitor", "C1", 0, 0)], loop));
    expect(after).toMatchObject(before);
  });

  test("do not collide with labels", () => {
    const parts = [
      part("resistor", "R1", 0, 0),
      part("resistor", "R2", 10, 0),
      label("r1_a", 14, 0),
    ];
    expect(nodes(drawing(parts))).toMatchObject({ c1: { a: "r1_a_2" }, c2: { b: "r1_a" } });
  });
});

describe("probes", () => {
  test("become .save, in the order of the drawing", () => {
    const parts = [...complete, voltage(-2, 0), current(0, 0), current(-5, 0), voltage(-3, 0)];
    const text = lines(drawing(parts, loop, [".op"]));
    expect(text).toContain(".save v(v1_plus) i(v_r1) i(v1)");
    expect(text).toContain("V_r1 v1_plus r1_a_i 0");
    expect(text).toContain("R1 r1_a_i 0 1k");
    expect(text.indexOf(".op")).toBeLessThan(text.length - 3);
  });

  test("name the pin of parts with more pins, and measure once", () => {
    const parts = [part("npn", "Q1", 0, 0), current(3, -2), current(3, -2)];
    const text = lines(drawing(parts));
    expect(text.filter((line) => line.startsWith("V_"))).toEqual(["V_q1_c q1_c q1_c_i 0"]);
    expect(text).toContain(".save i(v_q1_c)");
  });

  test("keep the node between source and part apart from every other net", () => {
    const other = [part("resistor", "R2", 20, 0, {}, DOWN), label("r1_a_i", 20, 0), ground(20, 4)];
    const document = drawing([...complete, current(0, 0), ...other], loop);
    const text = lines(document);
    expect(text).toContain("V_r1 v1_plus r1_a_i_2 0");
    expect(text).toContain("R1 r1_a_i_2 0 1k");
    expect(text).toContain("R2 r1_a_i 0 1k");
  });

  test("on ground and on nothing save nothing", () => {
    const document = drawing([...complete, voltage(0, 4), voltage(30, 30), current(30, 30)], loop);
    expect(generateNetlist(document).text).not.toContain(".save");
    expect(messages(document)).toEqual([
      "A current probe must sit on the pin of exactly one part",
      "A voltage probe touches nothing",
    ]);
  });

  test("between two parts would be unclear", () => {
    const parts = [part("resistor", "R1", 0, 0), part("resistor", "R2", 4, 0), current(4, 0)];
    expect(messages(drawing(parts))).toContain(
      "A current probe must sit on the pin of exactly one part",
    );
  });
});

describe("problems", () => {
  const problems = (document: SchematicDocument) => generateNetlist(document).problems;

  test("none in a good drawing, and none in an empty one", () => {
    expect(problems(drawing(complete, loop))).toEqual([]);
    expect(generateNetlist(emptySchematic())).toEqual({
      text: "Untitled circuit\n\n\n.end\n",
      files: {},
      nodes: {},
      origins: [null, null],
      problems: [],
    });
  });

  test("an open pin is marked where it is", () => {
    const document = drawing([...complete, part("capacitor", "C1", 0, 0)], loop);
    expect(problems(document)).toEqual([
      { severity: "warning", message: "C1: pin b is open", component: "c4", pin: "b" },
    ]);
    const named = drawing([...complete, part("capacitor", "C1", 0, 0), label("x", 4, 0)], loop);
    expect(problems(named)).toEqual([]);
    const watched = drawing([...complete, part("capacitor", "C1", 0, 0), current(4, 0)], loop);
    expect(problems(watched)).toHaveLength(1);
  });

  test("a missing ground is an error", () => {
    const document = drawing(complete.slice(0, 2), loop);
    expect(problems(document)).toEqual([
      expect.objectContaining({ severity: "error", component: null }),
    ]);
    expect(messages(document)[0]).toContain("no ground");
  });

  test("a test bench without pins needs no ground", () => {
    const bench = part("block", "N1", 0, 0, { statement: "$1 bench", pins: "" });
    expect(messages(drawing([bench]))).toEqual([]);
    expect(messages(drawing([bench, ...complete.slice(0, 2)], loop))[0]).toContain("no ground");
  });

  test("an island without a way to ground is an error, once", () => {
    const island = [part("resistor", "R8", 20, 0), part("resistor", "R9", 20, 0)];
    expect(messages(drawing([...complete, ...island], loop))).toEqual([
      "R8 and what it is connected to have no way to ground",
    ]);
  });

  test("a transformer separates its sides", () => {
    const transformer = [part("transformer", "K1", 0, 0), part("resistor", "R2", 4, 0, {}, DOWN)];
    const document = drawing([...complete, ...transformer], loop);
    expect(messages(document)).toEqual(["K1 and what it is connected to have no way to ground"]);
    expect(messages(drawing([...complete, ...transformer, ground(4, 4)], loop))).toEqual([]);
  });

  test("a shorted source is an error, a shorted resistor a warning", () => {
    const short = [[-5, 0, -5, 4]];
    const document = drawing(
      [source, ground(0, 4), part("resistor", "R1", 0, 0, {}, DOWN)],
      [[0, 0, 2, 0, 2, 4, 0, 4]],
    );
    expect(problems(document)).toEqual([
      { severity: "error", message: "V1 is shorted: both ends are connected", component: "c1" },
      expect.objectContaining({ severity: "warning", component: "c3" }),
    ]);
    expect(messages(drawing(complete, [...loop, ...short]))).toContain(
      "V1 is shorted: both ends are connected",
    );
  });

  test("two voltage sources across the same nodes are an error", () => {
    const parts = [...complete, part("voltage-source", "V2", 0, 0)];
    expect(messages(drawing(parts, loop))).toEqual([
      "V2 and V1 set the voltage of the same two nodes",
    ]);
  });

  test("names must fit and be different", () => {
    const wrong = [...complete, part("resistor", "C1", 0, 0, {}, DOWN)];
    expect(messages(drawing(wrong, loop))[0]).toContain("must start with R");
    const twice = [...complete, part("resistor", "r1", 0, 0, {}, DOWN)];
    expect(messages(drawing(twice, loop))).toEqual(["The name r1 is used twice"]);
  });

  test("values are checked", () => {
    const bad = drawing([
      source,
      part("resistor", "R1", 0, 0, { value: "4k7" }, DOWN),
      ground(0, 4),
    ]);
    expect(messages(bad)).toEqual(["R1: resistance is not a number: write 4.7k"]);
    const odd = drawing([
      source,
      part("resistor", "R1", 0, 0, { value: "1M" }, DOWN),
      ground(0, 4),
    ]);
    expect(problems(odd)).toEqual([expect.objectContaining({ severity: "warning" })]);
  });

  test("the limits of an op-amp must be in order", () => {
    const amplifier = (vp: string, vn: string) => {
      const opamp = part("opamp", "X1", 0, 0, { vp, vn });
      return messages(drawing([opamp])).filter((message) => message.includes("limit"));
    };
    const mistake = "X1: the positive limit must be above the negative limit";
    expect(amplifier("-5", "5")).toEqual([mistake]);
    expect(amplifier("5", "5")).toEqual([mistake]);
    expect(amplifier("5", "0")).toEqual([]);
    expect(amplifier("{vcc}", "5")).toEqual([]);
  });

  test("labels are checked", () => {
    const withLabels = (...labels: ReturnType<typeof label>[]) =>
      messages(drawing([...complete, ...labels], loop));
    expect(withLabels(label("a b", 0, 0))).toEqual([
      'Label "a b": spaces, commas, brackets and quotes cannot be in the name of a node',
    ]);
    expect(withLabels(label("x", 0, 0), label("y", -5, 0))).toEqual([
      "The node x has a second name, y",
    ]);
    expect(withLabels(label("x", 50, 50))).toEqual(["Label x is not connected to a part"]);
  });
});

test("examples have ids, titles and descriptions of their own", () => {
  expect(SCHEMATIC_EXAMPLES.length).toBeGreaterThanOrEqual(10);
  const unique = (key: (one: (typeof SCHEMATIC_EXAMPLES)[number]) => string) =>
    new Set(SCHEMATIC_EXAMPLES.map(key)).size;
  expect(unique(({ id }) => id)).toBe(SCHEMATIC_EXAMPLES.length);
  expect(unique(({ document }) => document.title)).toBe(SCHEMATIC_EXAMPLES.length);
});

test("the catalogue has every kind once", () => {
  expect(new Set(CATALOGUE.map(({ kind }) => kind)).size).toBe(CATALOGUE.length);
});
