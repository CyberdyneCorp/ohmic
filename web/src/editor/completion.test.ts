import { snippet } from "@codemirror/autocomplete";
import { describe, expect, test } from "vitest";
import { numberFields, suggest } from "./completion";
import { COMMANDS } from "./reference/commands";
import { ELEMENTS } from "./reference/elements";

const HEAD = "t\n.param rl=1k\n.model qn npn(bf=1)\n.model dm d\nV1 in 0 5\nL1 in x 1u\n";

/** The suggestions at `|`, and the text that they would replace. */
function at(marked: string, files: Record<string, string> = {}, signals: string[] = []) {
  const all = HEAD + marked;
  const position = all.indexOf("|");
  const text = all.replace("|", "");
  const found = suggest({ document: { text, files }, file: null, position, signals });
  return {
    labels: found?.options.map(({ label }) => label) ?? [],
    replaced: found ? text.slice(found.from, position) : null,
  };
}

describe("completion", () => {
  test("statements and elements at the start of a line", () => {
    expect(at(".tr|")).toMatchObject({ replaced: ".tr" });
    expect(at(".tr|").labels).toContain(".tran");
    expect(at(".|").labels).not.toContain(".control");
    expect(at("m|").labels).toHaveLength(ELEMENTS.length);
    expect(at("mx|").labels).toEqual([]);
  });

  test("nodes, then the models that fit, then parameters", () => {
    expect(at("Q1 |").labels).toEqual(["0", "in", "x"]);
    expect(at("Q1 in x 0 |").labels).toEqual(["qn"]);
    expect(at("D1 in x |").labels).toEqual(["dm"]);
    expect(at("D1 in x dm area=2 |").labels).not.toContain("area");
    expect(at("D1 in x dm area=2 |").labels).toContain("temp");
    expect(at("R1 in\n+ x |").labels).toEqual(["{rl}"]);
  });

  test("models: types, and the parameters that are not given yet", () => {
    expect(at(".model a n|")).toMatchObject({ replaced: "n" });
    expect(at(".model a n|").labels).toContain("nmos");
    const { labels } = at(".model a npn(va=80 |");
    expect(labels).toContain("bf");
    expect(labels).not.toContain("vaf");
  });

  test("signals and expressions", () => {
    expect(at(".print tran v(|", {}, ["v(x1.out)", "i(v1)"]).labels).toEqual(["0", "in", "x", "x1.out"]);
    expect(at(".save i(|").labels).toEqual(["v1", "l1"]);
    expect(at("R1 in 0 {r|")).toMatchObject({ replaced: "r" });
    expect(at("R1 in 0 {r|").labels).toContain("rl");
    expect(at("B1 a 0 v=ta|").labels).toContain("tanh");
    expect(at(".param c=|").labels).toContain("rl");
    expect(at(".param c=1 d|").labels).toEqual([]);
  });

  test("arguments of statements", () => {
    expect(at(".ac |").labels).toEqual(["dec", "oct", "lin"]);
    expect(at(".dc |").labels).toEqual(["v1", "temp"]);
    expect(at(".step param |").labels).toEqual(["rl"]);
    expect(at(".options method=|").labels).toEqual(["trap", "gear"]);
    expect(at(".meas |").labels).toContain("tran");
    expect(at(".noise v(x) |").labels).toEqual(["v1"]);
    expect(at(".pnoise v(x) |").labels).toEqual(expect.arrayContaining(["dec", "v1", "fund", "f2"]));
    expect(at(".stb |").labels).toEqual(["v1"]);
    expect(at(".stb v1 |").labels).toEqual(["dec", "oct", "lin"]);
    expect(at(".pac |").labels).toEqual(["dec", "oct", "lin"]);
    expect(at(".pac dec 5 1 1k |").labels).toEqual(expect.arrayContaining(["fund", "harmonics", "input"]));
    expect(at(".pxf v(x) |").labels).toEqual(expect.arrayContaining(["dec", "fund", "harmonic"]));
    expect(at(".env tones=1g |").labels).toEqual(expect.arrayContaining(["nharms", "env_step", "env_stop", "out"]));
    expect(at(".meas |").labels).toContain("env");
    expect(at(".loadpull |").labels).toEqual(expect.arrayContaining(["v1", "polar", "rect"]));
    expect(at(".loadpull v1 polar 5 0 1 8 0 315 |").labels).toEqual(expect.arrayContaining(["fund", "points", "iterations", "gammah"]));
  });

  test("names from other files", () => {
    const files = { "my parts.lib": ".lib tt\n.model far npn\n.endl\n.subckt amp a b\n.ends\n" };
    expect(at("Q1 a b c |", files).labels).toEqual(["qn", "far"]);
    expect(at("X1 a b |", files).labels).toContain("amp");
    expect(at(".include |", files).labels).toEqual(["my parts.lib"]);
    expect(at('.lib "my parts.lib" |', files).labels).toEqual(["tt"]);
  });

  test("nothing in titles, comments, scripts and after .end", () => {
    const title = suggest({ document: { text: "R", files: {} }, file: null, position: 1, signals: [] });
    expect(title).toBeNull();
    expect(at("* v(|").labels).toEqual([]);
    expect(at("R1 a 0 1 ; v(|").labels).toEqual([]);
    expect(at(".control\nv|\n.endc").labels).toEqual([]);
    expect(at(".end\n.t|").labels).toEqual([]);
  });

  test("templates keep their numbers", () => {
    expect(numberFields("R${1} ${a} ${}")).toBe("R${1:1} ${2:a} ${3:}");
    for (const { template } of [...COMMANDS, ...ELEMENTS]) {
      expect(() => snippet(numberFields(template))).not.toThrow();
    }
  });
});

