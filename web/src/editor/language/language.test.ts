import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
import { foldableBlocks } from "./folding";
import { commentStart, readLines, sourceOffset, words } from "./lines";
import { parseNumber } from "./number";
import { findSymbols, scopesAt } from "./symbols";
import { startState, tokenizeLine } from "./tokenizer";

/** The pieces of a text as `style:text`, without punctuation. */
function styles(text: string, hasTitle = false): string[] {
  let state = startState(hasTitle);
  return text.split("\n").flatMap((line) => {
    const result = tokenizeLine(line, state);
    state = result.state;
    return result.tokens
      .filter(({ style }) => style !== "punctuation" && style !== "operator")
      .map(({ from, to, style }) => `${style}:${line.slice(from, to)}`);
  });
}

describe("lines", () => {
  test("comments start where the simulator says", () => {
    const content = (line: string) => line.slice(0, commentStart(line)).trimEnd();
    expect(content('.include "a;b//c.lib" ; x')).toBe('.include "a;b//c.lib"');
    expect(content(".include a//b.lib // x")).toBe(".include a//b.lib");
    expect(content("R1 a 0 5 ; don't")).toBe("R1 a 0 5");
    expect(content("C1 a$x 0 1p $ gone")).toBe("C1 a$x 0 1p");
    expect(content("V1 a 0 5//gone")).toBe("V1 a 0 5");
  });

  test("continuation lines join, and places lead back to the source", () => {
    const text = "t\nR1 a ; first\n* between\n\n +  bcd 1k\n.end\nR2 x y 1\n";
    const { statements, end } = readLines(text, true);
    expect(statements.map(({ text }) => text)).toEqual(["R1 a bcd 1k"]);
    expect(end).toBe(text.indexOf(".end"));
    const [statement] = statements;
    if (!statement) throw new Error("no statement");
    const at = sourceOffset(statement, statement.text.indexOf("bcd"));
    expect(text.slice(at, at + 3)).toBe("bcd");
    expect(text.slice(statement.from, statement.to).endsWith("1k")).toBe(true);
  });

  test("scripts are kept apart", () => {
    const { statements, scripts } = readLines("t\n.control\nrun\n.endc\nR1 a 0 1", true);
    expect(statements).toHaveLength(1);
    expect(scripts).toHaveLength(1);
  });

  test("expressions are one word", () => {
    expect(words("R1 a 0 {2*{r}} w='a b'").map(({ text }) => text)).toEqual(
      ["r1", "a", "0", "{2*{r}}", "w", "=", "'a b'"],
    );
  });
});

test.each([
  ["100n", 100e-9],
  ["1T", 1e12],
  ["1e3k", 1e6],
  ["10M", 10e-3],
  ["10MEG", 10e6],
  ["1mil", 25.4e-6],
  ["5V", 5],
  ["-.5", -0.5],
  ["10uF", 10e-6],
  ["4k7", null],
  ["2N2222", null],
  ["a", null],
])("the number %s", (text, value) => {
  const number = parseNumber(text);
  if (value === null) expect(number).toBeNull();
  else expect(number?.value).toBeCloseTo(value, 15);
});

