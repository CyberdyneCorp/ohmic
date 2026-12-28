/**
 * What the comments in a page say about its netlists. GitHub shows none of them. The tests check
 * them, and the page makes buttons, sliders and questions of them.
 */

import { splitQuery } from "../../src/docs/lesson/change.ts";
import { escape } from "../html.ts";

/**
 * - `claim`: `= op v(out) with R2 out 0 2k`, behind a number that the netlist must give
 * - `try`: `try: with R2 out 0 2k`, a step without such a number
 * - `fail`: `try to fail: without R2`, a step after which there is an error
 * - `slide`: `slide: R2 out 0 [100 to 10k]`, a value with a slider
 * - `ask`: `ask Voltage in V within 2 %: op v(out)`, a question
 */
export type Kind = "claim" | "try" | "fail" | "slide" | "ask";

export interface Note {
  kind: Kind;
  /** The number of the netlist on the page, from 1, or `null` for the one above. */
  circuit: number | null;
  text: string;
}

const FORMS: [kind: Kind, form: RegExp][] = [
  ["claim", /^(= )(?:circuit (\d+): )?(.+)$/],
  ["try", /^(try: )(?:circuit (\d+): )?(.+)$/],
  ["fail", /^(try to fail: )(?:circuit (\d+): )?(.+)$/],
  ["ask", /^(ask [^:]+: )(?:circuit (\d+): )?(.+)$/],
  ["slide", /^(slide(?: [^:]+)?: )(?:circuit (\d+): )?(.+)$/],
];

/** The note in the text of a comment, or `null` for a comment about something else. */
export function readNote(comment: string): Note | null {
  const text = comment.replace(/\s+/g, " ").trim();
  for (const [kind, form] of FORMS) {
    const [, start = "", circuit, rest = ""] = form.exec(text) ?? [];
    if (rest === "") continue;
    const own = kind === "ask" || kind === "slide" ? start + rest : rest;
    return { kind, circuit: circuit === undefined ? null : Number(circuit), text: own };
  }
  return null;
}

/** An element that nobody sees until a script fills it. `above` is the number of the netlist above. */
export function noteHtml(note: Note, above: number): string {
  const { kind, circuit, text } = note;
  const shown = kind === "claim" ? splitQuery(text).change : text;
  if (shown === "") return "";
  const own = kind === "claim" || kind === "fail" ? "try" : kind;
  return `<span hidden data-note="${own}" data-on="${circuit ?? above}" data-text="${escape(shown)}"></span>`;
}
