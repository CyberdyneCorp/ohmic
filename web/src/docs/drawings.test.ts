/** The pictures of circuits in the documentation. `npm run drawings` writes them again. */

import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
import { root } from "../../scripts/docs/address";
import { DECK } from "../../scripts/docs/markdown";
import { DRAWINGS } from "./drawings/circuits";
import { picture } from "../../scripts/docs/drawings/picture";
import { differences } from "./drawings/same";
import { overlap } from "../schematic/model/geometry";
import { readCircuit } from "../schematic/model/netlist";
import { arrange, longVoltage } from "../schematic/view/arrange";
import { readingBox } from "../schematic/view/parts";

const folder = join(root, "docs/tutorial");
const lessons = readdirSync(folder, { recursive: true })
  .map(String)
  .filter((file) => file.endsWith(".md"))
  .map((file) => readFileSync(join(folder, file), "utf8"));

/** The first netlist after the picture. */
function netlistOf(file: string): string {
  const text = lessons.find((text) => text.includes(`${file}.svg)`)) ?? "";
  const below = text.slice(text.indexOf(`${file}.svg)`));
  return below.split(`\`\`\`${DECK}\n`)[1]?.split("```")[0] ?? "";
}

describe.each(DRAWINGS)("$file", (drawing) => {
  const path = join(folder, `${drawing.file}.svg`);

  test("the file is that of the drawing", () => {
    const now = picture(drawing);
    if (process.env["UPDATE_DRAWINGS"]) writeFileSync(path, now);
    expect(readFileSync(path, "utf8")).toBe(now);
  });

  test("the netlist below has the same parts and connections", () => {
    expect(differences(drawing, netlistOf(drawing.file))).toEqual([]);
  });
});

test("a difference is found", () => {
  const [divider] = DRAWINGS;
  if (!divider) throw new Error("no drawings");
  const found = (...lines: string[]) => differences(divider, ["t", ...lines, ""].join("\n"));
  expect(found("V1 in 0 9", "R1 in out 2K", "R2 out 0 1k ; ohms")).toEqual([]);
  expect(found("V1 in GND 9", "R1 in out 2k", "R2 out GND 1k")).toEqual([]);
  expect(found("V1 in 0 9", "R1 in out 3k", "R2 out 0 1k")).toEqual(["r1: 2k is not 3k"]);
  expect(found("V1 in 0 9", "R1 in out 2k", "R2 in 0 1k")).toEqual(["r2: node out is out and not in"]);
  expect(found("V1 in 0 9", "R1 in out 2k")).toEqual(["r2 is only in the drawing"]);
});

test.each(DRAWINGS.filter(({ blocks }) => blocks.length > 0))("voltages stand beside the blocks of $file", (drawing) => {
  const boxes = drawing.blocks.map(({ box }) => box);
  const { readings } = arrange(readCircuit(drawing.document), new Map(), longVoltage, boxes);
  expect(readings.length).toBeGreaterThan(0);
  for (const { text, ...at } of readings) {
    for (const box of boxes) expect(overlap(readingBox(text, at), box)).toBeLessThan(0.1);
  }
});
