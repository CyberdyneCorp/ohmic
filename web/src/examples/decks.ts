/** The decks of `examples/`, as they are in the repository. */

import { ELSEWHERE, EXAMPLE_GROUPS, type ExampleGroup } from "./catalogue";

const files = import.meta.glob<string>("../../../examples/**/*.cir", {
  query: "?raw",
  import: "default",
  eager: true,
});

export const DECKS: Readonly<Record<string, string>> = Object.fromEntries(
  Object.entries(files).map(([path, text]) => [path.replace("../../../examples/", ""), text]),
);

export interface Example {
  path: string;
  /** The first line of the deck. */
  title: string;
  summary: string;
  text: string;
}

export const EXAMPLES: [ExampleGroup, Example[]][] = EXAMPLE_GROUPS.map(([group, entries]) => [
  group,
  entries.flatMap(([path, summary]) => {
    const text = DECKS[path];
    return text === undefined ? [] : [{ path, title: text.split("\n", 1)[0] ?? path, summary, text }];
  }),
]);

/** Finds a deck by its path without the ending, such as `amplifiers/cascode`. */
export const findDeck = (name: string): string | null => {
  const path = `${name}.cir`;
  return Object.hasOwn(DECKS, path) && !(path in ELSEWHERE) ? (DECKS[path] ?? null) : null;
};
