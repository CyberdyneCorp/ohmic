/** The decks of `examples/`, as they are in the repository. */

import type { NetlistDocument } from "../contracts";
import { ELSEWHERE, EXAMPLE_GROUPS, type ExampleGroup } from "./catalogue";

const files = import.meta.glob<string>("../../../examples/**/*.{cir,lib,v,va,vams,sv,svh}", {
  query: "?raw",
  import: "default",
  eager: true,
});

const TEXTS = Object.entries(files).map(([path, text]) => [path.replace("../../../examples/", ""), text] as const);

export const DECKS: Readonly<Record<string, string>> = Object.fromEntries(
  TEXTS.filter(([path]) => path.endsWith(".cir")),
);

/** A deck with the files that it reads, which stand beside it. */
export function openDeck(path: string): NetlistDocument | null {
  const text = Object.hasOwn(DECKS, path) ? DECKS[path] : undefined;
  if (text === undefined) return null;
  const folder = path.slice(0, path.lastIndexOf("/") + 1);
  const beside = TEXTS.flatMap(([other, content]) => {
    const name = other.slice(folder.length);
    const isUsed = !other.endsWith(".cir") && other.startsWith(folder) && text.includes(`"${name}"`);
    return isUsed ? [[name, content] as const] : [];
  });
  return { text, files: Object.fromEntries(beside) };
}

export interface Example {
  path: string;
  /** The first line of the deck. */
  title: string;
  summary: string;
  netlist: NetlistDocument;
}

export const EXAMPLES: [ExampleGroup, Example[]][] = EXAMPLE_GROUPS.map(([group, entries]) => [
  group,
  entries.flatMap(([path, summary]) => {
    const netlist = openDeck(path);
    return netlist ? [{ path, title: netlist.text.split("\n", 1)[0] ?? path, summary, netlist }] : [];
  }),
]);

/** Finds a deck by its path without the ending, such as `amplifiers/cascode`. */
export const findDeck = (name: string): NetlistDocument | null => {
  const path = `${name}.cir`;
  return path in ELSEWHERE ? null : openDeck(path);
};
