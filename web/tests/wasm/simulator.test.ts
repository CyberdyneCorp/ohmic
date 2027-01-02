/** What the WebAssembly file adds to the crate: the way into JavaScript. */

import { beforeEach, expect, test } from "vitest";
import type { CheckReport, SimulationEvent } from "../../src/contracts";
import { decks, loadWasm, request, simulate } from "./load";

let wasm: Awaited<ReturnType<typeof loadWasm>>;

beforeEach(async () => {
  wasm = await loadWasm();
});

const check = (netlist: string): CheckReport => wasm.check(request(netlist));

test("the version is the one of the crate", () => {
  expect(wasm.version()).toMatch(/^\d+\.\d+\.\d+$/);
});

test("rows are arrays that can move to another thread", () => {
  const events: SimulationEvent[] = [];
  const netlist = "t\nV1 a 0 ac 1\nR1 a b 1k\nC1 b 0 1u\n.ac dec 5 1 1k\n";
  wasm.simulate(request(netlist), (event: SimulationEvent) => events.push(event));
  const rows = events.find((event) => event.type === "rows");
  const column = rows?.columns[1];
  expect(column?.real).toBeInstanceOf(Float64Array);
  expect(column?.real.byteOffset).toBe(0);
  expect(column?.real.buffer.byteLength).toBe((rows?.count ?? 0) * 8);
  expect(rows?.columns[0]?.imaginary).toBeNull();
  structuredClone(rows, { transfer: [column?.real.buffer as ArrayBuffer] });
  expect(column?.real.length).toBe(0);
});

test("a memory too large for the addresses of WebAssembly is an error", () => {
  const names = (letter: string, count: number) => Array.from({ length: count }, (_, i) => `${letter}${i}`).join(" ");
  // Their product is 2^32, which is zero in 32 bits.
  const ram = `A1 [${names("d", 256)}] [${names("q", 256)}] [${names("a", 24)}] w [s] m`;
  const report = check(`t\n${ram}\n.model m d_ram\n.op\n`);
  const errors = report.diagnostics.filter(({ severity }) => severity === "error");
  expect(errors.map(({ message }) => message).join()).toContain("too much memory");
});

test("absent values are null and places count UTF-16 units", () => {
  const netlist = "🔌 t\nR1 a 0 oops\n.op\n";
  const report = check(netlist);
  const [diagnostic] = report.diagnostics;
  expect(diagnostic?.severity).toBe("error");
  expect(diagnostic?.place?.file).toBeNull();
  const { from = 0, to = 0 } = diagnostic?.place ?? {};
  expect(netlist.slice(from, to)).toContain("oops");
  expect(check("t\nR1 a 0 1\n").diagnostics[0]?.place).toBeNull();
});

test("a correct netlist says what it asks for", () => {
  const report = check("t\nV1 a 0 1\nR1 a 0 1\n.op\n.tran 1u 1m\n.print tran v(a)\n");
  expect(report).toEqual({
    title: "t",
    diagnostics: [],
    notes: [],
    runnable: true,
    analyses: [{ name: "op" }, { name: "tran" }],
    points: 1,
    signals: ["v(a)", "i(v1)"],
    requested: ["v(a)"],
  });
});

test("files, parameters and analyses reach the simulator", () => {
  const netlist = "t\n.param r=1\n.include parts/load.inc\nI1 0 a 1\n.op\n.tran 1u 1m\n";
  const more = {
    files: { "parts/load.inc": "R1 a 0 {r}\n" },
    parameters: { r: 5 },
    analyses: ["op"],
  };
  const result = simulate(netlist, more);
  expect(result.status).toBe("done");
  expect(result.sets.map((set) => set.name)).toEqual(["op"]);
  expect(result.sets[0]?.waves[0]?.real[0]).toBeCloseTo(5, 6);
});

test("the converter with analog and digital modules gives all 256 codes", () => {
  const deck = decks().find(({ name }) => name === "mixed_converter.cir")!;
  // Every microsecond the middle of the next step.
  const netlist = deck.text
    .replace(/^Vin .*$/m, "Bin in 0 v=5*(floor(time/1u)+0.5)/256")
    .replace(/^\.tran .*$/m, ".tran 10n 256u")
    .replace(/^\.meas .*$/m, "");
  const result = simulate(netlist, { files: deck.files });
  expect(result.status).toBe("done");
  const codes = result.points[0]!.analyses[0]!.texts.map((text) => Number(text.split(" ").at(-1)));
  expect(codes).toEqual(Array.from({ length: 256 }, (_, code) => code));
}, 60_000);

test("a request of the wrong shape is refused", () => {
  const wrong = { ...request("t\n"), parameters: { r: "much" } };
  expect(() => wasm.check(wrong)).toThrow();
});

test("a listener that fails ends the simulation", () => {
  const listener = (event: SimulationEvent) => {
    if (event.type === "rows") throw new Error("closed");
  };
  expect(() => wasm.simulate(request("t\nR1 a 0 1\n.op\n"), listener)).toThrow(/closed/);
  expect(simulate("t\nR1 a 0 1\n.op\n").status).toBe("done");
});

test("results beyond the limit are an error with what fits", () => {
  const netlist = "t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1\n.tran 1u 1 0 1u\n";
  const result = simulate(netlist, { limits: { values: 100_000 } });
  expect(result.status).toBe("failed");
  expect(result.points[0]?.analyses[0]?.error).toContain("100000 numbers");
  expect(result.sets[0]?.length).toBeGreaterThan(30_000);
});

test("deeply nested text gives a message", () => {
  const depth = 5000;
  const value = `${"(".repeat(depth)}1${")".repeat(depth)}`;
  const report = check(`t\nR1 a 0 {${value}}\n.op\n`);
  expect(report.diagnostics.length + Number(report.runnable)).toBeGreaterThan(0);
});
