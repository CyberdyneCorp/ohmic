/** Explains the word under the pointer, and the statement at the cursor. */

import type { NetlistDocument } from "../contracts";
import { engineering } from "../units";
import { firstWord, readLines, type Statement, sourceOffset, type Word, words } from "./language/lines";
import { parseNumber } from "./language/number";
import { documentSymbols } from "./language/symbols";
import { findCommand, OPTIONS } from "./reference/commands";
import { findElement, SOURCE_WORDS, WAVEFORMS } from "./reference/elements";
import { FUNCTIONS } from "./reference/functions";
import { findModel, findParameter } from "./reference/models";

export interface Explanation {
  title: string;
  /** How it is written, or an empty text. */
  syntax: string;
  text: string;
}

/** What a dot statement or an element is, by its first word. */
export function explainStatement(keyword: string): Explanation | null {
  if (keyword.startsWith(".")) {
    const command = findCommand(keyword.slice(1));
    return command
      ? { title: `.${command.name}`, syntax: command.syntax, text: command.summary }
      : null;
  }
  const element = findElement(keyword);
  return element ? { title: element.title, syntax: element.syntax, text: element.summary } : null;
}

export interface HoverResult extends Explanation {
  from: number;
  to: number;
}

export function explainAt(
  document: NetlistDocument,
  file: string | null,
  position: number,
): HoverResult | null {
  const text = file === null ? document.text : (document.files[file] ?? "");
  const { statements, scripts, end } = readLines(text, file === null);
  const line = text.slice(text.lastIndexOf("\n", position - 1) + 1).split("\n", 1)[0] ?? "";
  const keyword = firstWord(line);
  if (scripts.some(({ from }) => from <= position && position <= from + 8) || position === end) {
    const explanation = explainStatement(keyword);
    return explanation && { ...explanation, from: position, to: position };
  }
  const statement = statements.find(({ from, to }) => from <= position && position <= to);
  if (!statement) return null;
  const found = wordAt(statement, position);
  if (!found) return null;
  const { word, from, to } = found;
  const explanation =
    from === statement.from
      ? explainStatement(statement.keyword)
      : explainWord(word, statement, document, file);
  return explanation && { ...explanation, from, to };
}

const NAME = /[\p{L}\d_.#$@]+/gu;

function wordAt(statement: Statement, position: number): { word: Word; from: number; to: number } | null {
  const pieces = words(statement.text).flatMap((word) => (word.kind === "quoted" ? inside(word) : [word]));
  for (const word of pieces) {
    const from = sourceOffset(statement, word.from);
    const to = sourceOffset(statement, word.to - 1) + 1;
    if (word.kind === "word" && from <= position && position <= to) return { word, from, to };
  }
  return null;
}

/** The names and numbers of an expression. */
function inside({ text, from }: Word): Word[] {
  return [...text.matchAll(NAME)].map(({ 0: name, index }) => {
    const start = from + index;
    return { kind: "word", text: name.toLowerCase(), from: start, to: start + name.length };
  });
}

function explainWord(
  { text }: Word,
  statement: Statement,
  document: NetlistDocument,
  file: string | null,
): Explanation | null {
  const { keyword } = statement;
  return (
    explainNumber(text) ??
    (keyword === ".model" ? explainModelWord(text, statement) : null) ??
    (/^\.opt/.test(keyword) ? explainOption(text) : null) ??
    (/^[vi]/.test(keyword) ? explainSourceWord(text) : null) ??
    explainName(text, keyword, document, file) ??
    explainFunction(text)
  );
}

function explainNumber(text: string): Explanation | null {
  const number = parseNumber(text);
  if (!number?.scale) return null;
  const value = number.value.toExponential().replace("e+", "e");
  const trap = number.scale === "milli" ? " Mega is meg, because M is milli too." : "";
  return {
    title: engineering(number.value),
    syntax: value,
    text: `The suffix means ${number.scale}.${trap}`,
  };
}

function explainModelWord(text: string, statement: Statement): Explanation | null {
  const type = words(statement.text)[2]?.text ?? "";
  const model = findModel(type, statement.text);
  if (!model) return null;
  if (text === type) return { title: model.title, syntax: `.model name ${type}(...)`, text: "" };
  const parameter = findParameter(model, text);
  if (!parameter) return null;
  const initial = parameter.initial ? `Default ${parameter.initial}.` : "";
  return { title: parameter.name, syntax: "", text: `${parameter.summary}. ${initial}`.trim() };
}

function explainOption(text: string): Explanation | null {
  const [name, initial, summary] = OPTIONS.find(([known]) => known === text) ?? [];
  return name ? { title: name, syntax: "", text: `${summary}. Default ${initial}.` } : null;
}

function explainSourceWord(text: string): Explanation | null {
  const [name, syntax = "", summary = ""] =
    [...WAVEFORMS, ...SOURCE_WORDS].find(([known]) => known === text) ?? [];
  return name ? { title: name, syntax, text: `${summary}.` } : null;
}

/** Names that the netlist or its files define. */
function explainName(
  text: string,
  keyword: string,
  document: NetlistDocument,
  file: string | null,
): Explanation | null {
  const { own, others } = documentSymbols(document, file);
  const all = [own, ...others.values()];
  if (keyword.startsWith("x")) {
    const subcircuit = all.map(({ subcircuits }) => subcircuits.get(text)).find(Boolean);
    if (subcircuit) {
      const syntax = `.subckt ${subcircuit.name} ${subcircuit.ports.join(" ")}`;
      return { title: "Subcircuit", syntax, text: "" };
    }
  }
  if (keyword.startsWith(".")) return null;
  const type = all.flatMap(({ scopes }) => scopes.map(({ models }) => models.get(text))).find(Boolean);
  const title = type && findModel(type)?.title;
  return title ? { title, syntax: `.model ${text} ${type}(...)`, text: "" } : null;
}

function explainFunction(text: string): Explanation | null {
  const [name, syntax = "", summary = ""] = FUNCTIONS.find(([known]) => known === text) ?? [];
  return name ? { title: name, syntax, text: `${summary}.` } : null;
}

/** The statement at the cursor, also from its continuation lines. */
export function explainLine(text: string, position: number, hasTitle: boolean): Explanation | null {
  const { statements } = readLines(text, hasTitle);
  const lineEnd = text.indexOf("\n", position);
  const limit = lineEnd < 0 ? text.length : lineEnd;
  const statement = statements.findLast(({ from }) => from <= limit);
  const lineStart = text.lastIndexOf("\n", position - 1) + 1;
  if (!statement || statement.to < lineStart) return null;
  return explainStatement(statement.keyword);
}
