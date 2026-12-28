import { describe, expect, test } from "vitest";
import { DOWN, ground, label, part, voltage } from "../examples/draw";
import { shapeOf } from "./block";
import { withValue } from "./edit";
import { GATES_FILE, GATES_TEXT } from "./gates";
import { pinsOf } from "./geometry";
import { generateNetlist, readCircuit } from "./netlist";
import { drawing } from "./testing";
import { modulesIn } from "./verilog";

const counter = (name = "N1", x = 6, y = 0, values: Record<string, string> = {}) => part("module", name, x, y, values);
const source = part("voltage-source", "V1", 0, 0, {}, DOWN);
const loop = [[0, 0, 6, 0]];
const lines = (document: Parameters<typeof generateNetlist>[0]) =>
  generateNetlist(document).text.split("\n").filter((line) => /^(N|R|\.hdl|\.save)/.test(line));
const messages = (document: Parameters<typeof generateNetlist>[0]) =>
  generateNetlist(document).problems.map(({ severity, message }) => `${severity}: ${message}`);

describe("gates", () => {
  test("share one file with their modules", () => {
    const document = drawing(
      [source, ground(0, 4), part("nand", "N1", 6, 0, { delay: "2n" }), part("inverter", "N2", 14, 1, { vhigh: "3.3" }), label("a", 0, 0), label("b", 6, 2), label("out", 18, 1)],
      [...loop, [11, 1, 14, 1]],
    );
    expect(lines(document)).toEqual([
      "N1 a b n1_y nand2 delay=2000",
      "N2 n1_y out inverter delay=10000 vhigh=3.3",
      '.hdl "gates.v"',
    ]);
    expect(generateNetlist(document).files).toEqual({ [GATES_FILE]: GATES_TEXT });
    expect(messages(document)).toEqual([]);
  });

  test("every module of the file has a kind with its ports", () => {
    expect(modulesIn(GATES_TEXT)).toEqual(["inverter", "buffer", "and2", "or2", "nand2", "nor2", "xor2", "flipflop"]);
  });

  test("a file that the statements read already is not read twice", () => {
    const document = drawing([source, ground(0, 4), part("buffer", "N1", 6, 0), label("out", 10, 0)], loop, ['.hdl "gates.v"']);
    expect(generateNetlist(document).text.match(/\.hdl/g)).toHaveLength(1);
  });

  test("a delay that is no whole number of picoseconds is told", () => {
    const about = (delay: string) =>
      messages(drawing([source, ground(0, 4), part("buffer", "N1", 6, 0, { delay })], loop));
    expect(about("0.3p")).toEqual(["warning: N1: the delay becomes 0s, because gates count whole picoseconds"]);
    expect(about("1.5p")).toEqual(["warning: N1: the delay becomes 2ps, because gates count whole picoseconds"]);
    for (const exact of ["0", "1p", "10n", "4.7n", "1.234567u", "{td}"]) expect(about(exact)).toEqual([]);
  });

  test("an output that nothing needs is no mistake, but an open input is", () => {
    const document = drawing([source, ground(0, 4), part("flipflop", "N1", 6, -2)], loop);
    expect(messages(document)).toEqual(["warning: N1: pin d is open"]);
  });
});

