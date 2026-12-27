/**
 * Numbers in the text that a circuit must give. `3.16 V<!-- = after -->` claims
 * that the netlist above it measures `after` as 3.16 V, to the digits written.
 * A block of the language `text output` shows what the program prints for it.
 */

import type { SimulationResult } from "../../src/contracts";
import { type Files, filesFor, readFiles } from "./files.ts";
import { DECK, OUTPUT } from "./markdown.ts";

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
  /** What gives the number: the netlist above or another of the page, or one of them with a change that the text asks for. */
  netlist: string;
  /** The files of the page that this netlist reads. */
  files: Files;
}

export interface Deck {
  line: number;
  netlist: string;
  /** The files of the page that the netlist reads. */
  files: Files;
  /** The lines that the text shows of what the program prints for this netlist. */
  output: string[];
  claims: Claim[];
}

const block = (language: string, name: string) => `^\`\`\`${language}\\n(?<${name}>[\\s\\S]*?)^\`\`\``;
const PIECE = new RegExp(`${block(DECK, "netlist")}|${block(OUTPUT, "output")}|<!-- = (?<query>.+?) -->`, "gm");

const PREFIXES: Record<string, number> = {
  ...{ f: 1e-15, p: 1e-12, n: 1e-9, u: 1e-6, µ: 1e-6, m: 1e-3 },
  ...{ k: 1e3, M: 1e6, G: 1e9 },
};
const NUMBER =
  /(?<number>[-−+]?\d[\d,]*(?:\.(?<decimals>\d+))?)(?:e(?<power>[-−]?\d+))?(?: ?(?<percent>%)| ?(?<prefix>[fpnuµmkMG])?(?<unit>V|A|C|Ω|ohms?|s|Hz|F|H|W|S|dB|degrees|°)?)?[*`]*$/u;

/** Every netlist that the documentation marks as complete, with what the text below says about it. */
export function readDecks(markdown: string): Deck[] {
  const decks: Deck[] = [];
  const all = readFiles(markdown);
  for (const match of markdown.matchAll(PIECE)) {
    const line = markdown.slice(0, match.index).split("\n").length;
    const { netlist, output, query } = match.groups ?? {};
    if (netlist !== undefined) decks.push({ line, netlist, files: filesFor(netlist, all), output: [], claims: [] });
    const deck = decks.at(-1);
    if (!deck) throw new Error(`line ${line}: there is no netlist above \`${query ?? OUTPUT}\``);
    if (output !== undefined) deck.output.push(...output.split("\n").filter((line) => line.trim() !== ""));
    if (query === undefined) continue;
    const [, chosen, about = ""] = /^(?:circuit (\d+): )?(.+)$/.exec(query) ?? [];
    const subject = chosen === undefined ? deck : decks[Number(chosen) - 1];
    if (!subject) throw new Error(`line ${line}: there is no circuit ${chosen} above`);
    const number = readNumber(markdown.slice(0, match.index), line);
    const changed = changeOf(about, subject.netlist, line);
    deck.claims.push({ line, ...number, ...changed, files: filesFor(changed.netlist, all) });
  }
  return decks;
}

/** Splits `op v(out) with R1 in out 2k` into what to look at and the netlist to run. */
function changeOf(text: string, netlist: string, line: number): Pick<Claim, "query" | "netlist"> {
  const [, query = "", how = "", what = ""] = /^(.*?)(?: (with|without|adding) (.+))?$/.exec(text) ?? [];
  try {
    return { query, netlist: how === "" ? netlist : change(netlist, how, what.split(" ; ")) };
  } catch (error) {
    throw new Error(`line ${line}: ${error instanceof Error ? error.message : error}`);
  }
}

function change(netlist: string, how: string, parts: string[]): string {
  if (how === "adding") return netlist.replace(/^\.end$/m, `${parts.join("\n")}\n.end`);
  const by = (statement: string) => (how === "with" ? `${statement}\n` : "");
  return parts.reduce((text, part) => replacing(text, part, by(part)), netlist);
}

/** Replaces the line that starts with the same word, or the same two or three if several do. */
function replacing(netlist: string, statement: string, by: string): string {
  const words = statement.toLowerCase().split(/[\s=]+/);
  const lines = netlist.split(/(?<=\n)/);
  const starting = (count: number) =>
    lines.filter((line) => {
      const own = line.toLowerCase().split(/[\s=]+/);
      return words.slice(0, count).every((word, index) => own[index] === word);
    });
  const found = [1, 2, 3].map(starting).find((lines) => lines.length === 1)?.[0];
  if (found === undefined) throw new Error(`no single line of the netlist starts like \`${statement}\``);
  return netlist.replace(found, () => by);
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
