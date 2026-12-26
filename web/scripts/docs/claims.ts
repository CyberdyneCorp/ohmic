/**
 * Numbers in the text that a circuit must give. `3.16 V<!-- = after -->` claims
 * that the netlist above it measures `after` as 3.16 V, to the digits written.
 */

import type { SimulationResult } from "../../src/contracts";
import { DECK } from "./markdown.ts";

export interface Claim {
  /** In the Markdown file, from 1. */
  line: number;
  /** As the reader sees it. */
  written: string;
  value: number;
  /** Half of the last digit. */
  tolerance: number;
  /** What follows the `=`, such as `op v(out)`. */
  query: string;
}

export interface Deck {
  line: number;
  netlist: string;
  claims: Claim[];
}

const FENCE = `\`\`\`${DECK}\n`;
const PIECE = new RegExp(`^${FENCE}(?<netlist>[\\s\\S]*?)^\`\`\`|<!-- = (?<query>.+?) -->`, "gm");

const PREFIXES: Record<string, number> = {
  ...{ f: 1e-15, p: 1e-12, n: 1e-9, u: 1e-6, µ: 1e-6, m: 1e-3 },
  ...{ k: 1e3, M: 1e6, G: 1e9 },
};
const NUMBER =
  /(?<number>[-−+]?\d[\d,]*(?:\.(?<decimals>\d+))?)(?:e(?<power>[-−]?\d+))?(?: ?(?<percent>%)| ?(?<prefix>[fpnuµmkMG])?(?<unit>V|A|Ω|ohms?|s|Hz|F|H|W|S|dB|degrees|°)?)?[*`]*$/u;

/** Every netlist that the documentation marks as complete, with what the text below says about it. */
export function readDecks(markdown: string): Deck[] {
  const decks: Deck[] = [];
  for (const match of markdown.matchAll(PIECE)) {
    const line = markdown.slice(0, match.index).split("\n").length;
    const { netlist, query } = match.groups ?? {};
    if (netlist !== undefined) decks.push({ line, netlist, claims: [] });
    if (query === undefined) continue;
    const deck = decks.at(-1);
    if (!deck) throw new Error(`line ${line}: there is no netlist above \`${query}\``);
    deck.claims.push({ line, query, ...readNumber(markdown.slice(0, match.index), line) });
  }
  return decks;
}

function readNumber(before: string, line: number): Pick<Claim, "written" | "value" | "tolerance"> {
  const found = NUMBER.exec(before.slice(before.lastIndexOf("\n") + 1));
  const { number = "", decimals = "", power = "0", percent, prefix = "" } = found?.groups ?? {};
  if (!found) throw new Error(`line ${line}: a number must stand right before \`<!-- = ... -->\``);
  const plain = (text: string) => Number(text.replace("−", "-").replaceAll(",", ""));
  const scale = 10 ** plain(power) * (percent ? 0.01 : (PREFIXES[prefix] ?? 1));
  return {
    written: found[0],
    value: plain(number) * scale,
    tolerance: 0.5 * 10 ** -decimals.length * scale * (1 + 1e-6),
  };
}

/**
 * Finds what a claim names:
 *
 * - `after`: a measurement
 * - `op v(out)`: a value of a table with one row, such as `op`, `tf` or `pz`
 * - `thd v(out)`: the distortion that `.four` found
 *
 * A last `point 2` chooses another point of a `.step` sweep than the first, which is 0.
 */
export function evaluate(result: SimulationResult, query: string): number {
  const [, what = "", at = "0"] = /^(.*?)(?: point (\d+))?$/.exec(query) ?? [];
  const point = result.points[Number(at)];
  const [table = "", ...signal] = what.split(" ");
  const name = signal.join(" ").toLowerCase();
  const analyses = point?.analyses ?? [];
  const value =
    name === ""
      ? analyses.flatMap(({ measurements }) => measurements).find((one) => one.name === table.toLowerCase())?.value
      : table === "thd"
        ? (analyses.flatMap(({ fourier }) => fourier).find((one) => one.signal === name)?.distortion ?? NaN) / 100
        : single(result, table, Number(at), name);
  if (value === undefined || value === null || Number.isNaN(value)) throw new Error(`there is no \`${query}\``);
  return value;
}

function single({ sets }: SimulationResult, table: string, point: number, name: string): number | undefined {
  const set = sets.find((set) => set.name === table && set.point === point);
  if (set && set.length > 1) throw new Error(`\`${table}\` has many rows: take the number with .meas`);
  return set?.waves.find((wave) => wave.name === name)?.real[0];
}
