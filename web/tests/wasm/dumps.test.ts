/** The value change dumps of the page say the same as those of the other front ends. */

import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { sceneFrom } from "../../src/scope/testing";
import { contentOf, vcdOf } from "../../src/scope/vcd";
import { buildNative, dumpNatively, root, simulateNatively } from "./load";

let folder: string;

beforeAll(() => {
  buildNative();
  folder = mkdtempSync(join(tmpdir(), "ohmic-"));
});

afterAll(() => rmSync(folder, { recursive: true }));

/** Three states in a vector, a level that is not known at first, and a number on a digital node. */
const MIXED = `Mixed
.hdl "hold.v"
Ve en 0 pulse(0 5 10n 1p 1p 20n)
V1 d1 0 5
V0 d0 0 pulse(0 5 15n 1p 1p 100n)
X1 d1 d0 en part
.subckt part d1 d0 en
N1 [d1 d0] en [q1 q0] hold
A1 [q0] [level] back
R1 level 0 1k
A2 [en] [e] ad
A3 e null number to_real
A4 e one2 dbuf
.model dbuf d_buffer
.model back dac_bridge
.model ad adc_bridge(in_low=2 in_high=3)
.model to_real d_to_real(zero=0.25 one=-3)
.ends
.tran 1n 50n
.end
`;
const HOLD = `\`timescale 1ns/1ps
module hold(input [1:0] d, input en, output [1:0] q);
  assign #1 q = en ? d : 2'bzz;
endmodule
`;

/** The order of signals within one time says nothing, and the version stands only in one file. */
function parts(text: string): { head: string[]; codes: string[]; steps: Map<string, string[]> } {
  const [head = "", body = ""] = text.split("$enddefinitions $end\n");
  const names = new Map<string, string>();
  const scopes: string[] = [];
  for (const line of head.split("\n")) {
    const [word, kind, width, code, ...name] = line.split(" ");
    if (word === "$scope") scopes.push(width!);
    if (word === "$upscope") scopes.pop();
    if (word === "$var") names.set(code!, [...scopes, kind, width, ...name.slice(0, -1)].join(" "));
  }
  const steps = new Map<string, string[]>();
  for (const step of body.split(/^#/m).slice(1)) {
    const [time = "", ...lines] = step.trimEnd().split("\n");
    const changes = lines.filter((line) => !line.startsWith("$")).map((line) => {
      const [, value = "", code = ""] = /^([bBrR]\S+ |[01xz])(.*)$/.exec(line) ?? [];
      const shown = value.startsWith("r") ? String(Number(value.slice(1))) : value.trim();
      return `${names.get(code)} = ${shown}`;
    });
    steps.set(time, changes.sort());
  }
  const lines = head.split("\n").filter((line) => !/^\$(var|version)/.test(line));
  return { head: lines, codes: [...names.values()].sort(), steps };
}

function compare(path: string, files: string[]): ReturnType<typeof parts> {
  const scene = sceneFrom(simulateNatively(path, files));
  const analog = scene.table.signals.filter(({ quantity }) => !["logic", "number"].includes(quantity));
  const content = { ...contentOf(scene), analog: analog.map(({ name }) => name) };
  const [mine, right] = [parts(vcdOf(scene.curve, content).join("")), parts(dumpNatively(path))];
  expect(mine.head).toEqual(right.head);
  expect(mine.codes).toEqual(right.codes);
  expect([...mine.steps.keys()]).toEqual([...right.steps.keys()]);
  expect(mine.steps).toEqual(right.steps);
  return mine;
}

test("the converter with its vectors and voltages", () => {
  const { steps } = compare(join(root, "examples/sar_converter.cir"), ["sar_converter.v"]);
  expect(steps.size).toBeGreaterThan(1000);
});

test("the voltmeter in SystemVerilog, with its states and digits", () => {
  const { steps } = compare(join(root, "examples/dual_slope.cir"), ["dual_slope.sv"]);
  expect(steps.size).toBeGreaterThan(1000);
});

test("open nodes, unknown levels and numbers", () => {
  writeFileSync(join(folder, "mixed.cir"), MIXED);
  writeFileSync(join(folder, "hold.v"), HOLD);
  const { codes, steps } = compare(join(folder, "mixed.cir"), ["hold.v"]);
  expect(codes.join("\n")).toContain("x1 n1 wire 2 q [1:0]");
  const changes = [...steps.values()].flat();
  expect(changes.filter((change) => change.startsWith("x1 n1 wire 2 q")).map((change) => change.split("= ")[1])).toEqual(["bx", "bz", "b10", "b11", "bz"]);
});

test("real numbers on nets", () => {
  const { codes, steps } = compare(join(root, "examples/sigma_delta.cir"), ["sigma_delta.vams"]);
  expect(codes).toContain("circuit real 64 stream");
  const changes = [...steps.values()].flat().filter((change) => change.startsWith("circuit real 64 stream = "));
  expect(new Set(changes.map((change) => change.split("= ")[1]))).toEqual(new Set(["-1", "1"]));
});
