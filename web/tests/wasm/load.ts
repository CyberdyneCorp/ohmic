/** The WebAssembly file and the native simulator, for tests under Node. */

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { SimulationEvent, SimulationResult } from "../../src/contracts";
import type { WasmRequest } from "../../src/simulator/messages";
import { ResultBuilder } from "../../src/simulator/result";
import start, * as simulator from "../../src/wasm/ohmic_wasm.js";

export const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const examples = join(root, "examples");

/** Starts a fresh instance, as a new worker does. */
export async function loadWasm(): Promise<typeof simulator> {
  const file = readFileSync(join(root, "web/src/wasm/ohmic_wasm_bg.wasm"));
  await start({ module_or_path: file });
  return simulator;
}

export function request(netlist: string, more: Partial<WasmRequest> = {}): WasmRequest {
  return { netlist, files: {}, parameters: {}, analyses: [], limits: {}, currents: false, ...more };
}

export function collect(events: Iterable<SimulationEvent>): SimulationResult {
  const builder = new ResultBuilder(1);
  for (const event of events) builder.add(event);
  return builder.finish();
}

export function simulate(netlist: string, more: Partial<WasmRequest> = {}): SimulationResult {
  const events: SimulationEvent[] = [];
  simulator.simulate(request(netlist, more), (event: SimulationEvent) => events.push(event));
  return collect(events);
}

interface Deck {
  name: string;
  path: string;
  text: string;
  /** What stands beside the deck and is named in it. */
  files: Record<string, string>;
}

/** Every deck in `examples` and its folders, but the ones with scripts. */
export function decks(): Deck[] {
  return readdirSync(examples, { recursive: true })
    .map(String)
    .filter((name) => name.endsWith(".cir"))
    .map((name) => ({ name, path: join(examples, name) }))
    .map((deck) => ({ ...deck, text: readFileSync(deck.path, "utf8") }))
    .map((deck) => ({ ...deck, files: filesBeside(deck.path, deck.text) }))
    .filter(({ text }) => !text.includes(".control"))
    .sort((a, b) => a.name.localeCompare(b.name));
}

function filesBeside(path: string, text: string): Record<string, string> {
  const beside = readdirSync(dirname(path)).filter((name) => /\.(lib|v|va|vams)$/.test(name));
  const files: Record<string, string> = {};
  const read = [text];
  for (const content of read) {
    for (const name of beside.filter((name) => !(name in files) && content.includes(`"${name}"`))) {
      files[name] = readFileSync(join(dirname(path), name), "utf8");
      read.push(files[name]);
    }
  }
  return files;
}

export function example(name: string): string {
  return readFileSync(join(examples, basename(name)), "utf8");
}

export function buildNative(): void {
  const args = ["build", "--locked", "--release", "-p", "ohmic-wasm", "--examples"];
  execFileSync("cargo", args, { cwd: root, stdio: "inherit" });
}

/** The result of the same crate, compiled for this computer. */
export function simulateNatively(path: string, files: readonly string[] = []): SimulationResult {
  const output = native("events", [path, ...files.map((name) => join(dirname(path), name))]);
  const lines = output.split("\n").filter((line) => line !== "");
  return collect(lines.map((line) => withArrays(JSON.parse(line))));
}

/** The value change dump that the other front ends write, with every analog signal. */
export const dumpNatively = (path: string): string => native("dump", [path]);

function native(example: string, args: string[]): string {
  return runBuilt(join("examples", example), args);
}

/** The output of a program that is built already, by its place among them. */
export function runBuilt(program: string, args: readonly string[]): string {
  const target = process.env["CARGO_TARGET_DIR"] ?? join(root, "target");
  return execFileSync(join(target, "release", program), args, { cwd: root, encoding: "utf8", maxBuffer: 2 ** 30 });
}

function withArrays(event: SimulationEvent): SimulationEvent {
  if (event.type !== "rows") return event;
  const array = (values: ArrayLike<number | null>) =>
    Float64Array.from(values, (value) => value ?? NaN);
  const columns = event.columns.map(({ real, imaginary }) => ({
    real: array(real),
    imaginary: imaginary && array(imaginary),
  }));
  return { ...event, columns };
}