test("a buffer offers files and parameters, and an IBIS file nothing", () => {
  const files = { "chip.ibs": "[IBIS Ver] 4.2\n.model wrong npn\n" };
  expect(at("B1 vdd 0 out in file=|", files).labels).toEqual(["chip.ibs"]);
  expect(at("B1 vdd 0 out in file=chip.ibs p|", files).labels).toEqual(expect.arrayContaining(["pin", "typ"]));
  expect(suggest({ document: { text: HEAD, files }, file: "chip.ibs", position: 3, signals: [] })).toBeNull();
});

test("a file in Verilog-A is not read as a netlist", () => {
  const files = { "res.va": "module res(p, n);\nR1 never 0 1\n.model wrong npn\nendmodule\n" };
  expect(at(".hdl |", files).labels).toEqual(["res.va"]);
  expect(at(".parasitics |", files).labels).toEqual(["res.va"]);
  expect(at("Q1 a b c |", files).labels).toEqual(["qn"]);
  expect(at("R1 |", files).labels).not.toContain("never");
  expect(suggest({ document: { text: HEAD, files }, file: "res.va", position: 3, signals: [] })).toBeNull();
});

describe("SystemVerilog", () => {
  const labels = (text: string, file = "m.sv") => {
    const position = text.indexOf("|");
    const content = text.replace("|", "");
    const found = suggest({ document: { text: "t", files: { [file]: content } }, file, position, signals: [] });
    return found && { from: found.from, labels: found.options.map(({ label }) => label) };
  };

  test("offers what it has beside Verilog", () => {
    const found = labels("module m;\n  alw|");
    expect(found?.from).toBe(12);
    expect(found?.labels).toEqual(expect.arrayContaining(["always_ff", "typedef", "package", "$clog2"]));
    expect(labels("x = $cl|", "a.svh")?.from).toBe(4);
  });

  test("offers the random functions in analog code", () => {
    for (const file of ["m.va", "m.vams"]) {
      expect(labels("analog x = $rd|", file)).toMatchObject({ from: 11, labels: expect.arrayContaining(["$rdist_normal", "$random"]) });
      expect(labels("analog // $rd|", file)).toBeNull();
    }
    expect(labels("x = $di|", "m.va")?.labels).toEqual(expect.arrayContaining(["$dist_normal", "$dist_t", "$arandom"]));
    expect(labels("x = $rd|", "m.va")?.labels).not.toContain("$clog2");
    expect(labels("x = $rd|", "m.v")).toBeNull();
  });

  test("offers nothing in comments, texts, numbers and other languages", () => {
    for (const text of ["// alw|", "/* a\n alw|", '$display("alw|', "8|", "4'b|", "`d|", "bus.v|"]) expect(labels(text)).toBeNull();
    expect(labels("/* a */ al|")).not.toBeNull();
    expect(labels("alw|", "m.v")).toBeNull();
  });
});