describe("tokens", () => {
  test("the first line is a title, whatever it says", () => {
    expect(styles(".tran 1 2\n.op", true)).toEqual(["title:.tran 1 2", "command:.op"]);
    expect(styles("\n.op", true)).toEqual(["command:.op"]);
  });

  test("elements have nodes, values and parameters", () => {
    expect(styles("R1 1 2 4.7k tc1=0.1 ; x")).toEqual([
      ...["element:R1", "node:1", "node:2", "number:4.7k", "name:tc1", "number:0.1", "comment:; x"],
    ]);
    expect(styles("V1 a 0 dc 5 pulse(0 1 {t})")).toEqual([
      ...["element:V1", "node:a", "node:0", "keyword:dc", "number:5"],
      ...["keyword:pulse", "number:0", "number:1"],
    ]);
  });

  test("values of parameters are not nodes", () => {
    expect(styles("X1 a amp gain=5")).toEqual(["element:X1", "node:a", "node:amp", "name:gain", "number:5"]);
    expect(styles(".subckt amp in g=2")).toContain("number:2");
  });

  test("continuation lines carry the statement on, past comments", () => {
    expect(styles("M1 d g\n* note\n+ s b nch w=1u")).toEqual([
      ...["element:M1", "node:d", "node:g", "comment:* note"],
      ...["node:s", "node:b", "name:w", "number:1u"],
    ]);
  });

  test("expressions know functions, constants and signals", () => {
    expect(styles("B1 a 0 v=tanh(v(in,x))*pi")).toEqual([
      ...["element:B1", "node:a", "node:0", "name:v", "function:tanh", "function:v"],
      ...["node:in", "node:x", "constant:pi"],
    ]);
    expect(styles(".param a=4k7 b={2*a\n+ +3}")).toEqual([
      ...["command:.param", "name:a", "invalid:4k7", "name:b", "number:2", "number:3"],
    ]);
  });

  test("statements that do not exist look wrong", () => {
    expect(styles(".bogus 1\n1a a b c")[0]).toBe("invalid:.bogus");
    expect(styles("1a a b c")[0]).toBe("invalid:1a");
    expect(styles(".model q bogus(a=1)")).toContain("invalid:bogus");
    expect(styles('.hdl "part.va"\n.model q part(a=1)')).toContain("name:part");
  });

  test("nothing looks wrong in the dialect of another program", () => {
    const deck = (dialect: string) => styles(`.options reltol=1 dialect=${dialect}\n.protect\n.param a=4k7`);
    expect(deck("LTspice").slice(-4)).toEqual(["name:.protect", "command:.param", "name:a", "name:4k7"]);
    expect(deck("ngspice")).toContain("invalid:4k7");
  });

  test("what the simulator does not read looks like a comment", () => {
    expect(styles(".end\nR1 a 0 1")).toEqual(["command:.end", "comment:R1 a 0 1"]);
    // Plain text has no style: CodeMirror warns about one that it does not know.
    expect(styles(".control\nlet a = 1\n.endc\n.op")).toEqual([
      ...["command:.control", "keyword:let", "number:1", "command:.endc", "command:.op"],
    ]);
  });

  test("outputs", () => {
    expect(styles(".print ac vdb(out) i(V1)")).toEqual([
      ...["command:.print", "keyword:ac", "function:vdb", "node:out", "function:i", "node:V1"],
    ]);
  });
});

test("no example has a piece that looks wrong, and tokens never overlap", () => {
  const folder = join(import.meta.dirname, "../../../../examples");
  const decks = readdirSync(folder, { recursive: true }).map(String).filter((name) => name.endsWith(".cir"));
  expect(decks.length).toBeGreaterThan(30);
  for (const deck of decks) {
    let state = startState(true);
    for (const line of readFileSync(join(folder, deck), "utf8").split("\n")) {
      const result = tokenizeLine(line, state);
      state = result.state;
      let end = 0;
      for (const { from, to, style } of result.tokens) {
        expect([deck, line, style]).not.toContain("invalid");
        expect(from).toBeGreaterThanOrEqual(end);
        expect(to).toBeGreaterThan(from);
        end = to;
      }
    }
  }
});

test("any text ends, and is covered in order", () => {
  for (const line of ["R1 }", "+", "+ ", "'", "{", '"', "R1 a '", ".param {", "B1 a 0 v=v(", "é ü", "R1 [ ] ~"]) {
    for (const start of ["", "+ "]) expect(() => styles(start + line)).not.toThrow();
  }
});

describe("folding", () => {
  test("nested blocks", () => {
    const text = "t\n.subckt a b\n.if (1)\nR1 b 0 1\n.endif\n.ends\n.lib x.lib tt\n.op\n";
    const blocks = [...foldableBlocks(text, true).values()].map(({ from, to }) => text.slice(from, to));
    expect(blocks.sort()).toEqual(["\n.if (1)\nR1 b 0 1\n.endif\n.ends", "\nR1 b 0 1\n.endif"]);
  });
});

