/**
 * What can be typed at a place. `suggest` is a function of texts alone, so it
 * can be tested without an editor; `completionSource` connects it to CodeMirror.
 */

import { type Completion, type CompletionSource, snippetCompletion } from "@codemirror/autocomplete";
import type { NetlistDocument } from "../contracts";
import { commentStart, isCommentLine, readLines, type Word, words } from "./language/lines";
import { isIbis } from "./language/ibis";
import { isVerilog, type Kind, kindOf } from "./language/verilog";
import {
  type DocumentSymbols,
  documentSymbols,
  positionalWords,
  type Scope,
  type Subcircuit,
  scopesAt,
} from "./language/symbols";
import { ANALYSIS_NAMES, COMMANDS, OPTIONS } from "./reference/commands";
import { ELEMENTS, findElement, SOURCE_WORDS, WAVEFORMS } from "./reference/elements";
import { CONSTANTS, FUNCTIONS, RANDOM_FUNCTIONS } from "./reference/functions";
import { findModel, MODELS } from "./reference/models";
import { type LanguageReference, SYSTEM_VERILOG } from "./reference/systemverilog";
import { VERILOG_A } from "./reference/veriloga";

export interface Suggestions {
  /** Where the word starts that a suggestion replaces. */
  from: number;
  options: Completion[];
}

export interface Place {
  document: NetlistDocument;
  /** The file being edited, or `null` for the netlist. */
  file: string | null;
  position: number;
  /** Signals from the last check, such as `v(x1.out)`. */
  signals: string[];
}

const LEVELS = { file: "Outside of modules", module: "In a module", statement: "Statement", expression: "In an expression" };

/** What the editor offers in files of modules. */
const LANGUAGES: Partial<Record<Kind, readonly LanguageReference[]>> = {
  ...{ system: SYSTEM_VERILOG, analog: VERILOG_A, mixed: VERILOG_A },
};

