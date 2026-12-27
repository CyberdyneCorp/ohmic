/** The names that a netlist and its files define: nodes, models, subcircuits. */

import type { NetlistDocument } from "../../contracts";
import { findElement } from "../reference/elements";
import { isVerilog } from "./verilog";
import { readLines, type Statement, type Word, words } from "./lines";

export interface Subcircuit {
  name: string;
  ports: string[];
  parameters: string[];
}

/** What is known in the main circuit or in one subcircuit. */
export interface Scope {
  /** The subcircuit, or `null` for the main circuit. */
  subcircuit: Subcircuit | null;
  from: number;
  to: number;
  nodes: Set<string>;
  /** Names of elements in lower case. */
  elements: Set<string>;
  /** The type by the name of the model. */
  models: Map<string, string>;
  /** The whole statement of each model by its name. */
  cards: Map<string, string>;
  parameters: Set<string>;
}

export interface Symbols {
  /** The main circuit first. */
  scopes: Scope[];
  subcircuits: Map<string, Subcircuit>;
  functions: Set<string>;
  /** The names after `.lib` that start a section. */
  sections: string[];
}

const PARAMETERS = new Set([".param", ".params", ".parameters", ".csparam"]);

export function findSymbols(text: string, hasTitle: boolean): Symbols {
  return new Collector(text, hasTitle).symbols;
}

/** The scopes around a place, innermost first. */
export function scopesAt({ scopes }: Symbols, position: number): Scope[] {
  return scopes.filter(({ from, to }) => from <= position && position <= to).reverse();
}

class Collector {
  readonly symbols: Symbols = { scopes: [], subcircuits: new Map(), functions: new Set(), sections: [] };
  readonly #open: Scope[] = [];

  constructor(text: string, hasTitle: boolean) {
    this.#enter(null, 0, text.length);
    const { statements } = readLines(text, hasTitle);
    // Models may follow the elements that use them.
    const models = new Set<string>();
    for (const { keyword, text } of statements) {
      if (keyword === ".model") models.add(words(text)[1]?.text ?? "");
    }
    for (const statement of statements) this.#statement(statement, models);
  }

  #enter(subcircuit: Subcircuit | null, from: number, to: number): void {
    const scope: Scope = {
      ...{ subcircuit, from, to },
      ...{ nodes: new Set(), elements: new Set(), models: new Map(), cards: new Map(), parameters: new Set() },
    };
    this.symbols.scopes.push(scope);
    this.#open.push(scope);
  }

  #statement(statement: Statement, models: ReadonlySet<string>): void {
    const { keyword, text, from, to } = statement;
    const scope = this.#open.at(-1);
    if (!scope) return;
    const [, first, second] = words(text);
    if (!keyword.startsWith(".")) {
      const [name] = words(text);
      if (!name || !findElement(name.text)) return;
      scope.elements.add(name.text);
      for (const node of elementNodes(text, models)) scope.nodes.add(node.text);
    } else if (keyword === ".model" && first && second) {
      scope.models.set(first.text, second.text);
      scope.cards.set(first.text, text);
    } else if (keyword === ".subckt" || keyword === ".macro") {
      const subcircuit = readHeader(text);
      this.symbols.subcircuits.set(subcircuit.name, subcircuit);
      this.#enter(subcircuit, from, Number.POSITIVE_INFINITY);
      const inside = this.#open.at(-1);
      for (const port of subcircuit.ports) inside?.nodes.add(port);
      for (const parameter of subcircuit.parameters) inside?.parameters.add(parameter);
    } else if ((keyword === ".ends" || keyword === ".eom") && this.#open.length > 1) {
      scope.to = to;
      this.#open.pop();
    } else if (PARAMETERS.has(keyword)) {
      for (const name of assignedNames(text)) scope.parameters.add(name);
    } else if (keyword === ".func" && first) {
      this.symbols.functions.add(first.text);
    } else if (keyword === ".lib" && first && !second) {
      this.symbols.sections.push(first.text);
    }
  }
}

function readHeader(text: string): Subcircuit {
  const parts = words(text).slice(1);
  const [name] = parts;
  const names = parts.slice(1);
  const stop = names.findIndex(({ text }, at) => /^(params|optional):$/.test(text) || names[at + 1]?.text === "=");
  const ports = (stop < 0 ? names : names.slice(0, stop)).filter(({ kind }) => kind === "word");
  return {
    name: name?.text ?? "",
    ports: ports.map(({ text }) => text),
    parameters: assignedNames(text),
  };
}

