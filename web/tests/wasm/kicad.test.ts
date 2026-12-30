/** Schematics of KiCad through the module that the page loads. */

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, expect, test } from "vitest";
import type { Conversion } from "../../src/editor/kicad";
import { loadWasm, root } from "./load";

const folder = join(root, "crates/ohmic-kicad/tests/boards");
const text = (name: string) => readFileSync(join(folder, name), "utf8");
let wasm: Awaited<ReturnType<typeof loadWasm>>;
beforeAll(async () => {
  wasm = await loadWasm();
});

test("every drawing gives the netlist of the native program", () => {
  const projects = readdirSync(folder).filter((name) => name.endsWith(".kicad_pro"));
  expect(projects.length).toBeGreaterThan(5);
  for (const project of projects) {
    const name = project.replace(".kicad_pro", "");
    const isOfDrawing = (file: string) => file.startsWith(name) && /\.(kicad_\w+|lib|ibs)$/.test(file);
    const files = Object.fromEntries(readdirSync(folder).filter(isOfDrawing).map((file) => [file, text(file)]));
    const found = wasm.convertSchematic({ files }) as Conversion;
    expect(found.diagnostics.filter(({ severity }) => severity === "error"), name).toEqual([]);
    expect(found.netlist, name).toBe(text(`${name}.cir`));
    expect(found.sheet).toBe(`${name}.kicad_sch`);
  }
});
