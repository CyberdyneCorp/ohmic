import { expect, test } from "vitest";
import { explainAt, explainLine } from "./hover";

const text = [
  ...["t", "R1 in 0 10M", "M1 a b c d nch w=1u", ".model nch nmos(kp=20u)", ".options reltol=1e-4"],
  ...["V1 in 0 pulse(0 1)", "B1 a 0 v={tanh(v(in))}", ".tran 1u", "+ 1m", ".control", "run", ".endc"],
].join("\n");
const document = { text, files: {} };
const at = (word: string) => explainAt(document, null, text.indexOf(word) + 1);

test.each([
  ["R1", "Resistor"],
  ["10M", "10.00 m"],
  ["nch w", "MOSFET, levels 1 to 3 and 9"],
  ["kp", "kp"],
  ["reltol", "reltol"],
  ["pulse", "pulse"],
  ["tanh", "tanh"],
  [".tran", ".tran"],
  [".control", ".control"],
])("%s is explained", (word, title) => {
  const found = at(word);
  expect(found?.title).toBe(title);
});

test("the level of its card tells which model a name stands for", () => {
  const text = "t\nQ1 c b 0 fast\n.model fast npn(is=1f\n+ level=4)";
  expect(explainAt({ text, files: {} }, null, text.indexOf("fast"))?.title).toBe("Bipolar transistor, VBIC");
});

test("the range is the word, and other words have no box", () => {
  const { from = 0, to = 0 } = at("tanh") ?? {};
  expect(text.slice(from, to)).toBe("tanh");
  expect(at("in 0 10M")).toBeNull();
  expect(explainAt(document, null, 0)).toBeNull();
});

test("the statement at the cursor, also from a continuation line", () => {
  expect(explainLine(text, text.indexOf("+ 1m") + 2, true)?.title).toBe(".tran");
  expect(explainLine(text, 0, true)).toBeNull();
});

test("the random functions are explained in analog code", () => {
  const content = "analog x = $rdist_normal(s, 0, 1) + $dist_t(s, 3); // $random";
  const files = { "m.va": content, "m.vams": content, "m.v": content, "m.sv": content };
  const about = (file: string, word: string) => explainAt({ text, files }, file, content.indexOf(word) + 1);
  expect(about("m.va", "$rdist_normal")).toMatchObject({ title: "$rdist_normal", syntax: "$rdist_normal(seed, mean, deviation)" });
  expect(about("m.vams", "$dist_t")?.address).toMatch(/docs\/reference\/verilog-a\/#rdist_t$/);
  expect(about("m.va", "$random")).toBeNull();
  expect(about("m.v", "$rdist_normal")).toBeNull();
  expect(about("m.sv", "$rdist_normal")).toBeNull();
});

test("words of SystemVerilog are explained in its files alone", () => {
  const content = "module m; // int\n  always_ff @(posedge clk) q <= $bits(q);\n  int always_ffs;\nendmodule";
  const files = { "m.sv": content, "m.v": content };
  const about = (file: string, word: string, from = 0) =>
    explainAt({ text, files }, file, content.indexOf(word, from) + 1);
  expect(about("m.sv", "always_ff")).toMatchObject({ title: "always_ff", from: 19, to: 28 });
  expect(about("m.sv", "always_ff")?.address).toMatch(/docs\/reference\/systemverilog\/#always_ff$/);
  expect(about("m.sv", "$bits")?.title).toBe("$bits");
  expect(about("m.sv", "int always")?.text).toContain("shortint 16");
  // A name, a comment, and another language.
  expect(about("m.sv", "always_ffs")).toBeNull();
  expect(about("m.sv", "int")).toBeNull();
  expect(about("m.v", "always_ff")).toBeNull();
});

test("the words of an IBIS file are no statements", () => {
  const files = { "chip.ibs": "R_pkg 100m 80m 120m\n" };
  expect(explainAt({ text: "t\n", files }, "chip.ibs", 1)).toBeNull();
});