/** The `name` of every `name=value`, but not of `==`. */
function assignedNames(text: string): string[] {
  const parts = words(text);
  const isAssigned = (at: number) => parts[at + 1]?.text === "=" && parts[at + 2]?.text !== "=";
  return parts.filter(({ kind }, at) => kind === "word" && isAssigned(at)).map(({ text }) => text);
}

/** The arguments before the first `name=value`, without brackets. */
export function positionalWords(text: string): Word[] {
  const parts = words(text).slice(1);
  const stop = parts.findIndex(({ text }, at) => text === "params:" || parts[at + 1]?.text === "=");
  return (stop < 0 ? parts : parts.slice(0, stop)).filter(({ kind }) => kind !== "symbol");
}

/** The words of an element that name nodes. */
export function elementNodes(text: string, models: ReadonlySet<string>): Word[] {
  const element = findElement(text);
  if (element?.letter === "u" && DIGITAL.test(text)) return digitalNodes(text);
  const positional = positionalWords(text);
  if (!element) return [];
  const count = nodeCount(element.letter, element.nodes, positional, models);
  return positional
    .slice(0, count)
    .map((word) => ({ ...word, text: word.text.replace(/^~/, "") }))
    .filter(({ kind, text }) => kind === "word" && text !== "null" && !text.startsWith("%"));
}

/** The digital devices of PSpice, by the type after the name. */
const DIGITAL =
  /^\S+\s+((buf|inv|n?and|n?or|n?xor)3?a?|(ao|oa)i?|(jk|d)ff(de)?|srff|dltch|f?stim|rom|ram|pln?(and|or|xor)c?|adc|dac|[np]btg|pullup|pulldn|dlyline|logicexp|pindly|constraint)\b/i;

/** The nodes between the ground node and the models. */
function digitalNodes(text: string): Word[] {
  // Blanks in place of the parameters keep the position of every word.
  const plain = text.replace(/\([^)]*\)/, (parameters) => " ".repeat(parameters.length));
  const positional = positionalWords(plain);
  const type = positional[0]?.text ?? "";
  const counts = /\(([^)]*)\)/.exec(text)?.[1]?.split(",").map((count) => Number(count) || 0) ?? [];
  // Commands or sections follow, so the parameters say how many nodes there are.
  const [first = 0, second = 0, third = 0] = counts;
  if (type === "stim" || type === "constraint") return positional.slice(3, 3 + first);
  if (type === "logicexp") return positional.slice(3, 3 + first + second);
  if (type === "pindly") return positional.slice(3, 3 + 2 * first + second + third);
  const models = /^(pull|fstim)/.test(type) ? 1 : 2;
  return positional.slice(3, -models);
}

const FORMS = new Set(["value", "poly", "table", "laplace", "vol", "cur"]);

function nodeCount(
  letter: string,
  nodes: number | null,
  positional: Word[],
  models: ReadonlySet<string>,
): number {
  // The last word is the model or the subcircuit.
  if (nodes === null) return positional.length - 1;
  if (letter === "q" && models.has(positional[4]?.text ?? "") && positional.length > 4) return 4;
  const third = positional[2];
  // The digital output of PSpice: `O1 node reference model dgtlnet=...`.
  if (letter === "o" && positional.length === 3) return 2;
  // `E1 a b value={...}` has no controlling nodes.
  if ("eg".includes(letter) && (third?.kind !== "word" || FORMS.has(third.text))) return 2;
  return nodes;
}

/** Symbols of every file, for one that is being edited. `null` is the netlist. */
export interface DocumentSymbols {
  own: Symbols;
  /** Of the other files and the netlist, by name. */
  others: Map<string | null, Symbols>;
}

export function documentSymbols(
  { text, files }: NetlistDocument,
  edited: string | null,
): DocumentSymbols {
  const others = new Map<string | null, Symbols>();
  if (edited !== null) others.set(null, findSymbols(text, true));
  for (const [name, content] of Object.entries(files)) {
    if (name !== edited && !isVerilog(name)) others.set(name, findSymbols(content, false));
  }
  const own = findSymbols(edited === null ? text : (files[edited] ?? ""), edited === null);
  return { own, others };
}
