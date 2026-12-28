/** Every netlist in the documentation runs, and gives the numbers that the text claims. */

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, test } from "vitest";
import { type Claim, evaluate, readDecks } from "../../scripts/docs/claims";
import { runsHere } from "../../scripts/docs/markdown";
import type { SimulationResult } from "../../src/contracts";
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

/** Every error and warning, in the words of the program without what it puts before them. */
function messages(result: SimulationResult): string[] {
  const told = result.diagnostics.map(({ message, hint }) => (hint ? `${message}; ${hint}` : message));
  const points = result.points.flatMap(({ error, analyses }) => [
    error,
    ...analyses.flatMap(({ error, measurements }) => [error, ...measurements.map(({ error }) => error)]),
  ]);
  return [...told, ...points.filter((error) => error !== null)];
}

/** Joins the help that the program prints below a message to it. */
const withHints = (output: string[]) => output.join("\n").replace(/\n *= help: /g, "; ").split("\n");

const withoutPrefix = (line: string) => line.replace(/^(error|warning)(\[\w+\])?: (point \d+ \(.*?\): )?([a-z]+: )?/, "");

function check({ line, written, value, tolerance, query, netlist }: Claim, result: SimulationResult): void {
  const found = evaluate(result, query);
  const difference = Math.abs(found - value);
  expect(difference, `line ${line}: ${written}, but it is ${found} in\n${netlist}`).toBeLessThanOrEqual(tolerance);
}

describe("netlists that the page can run", () => {
  test.each(decks.filter(({ netlist, files }) => runsHere(netlist, files)))("$file, line $line", ({ netlist, files, output, claims }) => {
    const result = simulate(netlist, { files });
    const shown = withHints(output).filter((line) => /^(error|warning)/.test(line));
    expect(messages(result).sort()).toEqual(shown.map(withoutPrefix).sort());
    if (!shown.some((line) => line.startsWith("error"))) expect(result.status).toBe("done");
    const changed = new Map([[netlist, result]]);
    for (const claim of claims) {
      const own = changed.get(claim.netlist) ?? simulate(claim.netlist, { files: claim.files });
      changed.set(claim.netlist, own);
      check(claim, own);
    }
  });
});

test("claims about netlists with scripts cannot be checked here", () => {
  expect(decks.filter(({ netlist, files, claims }) => !runsHere(netlist, files) && claims.length > 0)).toEqual([]);
});
