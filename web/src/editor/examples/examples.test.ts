import { readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { ELSEWHERE, EXAMPLE_GROUPS } from "./catalogue";
import { DECKS, EXAMPLES } from "./decks";

test("every deck of the repository is explained", () => {
  const folder = join(import.meta.dirname, "../../../../examples");
  const decks = readdirSync(folder, { recursive: true }).map(String).filter((name) => name.endsWith(".cir"));
  const explained = EXAMPLE_GROUPS.flatMap(([, entries]) => entries.map(([path]) => path));
  expect([...explained, ...Object.keys(ELSEWHERE)].sort()).toEqual(decks.sort());
  expect(Object.keys(DECKS).sort()).toEqual(decks.sort());
  expect(EXAMPLES.flatMap(([, examples]) => examples)).toHaveLength(explained.length);
});

test("only decks with a script are left out", () => {
  const scripts = Object.keys(DECKS).filter((path) => DECKS[path]?.includes(".control"));
  expect(Object.keys(ELSEWHERE)).toEqual(scripts);
});