describe("symbols", () => {
  const text = [
    ...["t", "Q1 c b e sub qn", "E1 o 0 value={v(c)}", "A1 [x ~y] z gate", ".model qn npn(bf=1)"],
    ...[".subckt amp in out gain=2", "R1 in mid {gain}", ".ends", "X1 c o amp", ".param r=1 k={r==1}"],
  ].join("\n");
  const symbols = findSymbols(text, true);

  test("nodes come from the right places of each element", () => {
    expect([...(symbols.scopes[0]?.nodes ?? [])]).toEqual(["c", "b", "e", "sub", "o", "0", "x", "y", "z"]);
  });

  test("digital devices of PSpice have a type and a supply before their nodes", () => {
    const text = [
      ...["t", "U1 NAND(2) $G_DPWR $G_DGND a b y tgate io mntymxdly=1", "U2 INV p g y 2 tgate io"],
      ...["U3 PULLUP(1) p g z io", "O1 v 0 seen dgtlnet=d io", "U4 STIM(2,11) p g c1 c2 io 0 00 5n 11", ".subckt part i o optional: p=$g_dpwr params: x=1", ".ends"],
    ].join("\n");
    const symbols = findSymbols(text, true);
    expect([...(symbols.scopes[0]?.nodes ?? [])]).toEqual(["a", "b", "y", "2", "z", "v", "0", "c1", "c2"]);
    expect(scopesAt(symbols, text.indexOf(".ends"))[0]?.subcircuit?.ports).toEqual(["i", "o"]);
  });

  test("sections of digital devices name no nodes", () => {
    const text = [
      ...["t", "U1 LOGICEXP(2,1) p g a b y tgate io", "+ LOGIC:", "+ k = { a & b }", "+ y = { ~k }"],
      ...["U2 PINDLY (1,1,1) p g y en clk out io mntymxdly=1", "+ TRISTATE: ENABLE LO = en", "+ out = { DELAY(-1,2n,3n) }"],
      ...["U3 CONSTRAINT(2) p g clk d io", "+ SETUP_HOLD: DATA(1) = d CLOCK LH = clk SETUPTIME = 5n", ".end"],
    ].join("\n");
    const symbols = findSymbols(text, true);
    expect([...(symbols.scopes[0]?.nodes ?? [])]).toEqual(["a", "b", "y", "en", "clk", "out", "d"]);
  });

  test("contents and files of digital devices name no nodes", () => {
    const text = [
      ...["t", "U1 ROM(1,2) p g en a q1 q0 t io DATA=X$ 1 2", "+ 3 $", "U2 PLXORC(1,1) p g a y t io FILE=\"f.jed\""],
      ...["U3 FSTIM(2) p g c1 c2 io FILE=\"f.stm\" SIGNAMES= x1 x2", "U4 DAC(1) p g out ref 0 q0 t io"],
      ...["U5 NBTG p g en s d t io", ".end"],
    ].join("\n");
    const symbols = findSymbols(text, true);
    const expected = ["en", "a", "q1", "q0", "y", "c1", "c2", "out", "ref", "0", "s", "d"];
    expect([...(symbols.scopes[0]?.nodes ?? [])]).toEqual(expected);
  });

  test("a subcircuit has names of its own", () => {
    const [inner] = scopesAt(symbols, text.indexOf("mid"));
    expect(inner?.subcircuit).toEqual({ name: "amp", ports: ["in", "out"], parameters: ["gain"] });
    expect([...(inner?.nodes ?? [])]).toEqual(["in", "out", "mid"]);
    expect([...(symbols.scopes[0]?.parameters ?? [])]).toEqual(["r", "k"]);
    expect([...(symbols.scopes[0]?.elements ?? [])]).toEqual(["q1", "e1", "a1", "x1"]);
  });
});