describe("blocks with Verilog", () => {
  test("have the ports of the module as pins", () => {
    const names = (values: Record<string, string>) => shapeOf(drawing([counter("N1", 0, 0, values)]).components[0]!).pins.map(({ name, width }) => (width ? `${name}*${width}` : name));
    expect(names({})).toEqual(["clk", "q*4"]);
    expect(names({ more: "bits=2" })).toEqual(["clk", "q*2"]);
    // Netlists ignore upper case, and only the simulator knows what an expression gives.
    expect(names({ more: "BITS=2" })).toEqual(["clk", "q*2"]);
    expect(names({ more: "bits={n}" })).toEqual([]);
    expect(names({ more: "start={n}" })).toEqual(["clk", "q*4"]);
    expect(names({ vectors: "a pin for each bit" })).toEqual(["clk", "q3", "q2", "q1", "q0"]);
    const both = "module m(input [1:0] a, input a0, output y); endmodule";
    expect(names({ source: both, module: "m", vectors: "a pin for each bit" })).toEqual(["a_1", "a_0", "a0", "y"]);
    // A statement has the order of the module, whatever side a pin is at.
    expect(names({ source: "module m(output y, input a); endmodule", module: "m" })).toEqual(["y", "a"]);
  });

  test("a bus is one wire, and labels take its bits", () => {
    const document = drawing(
      [source, ground(0, 4), counter(), label("d", 16, 0), voltage(15, 0), label("d2", 20, 0), part("resistor", "R1", 20, 0), ground(24, 0)],
      [...loop, [14, 0, 16, 0]],
    );
    expect(messages(document)).toEqual([]);
    expect(lines(document)).toEqual([
      "N1 v1_plus d3 d2 d1 d0 counter",
      "R1 d2 0 1k",
      '.hdl "counter.v"',
      ".save v(d3) v(d2) v(d1) v(d0)",
    ]);
  });

  test("no other net gets the name of a bit by chance", () => {
    const names = "module m(output [1:0] q, output q0, input a); endmodule";
    const { nodes, document } = readCircuit(drawing([counter("N1", 0, 0, { source: names, module: "m" })]));
    const own = nodes[document.components[0]?.id ?? ""];
    expect(own).toMatchObject({ q: "n1_q", q0: "n1_q0_2" });
  });

  test("a bus and a single pin do not fit, and neither do two sizes", () => {
    const at = pinsOf(drawing([counter()]).components[1 - 1]!).find(({ pin }) => pin === "q")!.at;
    const wrong = drawing([source, ground(0, 4), counter(), part("resistor", "R1", at.x, at.y), ground(at.x + 4, at.y)], loop);
    expect(messages(wrong)).toEqual([
      "error: R1: pin a has one bit, and the bus at pin q of N1 has 4. A label such as d0 takes the lowest bit of a bus with the label d",
    ]);
    const probe = drawing([source, ground(0, 4), counter(), part("current-probe", "", at.x, at.y)], loop);
    expect(messages(probe)).toContain("error: A current probe cannot measure a bus");
  });

  test("two buses cannot share a bit by their names", () => {
    const twice = (second: string) => {
      const counters = [counter("N1", 6, 0, { more: "bits=16" }), counter("N2", 6, 6, { more: "bits=5" })];
      const [first, other] = drawing(counters).components.map((one) => pinsOf(one).find(({ pin }) => pin === "q")!.at);
      const labels = [label("a", first!.x, first!.y), label(second, other!.x, other!.y), label("v1_plus", 6, 6)];
      return messages(drawing([source, ground(0, 4), ...counters, ...labels], loop)).filter((one) => /both have/.test(one));
    };
    expect(twice("a1")).toEqual(["error: The buses a and a1 both have a bit a14. Give one of them another name"]);
    expect(twice("a2")).toEqual([]);
  });

  test("say what is wrong with their source", () => {
    const bad = (values: Record<string, string>) => messages(drawing([source, ground(0, 4), counter("N1", 6, 0, values)], loop)).filter((one) => one.startsWith("error"));
    expect(bad({ module: "timer" })).toEqual(["error: N1: the source has no module timer, only counter"]);
    expect(bad({ source: " " })[0]).toBe("error: N1: source is missing");
    expect(bad({ file: "a/b.v" })[0]).toContain("must be a name that ends in .v or .sv");
    expect(bad({ more: "eight" })).toEqual(["error: N1: parameters are pairs such as bits=8"]);
    const two = drawing([source, ground(0, 4), counter(), counter("N2", 6, 4, { source: "module counter(input clk); endmodule" }), label("v1_plus", 6, 4)], loop);
    expect(messages(two)).toContain("error: N2: the file counter.v has another text at another part");
  });

  test("a file can be in SystemVerilog", () => {
    const text = "module blink(input bit clk, output logic q = 0); always_ff @(posedge clk) q <= ~q; endmodule";
    const document = drawing([source, ground(0, 4), counter("N1", 6, 0, { file: "blink.sv", source: text, module: "blink" }), label("q", 14, 0)], loop);
    expect(messages(document).filter((one) => one.startsWith("error"))).toEqual([]);
    expect(lines(document)).toContain('.hdl "blink.sv"');
  });

  test("parts with one file share its text", () => {
    const text = "module timer(input clk, output y); endmodule";
    const document = drawing([counter(), counter("N2", 6, 6), counter("N3", 6, 12, { file: "other.v" })]);
    const [first, second, third] = document.components.map(({ id }) => id);
    const changed = withValue(document, first ?? "", "source", text);
    expect(changed.components.map(({ values }) => [values["module"], values["source"] === text])).toEqual([["timer", true], ["timer", true], ["counter", false]]);
    const taken = withValue(changed, third ?? "", "file", "counter.v");
    expect(taken.components.find(({ id }) => id === third)?.values).toMatchObject({ source: text, module: "timer" });
    expect(second).toBeDefined();
  });
});
