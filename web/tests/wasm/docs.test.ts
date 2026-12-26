/** Every netlist in the documentation runs, and gives the numbers that the text claims. */

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, test } from "vitest";
import { evaluate, readDecks } from "../../scripts/docs/claims";
import { runsHere } from "../../scripts/docs/markdown";
import { loadWasm, root, simulate } from "./load";

beforeAll(async () => {
  await loadWasm();
});

const files = readdirSync(join(root, "docs"), { recursive: true })
  .map(String)
  // The README explains how to write claims, with examples that belong to no netlist.
  .filter((file) => file.endsWith(".md") && file !== "README.md")
  .sort();

const decks = files.flatMap((file) =>
  readDecks(readFileSync(join(root, "docs", file), "utf8")).map((deck) => ({ ...deck, file })),
);

test("the netlists are found", () => {
  expect(decks.length).toBeGreaterThanOrEqual(18);
});

describe("netlists that the page can run", () => {
  test.each(decks.filter(({ netlist }) => runsHere(netlist)))("$file, line $line", ({ netlist, claims }) => {
    const result = simulate(netlist);
    expect(result.diagnostics).toEqual([]);
    expect(result.status).toBe("done");
    const failed = result.points.flatMap(({ analyses }) => analyses.flatMap(({ measurements }) => measurements));
    expect(failed.filter(({ error }) => error !== null)).toEqual([]);
    for (const { line, written, value, tolerance, query } of claims) {
      const found = evaluate(result, query);
      expect(Math.abs(found - value), `line ${line}: ${written}, but it is ${found}`).toBeLessThanOrEqual(tolerance);
    }
  });
});

test("claims about netlists with scripts cannot be checked here", () => {
  expect(decks.filter(({ netlist, claims }) => !runsHere(netlist) && claims.length > 0)).toEqual([]);
});
