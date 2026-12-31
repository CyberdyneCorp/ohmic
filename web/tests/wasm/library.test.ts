/** What the page about the WebAssembly module says is true. `tests/e2e/library.spec.ts` runs its web page. */

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { beforeAll, expect, test } from "vitest";
import { codeBlocks } from "../../scripts/docs/programs";
import type { SimulationEvent } from "../../src/contracts";
import { loadWasm, root } from "./load";

const markdown = readFileSync(join(root, "docs/library/web-pages.md"), "utf8");
const module = (name: string) => join(root, "web/src/wasm", name);
let simulator: Awaited<ReturnType<typeof loadWasm>>;

beforeAll(async () => {
  simulator = await loadWasm();
});

function run(request: unknown): SimulationEvent[] {
  const events: SimulationEvent[] = [];
  simulator.simulate(request, (event: SimulationEvent) => events.push(event));
  return events;
}

/** The first cells of the rows below a heading. */
function names(heading: string): string[] {
  const [, section = ""] = markdown.split(`\n${heading}\n`);
  const [table = ""] = /^\|[\s\S]*?\n(?!\|)/m.exec(section) ?? [];
  return [...table.matchAll(/^\| `([\w-]+)`/gm)].map(([, name = ""]) => name);
}

test("the program for Node prints what the text says", () => {
  const [program, ...others] = codeBlocks(markdown).filter(({ prints }) => prints !== null);
  if (!program || others.length > 0) throw new Error("one program was expected");
  const folder = mkdtempSync(join(tmpdir(), "ohmic-docs-"));
  try {
    for (const name of ["ohmic_wasm.js", "ohmic_wasm_bg.wasm"]) copyFileSync(module(name), join(folder, name));
    // A page tells the kind of its scripts itself; Node wants a file that does.
    writeFileSync(join(folder, "package.json"), '{ "type": "module" }');
    writeFileSync(join(folder, "run.mjs"), program.text);
    expect(execFileSync(process.execPath, [join(folder, "run.mjs")]).toString()).toBe(program.prints);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test("the size in the text is that of the file", () => {
  const [, plain, packed] = /has ([\d.]+) MB, or ([\d.]+) MB/.exec(markdown) ?? [];
  const file = module("ohmic_wasm_bg.wasm");
  expect(Math.abs(statSync(file).size / 1e6 - Number(plain))).toBeLessThan(0.1);
  expect(Math.abs(gzipSync(readFileSync(file)).length / 1e6 - Number(packed))).toBeLessThan(0.1);
});

test("the events in the table are those of a simulation", () => {
  const seen = new Set(run({ netlist: "t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.tran 1u 1m\n.end\n" }).map(({ type }) => type));
  expect(names("## Events").sort()).toEqual([...seen].sort());
});

test("only the netlist is needed, and other members are errors", () => {
  const netlist = "t\nV1 a 0 1\nR1 a 0 1\n.op\n";
  const { runnable, diagnostics } = simulator.check({ netlist });
  expect({ runnable, diagnostics }).toEqual({ runnable: true, diagnostics: [] });
  expect(() => simulator.check({ netlist, limit: {} })).toThrow("`request` has no member `limit`");
  expect(() => simulator.check({ netlist, limits: { rows: 1 } })).toThrow("`limits` has no member `rows`");
  expect(() => simulator.simulate({ netlist, colour: 1 }, () => {})).toThrow("no member `colour`");
});
