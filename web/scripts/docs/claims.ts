/**
 * The netlists of a page and what its text says about them, for the tests.
 * Numbers in the text are what a circuit must give. `3.16 V<!-- = after -->` claims
 * that the netlist above it measures `after` as 3.16 V, to the digits written.
 * A block of the language `text output` shows what the program prints for it.
 */

import { type Ask, constantIn, readAsk, searchIn } from "../../src/docs/lesson/ask.ts";
import { changed, type Circuit, splitQuery } from "../../src/docs/lesson/change.ts";
import { readSlide, type Slide, valueIn, withValue } from "../../src/docs/lesson/slide.ts";
import { parseNumber } from "../../src/schematic/model/numbers.ts";
import { type Files, filesFor, readFiles } from "./files.ts";
import { DECK, OUTPUT } from "./markdown.ts";
import { type Note, readNote } from "./notes.ts";

/** A netlist that a comment names: the one above or another of the page, or one of them with a change. */
interface Subject {
  /** In the Markdown file, from 1. */
  line: number;
  netlist: string;
  /** The files of the page that this netlist reads. */
  files: Files;
}

export interface Claim extends Subject {
  /** As the reader sees it. */
  written: string;
  value: number;
  /** Half of the last digit. */
  tolerance: number;
  /** What follows the `=`, such as `op v(out)`. */
  query: string;
}

/** A step of the reader without a number in the text. */
export interface Trial extends Subject {
  fails: boolean;
}

/** A question with a number that the netlist gives. */
export interface Question extends Subject {
  query: string;
  tolerance: number;
  /** What the netlist must give, if the reader looks for one of its values. */
  goal: number | null;
}

export interface Deck extends Subject {
  /** The lines that the text shows of what the program prints for this netlist. */
  output: string[];
  claims: Claim[];
  trials: Trial[];
  questions: Question[];
  /** The netlist with each slider at both of its ends. */
  ends: Subject[];
}

const block = (language: string, name: string) => `^\`\`\`${language}\\n(?<${name}>[\\s\\S]*?)^\`\`\``;
const PIECE = new RegExp(`${block(DECK, "netlist")}|${block(OUTPUT, "output")}|<!-- (?<comment>[\\s\\S]+?) -->`, "gm");

const PREFIXES: Record<string, number> = {
  ...{ f: 1e-15, p: 1e-12, n: 1e-9, u: 1e-6, µ: 1e-6, m: 1e-3 },
  ...{ k: 1e3, M: 1e6, G: 1e9 },
};
const NUMBER =
  /(?<number>[-−+]?\d[\d,]*(?:\.(?<decimals>\d+))?)(?:e(?<power>[-−]?\d+))?(?: ?(?<percent>%)| ?(?<prefix>[fpnuµmkMG])?(?<unit>V|A|C|Ω|ohms?|s|Hz|F|H|W|J|S|dB|degrees|°)?)?[*`]*$/u;

/** Every netlist that the documentation marks as complete, with what the text below says about it. */
export function readDecks(markdown: string): Deck[] {
  const decks: Deck[] = [];
  const all = readFiles(markdown);
  for (const match of markdown.matchAll(PIECE)) {
    const line = markdown.slice(0, match.index).split("\n").length;
    const { netlist, output, comment } = match.groups ?? {};
    if (netlist !== undefined) {
      const lists = { output: [], claims: [], trials: [], questions: [], ends: [] };
      decks.push({ line, netlist, files: filesFor(netlist, all), ...lists });
    }
    const note = comment === undefined ? null : readNote(comment);
    if (output === undefined && !note) continue;
    const deck = decks.at(-1);
    if (!deck) throw new Error(`line ${line}: there is no netlist above \`${comment ?? OUTPUT}\``);
    if (output !== undefined) deck.output.push(...output.split("\n").filter((line) => line.trim() !== ""));
    if (note) addNote(note, { deck, decks, all, line, before: markdown.slice(0, match.index) });
  }
  return decks;
}

interface Place {
  /** The netlist above. */
  deck: Deck;
  decks: Deck[];
  /** The files of the page. */
  all: Files;
  line: number;
  /** The text of the page up to the comment. */
  before: string;
}

function addNote({ kind, circuit, text }: Note, { deck, decks, all, line, before }: Place): void {
  const subject = circuit === null ? deck : decks[circuit - 1];
  if (!subject) throw new Error(`line ${line}: there is no circuit ${circuit} above`);
  const own: Circuit = { text: subject.netlist, files: all };
  const at = ({ text, files }: Circuit): Subject => ({ line, netlist: text, files: filesFor(text, files) });
  try {
    if (kind === "claim") {
      const { query, change } = splitQuery(text);
      deck.claims.push({ ...readNumber(before, line), query, ...at(changed(own, change)) });
    } else if (kind === "ask") {
      deck.questions.push(...questionsIn(readAsk(text), own).map((one) => ({ ...one, ...at(one.circuit) })));
    } else if (kind === "slide") {
      deck.ends.push(...endsOf(readSlide(text), own).map(at));
    } else {
      deck.trials.push({ fails: kind === "fail", ...at(changed(own, text)) });
    }
  } catch (error) {
    throw new Error(`line ${line}: ${error instanceof Error ? error.message : error}`);
  }
}

function questionsIn({ about, tolerance }: Ask, circuit: Circuit): (Pick<Question, "query" | "tolerance" | "goal"> & { circuit: Circuit })[] {
  if (constantIn(about) !== null) return [];
  const search = searchIn(about);
  if (search) {
    const { query, goal, sample } = search;
    return [{ query, goal, tolerance, circuit: changed(circuit, search.change(sample)) }];
  }
  const { query, change } = splitQuery(about);
  return [{ query, goal: null, tolerance, circuit: changed(circuit, change) }];
}

function endsOf(slide: Slide, { text, files }: Circuit): Circuit[] {
  const { name, range } = slide;
  const value = parseNumber(valueIn(text, slide) ?? "");
  if (value === null) throw new Error(`no line of the netlist has the number of the slider \`${name}\``);
  if (value < range.low || value > range.high) throw new Error(`the slider \`${name}\` does not reach ${value}`);
  return [range.low, range.high].map((end) => ({ text: withValue(text, slide, String(end)), files }));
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