/** Words of a language of modules, except in comments and texts. */
function languageWords(language: readonly LanguageReference[], text: string, position: number): Suggestions | null {
  const before = text.slice(0, position);
  const isHidden = /\/\/[^\n]*$/.test(before) || before.lastIndexOf("/*") > before.lastIndexOf("*/");
  const line = before.slice(before.lastIndexOf("\n") + 1);
  if (isHidden || (line.match(/(?<!\\)"/g)?.length ?? 0) % 2 === 1) return null;
  const typed = /\$?\w*$/.exec(before)?.[0] ?? "";
  // A number, a macro and a member of something are not words of the language.
  if (/^\d/.test(typed) || /[`.']$/.test(before.slice(0, position - typed.length))) return null;
  // All that is known of Verilog-A begins with a dollar sign. It should not hide between other names.
  if (language === VERILOG_A && !typed.startsWith("$")) return null;
  const options = language.flatMap(({ words: [first = "", ...others], level, syntax, summary, template }) => {
    // Functions that share an entry take the same arguments.
    const labels = template.startsWith(`${first}(`) ? [first, ...others] : [first];
    return labels.map((label) =>
      snippetCompletion(numberFields(template.replace(first, () => label)), {
        ...{ label, type: level === "expression" ? "function" : "keyword", detail: LEVELS[level], info: `${syntax}\n${summary}` },
      }),
    );
  });
  return { from: position - typed.length, options };
}

/** The text of the open statement up to the cursor, with the word being typed. */
interface Before {
  /** Without the word being typed. */
  text: string;
  typed: string;
  parts: Word[];
}

export function suggest({ document, file, position, signals }: Place): Suggestions | null {
  if (isVerilog(file)) {
    const language = LANGUAGES[kindOf(file)];
    return language ? languageWords(language, document.files[file ?? ""] ?? "", position) : null;
  }
  if (isIbis(file)) return null;
  const text = file === null ? document.text : (document.files[file] ?? "");
  const before = statementBefore(text, position, file === null);
  if (!before) return null;
  const symbols = documentSymbols(document, file);
  const known = new Known(symbols, scopesAt(symbols.own, position), signals, Object.keys(document.files));
  const options = suggestions(before, known);
  return options.length > 0 ? { from: position - before.typed.length, options } : null;
}

/** `null` in the title, in comments, in scripts and after `.end`. */
export function statementBefore(text: string, position: number, hasTitle: boolean): Before | null {
  const lines = text.slice(0, position).split("\n");
  const last = lines.pop() ?? "";
  if (hasTitle && lines.length === 0) return null;
  if (isCommentLine(last) || commentStart(last) < last.length) return null;
  const { scripts, end } = readLines(text, hasTitle);
  if (scripts.some(({ from, to }) => from < position && position <= to)) return null;
  if (end !== null && position > text.indexOf("\n", end) && text.indexOf("\n", end) >= 0) return null;
  let statement = last.trimStart();
  while (statement.startsWith("+") && lines.length > 0) {
    const line = lines.pop() ?? "";
    if (line.trim() === "" || isCommentLine(line)) continue;
    statement = `${line.slice(0, commentStart(line)).trim()} ${statement.slice(1)}`;
  }
  const typed = /[^\s,()={}'"[\]~*/+<>?:&|!%^]*$/.exec(statement)?.[0] ?? "";
  const rest = statement.slice(0, statement.length - typed.length);
  return { text: rest, typed, parts: words(rest) };
}

function suggestions(before: Before, known: Known): Completion[] {
  const { text, parts, typed } = before;
  if (text.trim() === "") return typed.startsWith(".") ? commands() : elements(typed, known);
  const signal = insideSignal(text);
  if (signal) return signal === "v" ? known.voltages() : known.currents();
  const keyword = parts[0]?.text ?? "";
  if (/^b.*\sfile\s*=\s*$/i.test(text)) return known.files();
  if (insideExpression(text, keyword)) return expressionWords(known);
  return keyword.startsWith(".")
    ? commandArguments(keyword, before, known)
    : elementArguments(before, known);
}

/** `v` or `i` between `v(` and its `)`. */
function insideSignal(text: string): string | null {
  return /(?:^|[^\w])([vi])(?:m|db|p|r|i)?\([^()]*$/i.exec(text)?.[1]?.toLowerCase() ?? null;
}

const DEFINING = new Set([".param", ".params", ".parameters", ".csparam"]);

function insideExpression(text: string, keyword: string): boolean {
  const braces = [...text].reduce((open, c) => open + (c === "{" ? 1 : c === "}" ? -1 : 0), 0);
  const quotes = text.split("'").length - 1;
  if (braces > 0 || quotes % 2 === 1) return true;
  if (keyword === ".if" || keyword === ".elseif") return true;
  const afterEquals = /=[^=]*$/.exec(text)?.[0];
  if (afterEquals === undefined) return false;
  // `.param a=1 b` starts another name.
  if (DEFINING.has(keyword) || keyword === ".func") return !/[\w)}']\s+$/.test(afterEquals);
  // So does a buffer with an IBIS file. Another `B` has an expression.
  if (/\sfile\s*=/i.test(text)) return /=\s*$/.test(afterEquals);
  return keyword.startsWith("b");
}

function commands(): Completion[] {
  return COMMANDS.map(({ name, group, summary, template, syntax }) =>
    snippetCompletion(numberFields(template), {
      ...{ label: `.${name}`, type: "command", detail: group, info: `${syntax}\n${summary}` },
      boost: group === "Analyses" ? 1 : 0,
    }),
  );
}

/** Whole elements, for a line that has only a letter so far. */
function elements(typed: string, known: Known): Completion[] {
  if (typed.length > 1) return [];
  return ELEMENTS.map(({ letter, title, syntax, summary, template }) => {
    const name = `${letter.toUpperCase()}\${${known.freeNumber(letter)}}`;
    return snippetCompletion(numberFields(template.replace(/^\w\$\{1\}/, () => name)), {
      ...{ label: letter.toUpperCase(), type: "element", detail: title, info: `${syntax}\n${summary}` },
    });
  });
}

/** Turns `${5}` into `${1:5}`: CodeMirror takes a number alone for an order. */
export function numberFields(template: string): string {
  let count = 0;
  return template.replace(/\$\{([^{}]*)\}/g, (_, text) => `\${${++count}:${text}}`);
}

function expressionWords(known: Known): Completion[] {
  return [
    ...known.parameters(),
    ...[...known.functions()].map((name) => call(name, `${name}(...)`, "Defined by .func")),
    ...[...FUNCTIONS, ...RANDOM_FUNCTIONS].map(([name, syntax, summary]) => call(name, syntax, summary)),
    ...CONSTANTS.map(([name, detail]) => ({ label: name, type: "constant", detail })),
    call("v", "v(node)", "Voltage of a node"),
    call("i", "i(source)", "Current of a source or inductor"),
  ];
}

const call = (name: string, syntax: string, detail: string): Completion =>
  snippetCompletion(`${name}(\${})`, { label: name, type: "function", detail, info: syntax });

const word = (label: string, detail = ""): Completion => ({ label, type: "keyword", detail });
const SWEEPS = [
  word("dec", "Points per decade"),
  word("oct", "Points per octave"),
  word("lin", "Points in total"),
];
const SIGNALS = [
  call("v", "v(node) or v(a,b)", "Voltage"),
  call("i", "i(source)", "Current"),
  ...[
    ["m", "Magnitude"],
    ["db", "Decibels"],
    ["p", "Phase"],
    ["r", "Real part"],
    ["i", "Imaginary part"],
  ].map(([suffix, detail]) => call(`v${suffix}`, `v${suffix}(node)`, detail ?? "")),
];
const ANALYSES = ANALYSIS_NAMES.map((name) => word(name));
const EVENTS: [string, string][] = [
  ["max", "Largest value"],
  ["min", "Smallest value"],
  ["pp", "Peak to peak"],
  ["avg", "Mean value"],
  ["rms", "Root mean square"],
  ["integ", "Integral"],
  ["max_at", "Where the largest value is"],
  ["min_at", "Where the smallest value is"],
  ["find", "A value at a point"],
  ["when", "When something happens"],
  ["deriv", "Slope"],
  ["trig", "Start of a time difference"],
  ["targ", "End of a time difference"],
  ["param", "Expression of measurements"],
];
const MEASURES = [
  ...EVENTS.map(([name, detail]) => word(name, detail)),
  ...["at", "val", "from", "to", "rise", "fall", "cross", "td"].map((name) => assign(name)),
];

function assign(name: string, detail = "", info = ""): Completion {
  return { label: name, type: "property", detail, apply: `${name}=`, ...(info && { info }) };
}

const PNOISE_SETTINGS = [
  assign("fund", "frequency", "The fundamental, or a first guess of it"),
  assign("settle", "seconds", "Transient analysis before the search"),
  assign("points", "count", "Least number of time steps in a period"),
  assign("harmonic", "number", "The harmonic next to which the noise is"),
  assign("input", "number", "The harmonic next to which the input is"),
  assign("osc", "node", "Where an oscillator shows its oscillation"),
  assign("f2", "frequency", "A second tone; the steady state is then that of .hb"),
  assign("harmonics", "count", "The highest harmonic, with f2"),
  assign("harmonics2", "count", "The highest harmonic of f2"),
  assign("order", "count", "The highest order of a product, with f2"),
  assign("harmonic2", "number", "The multiple of f2 next to which the noise is"),
  assign("input2", "number", "The multiple of f2 next to which the input is"),
];
const CONVERSION_SETTINGS = [
  assign("fund", "frequency", "The fundamental"),
  assign("harmonics", "count", "The highest harmonic"),
  assign("harmonic", "number", "The harmonic next to which the output is"),
  assign("input", "number", "The harmonic next to which the small signals are"),
  assign("points", "count", "Least number of times per period"),
  assign("iterations", "count", "Limit on the iterations for the steady state"),
  assign("f2", "frequency", "A second tone"),
  assign("harmonics2", "count", "The highest harmonic of f2"),
  assign("order", "count", "The highest order of a product, with f2"),
  assign("harmonic2", "number", "The multiple of f2 next to which the output is"),
  assign("input2", "number", "The multiple of f2 next to which the small signals are"),
];
const PULL_ARGUMENTS = [
  word("polar", "Magnitude, then phase in degrees"),
  word("rect", "Real, then imaginary part"),
  assign("fund", "frequency", "The fundamental"),
  assign("harmonics", "count", "The highest harmonic"),
  assign("points", "count", "Least number of times per period"),
  assign("iterations", "count", "Limit on the iterations at each impedance"),
  assign("pull", "port", "load or source: the port that is pulled"),
  assign("f2", "frequency", "A second tone, for intermodulation"),
  assign("level2", "decibels", "The second tone of the source, relative to the first"),
  assign("harmonics2", "count", "The highest harmonic of the second tone"),
  assign("order", "count", "The highest order of the products of two tones"),
  assign("gamma0", "(magnitude,degrees)", "Reflection coefficient at the difference of two tones"),
  assign("tuner", "file", "Touchstone file for all frequencies away from the fundamental"),
  assign("files", "(file,...)", "Touchstone files of a measured tuner, in place of a grid"),
  assign("gamma2", "(magnitude,degrees)", "Reflection coefficient at the second harmonic"),
  assign("gammah", "(magnitude,degrees)", "Reflection coefficient at the other harmonics"),
  assign("other", "(magnitude,degrees)", "Reflection coefficient of the other port"),
  assign("supply", "(source,...)", "Sources that count for the efficiency"),
  assign("search", "step", "Last step of the search for an optimum"),
];

const ENVELOPE_SETTINGS = [
  assign("tones", "f1 [f2]", "The carrier, and a second one"),
  assign("nharms", "n1 [n2]", "The highest harmonic of each carrier"),
  assign("env_step", "seconds", "The time between two results, and the longest step"),
  assign("env_stop", "seconds", "The end"),
  assign("intmodmax", "count", "The highest order of the products of two carriers"),
  assign("harmonic", "number", "The multiple of the first carrier that the results are about"),
  assign("harmonic2", "number", "The multiple of the second carrier"),
  assign("from", "seconds", "Where the spectrum and the summary begin"),
  assign("window", "hann|rect", "The window of the spectrum"),
  assign("out", "node|(node,node)", "The voltage whose power and symbols count"),
  assign("load", "ohms", "The resistance for the power, 50 unless given"),
  assign("channel", "hertz", "The width of a channel"),
  assign("spacing", "hertz", "The distance of the neighbouring channels"),
  assign("signal", "source", "The source with vmrf that the output should follow"),
  assign("ref", "node", "A voltage that the output should follow, with rate"),
  assign("rate", "hertz", "The symbols per second, with ref"),
];

type CommandArguments = (before: Before, known: Known) => Completion[];

/** What can follow each statement, by how many arguments it has. */
const COMMAND_ARGUMENTS: Record<string, CommandArguments> = {
  ac: ({ parts }) => (parts.length === 1 ? SWEEPS : []),
  sp: ({ parts }) => (parts.length === 1 ? SWEEPS : []),
  stb: ({ parts }, known) => (parts.length === 1 ? known.elements("v") : parts.length === 2 ? SWEEPS : []),
  disto: ({ parts }) => (parts.length === 1 ? SWEEPS : []),
  dc: ({ parts }, known) =>
    parts.length === 1 || parts.length === 5 ? [...known.elements("vir"), word("temp")] : [],
  tran: ({ parts }) => (parts.length >= 3 ? [word("uic", "Start from the ic= values")] : []),
  noise: ({ text }, known) =>
    text.endsWith(") ") ? known.elements("vi") : text.includes(")") ? SWEEPS : SIGNALS.slice(0, 1),
  pnoise: ({ text }, known) =>
    /[)=]/.test(text) ? [...SWEEPS, ...known.elements("vi"), ...PNOISE_SETTINGS] : SIGNALS.slice(0, 1),
  pac: ({ parts }) => (parts.length === 1 ? SWEEPS : CONVERSION_SETTINGS),
  pxf: ({ text }) => (/[)=]/.test(text) ? [...SWEEPS, ...CONVERSION_SETTINGS] : SIGNALS.slice(0, 1)),
  loadpull: (_before, known) => [...known.elements("v"), ...PULL_ARGUMENTS],
  env: () => ENVELOPE_SETTINGS,
  tf: ({ text }, known) => (text.includes(")") ? known.elements("vi") : SIGNALS.slice(0, 2)),
  sens: ({ text }) =>
    text.includes(")") ? [word("ac", "Over frequency"), ...SWEEPS] : SIGNALS.slice(0, 2),
  pz: ({ parts }, known) => polesArguments(parts.length, known),
  step: stepArguments,
  meas: ({ parts }) => (parts.length === 1 ? ANALYSES : parts.length === 2 ? [] : [...MEASURES, ...SIGNALS]),
  four: ({ parts }) => (parts.length > 1 ? SIGNALS.slice(0, 2) : []),
  save: () => [word("all"), ...SIGNALS],
  print: ({ parts }) => (parts.length === 1 ? ANALYSES : SIGNALS),
  model: modelArguments,
  options: optionArguments,
  ic: () => SIGNALS.slice(0, 1),
  nodeset: () => SIGNALS.slice(0, 1),
  global: (_before, known) => known.nodes(),
  include: ({ parts }, known) => (parts.length === 1 ? known.files() : []),
  hdl: ({ parts }, known) => (parts.length === 1 ? known.files() : []),
  parasitics: ({ parts }, known) => (parts.length === 1 ? known.files() : []),
  lib: ({ parts }, known) => (parts.length === 1 ? known.files() : known.sections(parts[1]?.text ?? "")),
};
const SAME: Record<string, string> = {
  ...{ measure: "meas", plot: "print", option: "options", opt: "options", inc: "include", incl: "include" },
};

function commandArguments(keyword: string, before: Before, known: Known): Completion[] {
  const name = keyword.slice(1);
  return COMMAND_ARGUMENTS[SAME[name] ?? name]?.(before, known) ?? [];
}

function polesArguments(count: number, known: Known): Completion[] {
  if (count < 5) return known.nodes();
  if (count === 5) return [word("vol", "Driven by a voltage"), word("cur", "Driven by a current")];
  return count === 6 ? [word("pz", "Poles and zeros"), word("pol", "Poles"), word("zer", "Zeros")] : [];
}

function stepArguments({ parts }: Before, known: Known): Completion[] {
  const previous = parts.at(-1)?.text ?? "";
  if (previous === "param") return known.parameters();
  const start = [word("param", "A parameter"), word("temp", "The temperature"), ...known.elements("vircl")];
  if (parts.length === 1) return [...start, word("dec"), word("oct"), word("lin")];
  if (["dec", "oct", "lin"].includes(previous)) return start;
  return [word("list", "Values one by one")];
}

function modelArguments({ text, parts }: Before, known: Known): Completion[] {
  if (parts.length === 1) return [];
  if (parts.length === 2) {
    return MODELS.filter(({ levels }) => !levels).flatMap(({ types, title }) =>
      types.map((type) => ({ label: type, type: "type", detail: title, apply: `${type}(` })),
    );
  }
  if (parts.at(-1)?.text === "=") return known.parameters();
  const model = findModel(parts[2]?.text ?? "", text);
  const given = givenNames(parts);
  const free = model?.parameters.filter((p) => ![p.name, ...p.aliases].some((name) => given.has(name)));
  return (free ?? []).map(({ name, initial, summary }) =>
    assign(name, summary, initial ? `Default ${initial}` : ""),
  );
}

function optionArguments({ parts }: Before): Completion[] {
  if (parts.at(-1)?.text === "=") {
    const name = parts.at(-2)?.text;
    if (name === "method") return [word("trap"), word("gear")];
    return name === "moscharge" ? [word("meyer"), word("conserving")] : [];
  }
  const given = givenNames(parts);
  return OPTIONS.filter(([name]) => !given.has(name)).map(([name, initial, summary]) =>
    assign(name, summary, `Default ${initial}`),
  );
}

const givenNames = (parts: Word[]): Set<string> =>
  new Set(parts.filter((_, at) => parts[at + 1]?.text === "=").map(({ text }) => text));

function elementArguments({ text, parts }: Before, known: Known): Completion[] {
  const element = findElement(text);
  if (!element || parts.at(-1)?.text === "=") return [];
  const { letter, nodes, models } = element;
  const count = positionalWords(text).length;
  if (letter === "x") return subcircuitArguments(text, count, known);
  if (letter === "a") return [...known.nodes(), ...known.models(models)];
  if (letter === "k") return known.elements("l");
  const isFourth = letter === "q" && count === 3;
  if (nodes !== null && count < nodes) return known.nodes();
  const given = givenNames(parts);
  const parameters = element.parameters.filter((name) => !given.has(name)).map((name) => assign(name));
  if ("fhw".includes(letter) && count === 2) return known.elements("v");
  const isModel = count === nodes || (letter === "w" && count === 3);
  if (isModel && models.length > 0) {
    const own = known.models(models);
    if (isFourth) return own;
    // Resistors and capacitors need no model.
    return "rcl".includes(letter) ? [...own, ...known.parameterValues()] : own;
  }
  if ("vi".includes(letter)) return [...sourceWords(), ...parameters];
  return parameters;
}

function subcircuitArguments(text: string, count: number, known: Known): Completion[] {
  const named = positionalWords(text).at(-1)?.text ?? "";
  const subcircuit = known.subcircuit(named);
  if (subcircuit && count > subcircuit.ports.length) {
    return subcircuit.parameters.map((name) => assign(name));
  }
  return [...known.subcircuits(count), ...known.nodes()];
}

function sourceWords(): Completion[] {
  return [
    ...SOURCE_WORDS.map(([name, , detail]) => word(name, detail)),
    ...WAVEFORMS.map(([name, syntax, detail]) => call(name, syntax, detail)),
  ];
}

/** The names of the netlist, as completions. */
class Known {
  readonly #symbols: DocumentSymbols;
  readonly #scopes: Scope[];
  readonly #signals: string[];
  readonly #files: string[];

  constructor(symbols: DocumentSymbols, scopes: Scope[], signals: string[], files: string[]) {
    this.#symbols = symbols;
    this.#scopes = scopes;
    this.#signals = signals;
    this.#files = files;
  }

  nodes(): Completion[] {
    const names = new Set(["0", ...(this.#scopes[0]?.nodes ?? [])]);
    return [...names].map((name) => ({ label: name, type: "node", detail: name === "0" ? "Ground" : "Node" }));
  }

  /** For `v(`: also the nodes inside subcircuits that the last check found. */
  voltages(): Completion[] {
    return merge(this.nodes(), this.#fromSignals("v", "Node"));
  }

  currents(): Completion[] {
    return merge(this.elements("vl"), this.#fromSignals("i", "Branch"));
  }

  #fromSignals(kind: string, detail: string): Completion[] {
    const names = this.#signals.flatMap((name) => /^([vi])\((.*)\)$/.exec(name)?.slice(1, 3) ?? []);
    const found = names.filter((_, at) => at % 2 === 1 && names[at - 1] === kind);
    return found.map((label) => ({ label, type: kind === "v" ? "node" : "element", detail }));
  }

  elements(letters: string): Completion[] {
    const names = [...(this.#scopes[0]?.elements ?? [])].filter((name) => letters.includes(name.charAt(0)));
    return names.map((label) => ({ label, type: "element", detail: findElement(label)?.title ?? "" }));
  }

  /** The first number that makes a new name, such as 3 after `r1` and `r2`. */
  freeNumber(letter: string): number {
    let number = 1;
    while (this.#scopes[0]?.elements.has(`${letter}${number}`)) number++;
    return number;
  }

  /** The main circuits of all files are one, and are seen from everywhere. */
  #visible(): Scope[] {
    const others = [...this.#symbols.others.values()].flatMap(({ scopes }) => scopes.slice(0, 1));
    return [...this.#scopes, ...others];
  }

  models(types: string[]): Completion[] {
    const found = new Map(this.#visible().flatMap(({ models }) => [...models]));
    const fitting = [...found].filter(([, type]) => types.includes(type));
    return fitting.map(([label, detail]) => ({ label, type: "type", detail }));
  }

  parameters(): Completion[] {
    const names = new Set(this.#visible().flatMap(({ parameters }) => [...parameters]));
    return [...names].map((label) => ({ label, type: "variable", detail: "Parameter" }));
  }

  /** The parameters as values of an element. */
  parameterValues(): Completion[] {
    return this.parameters().map((option) => ({ ...option, label: `{${option.label}}` }));
  }

  functions(): Set<string> {
    const all = [this.#symbols.own, ...this.#symbols.others.values()];
    return new Set(all.flatMap(({ functions }) => [...functions]));
  }

  #allSubcircuits(): Subcircuit[] {
    const all = [this.#symbols.own, ...this.#symbols.others.values()];
    return all.flatMap(({ subcircuits }) => [...subcircuits.values()]);
  }

  subcircuit(name: string): Subcircuit | undefined {
    return this.#allSubcircuits().find((subcircuit) => subcircuit.name === name);
  }

  /** Those with as many ports as there are nodes already come first. */
  subcircuits(nodes: number): Completion[] {
    return this.#allSubcircuits().map(({ name, ports }) => ({
      ...{ label: name, type: "type", detail: `Subcircuit ${ports.join(" ")}` },
      boost: ports.length === nodes ? 2 : -1,
    }));
  }

  files(): Completion[] {
    return this.#files.map((label) => ({ label, type: "file", detail: "File", apply: quoted(label) }));
  }

  sections(file: string): Completion[] {
    const name = file.replaceAll('"', "");
    const found = [...this.#symbols.others].find(([other]) => other?.toLowerCase() === name.toLowerCase());
    return (found?.[1].sections ?? []).map((section) => word(section, "Section"));
  }
}

const quoted = (name: string) => (/[\s,;=()]/.test(name) ? `"${name}"` : name);

function merge(first: Completion[], second: Completion[]): Completion[] {
  const known = new Set(first.map(({ label }) => label));
  return [...first, ...second.filter(({ label }) => !known.has(label))];
}

/** For CodeMirror. `place` gives everything but the position. */
export function completionSource(place: () => Omit<Place, "position">): CompletionSource {
  return ({ pos, explicit }) => {
    const found = suggest({ ...place(), position: pos });
    if (!found) return null;
    // Without a request, only a word that has started opens the list.
    if (found.from === pos && !explicit) return null;
    return { ...found, validFor: /^[\w.#$-]*$/ };
  };
}

