/**
 * Colours for netlists, line by line. The rules are those of
 * `crates/ohmic-syntax`: what the simulator does not read looks like a comment,
 * and a statement that it does not know looks wrong.
 */

import { findCommand, WITHOUT_EFFECT } from "../reference/commands";
import { findElement, SOURCE_WORDS, WAVEFORMS } from "../reference/elements";
import { CONSTANTS, isFunction } from "../reference/functions";
import { findModel } from "../reference/models";
import { commentStart, firstWord, isCommentLine } from "./lines";
import { parseNumber } from "./number";

export type TokenStyle =
  | "title"
  | "comment"
  | "command"
  | "invalid"
  | "element"
  | "node"
  | "number"
  | "name"
  | "keyword"
  | "function"
  | "constant"
  | "string"
  | "operator"
  | "punctuation"
  | "text";

export interface Token {
  from: number;
  to: number;
  style: TokenStyle;
}

export interface LineState {
  /** Whether the next line is a title. */
  readonly title: boolean;
  /** `script` between `.control` and `.endc`, `ended` after `.end`. */
  readonly mode: "statements" | "script" | "ended";
  /** The first word of the open statement, which `+` continues. */
  readonly keyword: string;
  /** How many arguments the open statement has so far. */
  readonly count: number;
  /** Open `{` and `'`, innermost last. */
  readonly open: string;
  /** Whether the rest of the statement is an expression without quotes. */
  readonly expression: boolean;
  /** Whether the netlist chose the dialect of another program. */
  readonly foreign: boolean;
  /** Whether `.hdl` or `.osdi` read modules, whose names can stand in `.model`. */
  readonly modules: boolean;
}

/** The colours know the language of ngspice only, so in others nothing looks wrong. */
const FOREIGN = /^\s*\.opt\w*\s(?:.*\s)?dialect\s*=\s*(?:hspice|pspice|ltspice)\b/i;

export function startState(hasTitle: boolean): LineState {
  return {
    ...{ title: hasTitle, mode: "statements", keyword: "" },
    ...{ count: 0, open: "", expression: false, foreign: false, modules: false },
  };
}

const SOURCES = new Set([...SOURCE_WORDS, ...WAVEFORMS].map(([name]) => name).concat("sine"));
const CONSTANT_NAMES = new Set(CONSTANTS.map(([name]) => name).concat("time"));
const DEFINING = new Set([".param", ".params", ".parameters", ".csparam", ".func"]);
const CONDITIONS = new Set([".if", ".elseif"]);
const FILES = new Set([".include", ".inc", ".incl", ".lib", ".endl", ".hdl", ".osdi", ".pre_osdi", ".parasitics"]);
/** Voltages and currents, and parts of them. */
const SIGNAL = /^[vi](m|db|p|r|i)?$/;
const COMMAND_WORDS = new Set(
  (
    "dec oct lin list param uic cur vol pol zer pz op dc ac tran noise tf sens sp disto stb pss hb pnoise pac pxf loadpull env polar rect all trig targ find " +
    "when deriv avg rms integ min max pp min_at max_at at val rise fall cross last from to td"
  ).split(" "),
);
const ELEMENT_WORDS = new Set("on off value poly table laplace params: null".split(" "));

/** The coloured pieces of a line, and what the next line needs to know. */
export function tokenizeLine(line: string, state: LineState): { tokens: Token[]; state: LineState } {
  const whole = (style: TokenStyle): Token[] => {
    const from = line.search(/\S/);
    return from < 0 ? [] : [{ from, to: line.trimEnd().length, style }];
  };
  if (state.title) return { tokens: whole("title"), state: { ...state, title: false } };
  if (state.mode === "ended" || isCommentLine(line)) return { tokens: whole("comment"), state };
  if (line.trim() === "") return { tokens: [], state };
  const word = firstWord(line);
  if (state.mode === "script") {
    if (word !== ".endc") return { tokens: scriptTokens(line), state };
    return { tokens: whole("command"), state: { ...state, mode: "statements" } };
  }
  if (word === ".control") return { tokens: whole("command"), state: { ...state, mode: "script" } };
  if (word === ".end") return { tokens: whole("command"), state: { ...state, mode: "ended" } };
  const lexer = new Lexer(line, { ...state, foreign: state.foreign || FOREIGN.test(line) });
  lexer.run();
  const { tokens, state: next } = lexer;
  if (!next.foreign) return { tokens, state: next };
  return {
    tokens: tokens.map((token) => (token.style === "invalid" ? { ...token, style: "name" } : token)),
    state: next,
  };
}

function scriptTokens(line: string): Token[] {
  const tokens: Token[] = [];
  let isFirst = true;
  for (const { 0: text, index } of line.matchAll(/"[^"]*"|\$&?[\w.()]+|[^\s"$=(),]+/g)) {
    const style = scriptStyle(text, isFirst);
    isFirst = false;
    if (style !== "text") tokens.push({ from: index, to: index + text.length, style });
  }
  return tokens;
}

function scriptStyle(text: string, isFirst: boolean): TokenStyle {
  if (isFirst) return "keyword";
  if (text.startsWith('"')) return "string";
  if (text.startsWith("$")) return "name";
  return parseNumber(text) ? "number" : "text";
}

type Writable<T> = { -readonly [Key in keyof T]: T[Key] };

class Lexer {
  readonly tokens: Token[] = [];
  readonly state: Writable<LineState>;
  readonly #line: string;
  /** The statement ends here, and a comment may follow. */
  readonly #end: number;
  #at = 0;
  /** Whether the names up to `)` are nodes or elements. */
  #signal = false;

  constructor(line: string, state: LineState) {
    this.#line = line;
    this.#end = commentStart(line);
    this.state = { ...state };
  }

  run(): void {
    this.#skipSpace();
    if (this.#at < this.#end) {
      if (this.#line[this.#at] === "+") this.#push(1, "punctuation");
      else this.#start();
    }
    this.#skipSpace();
    while (this.#at < this.#end) {
      this.#next();
      this.#skipSpace();
    }
    if (this.#end < this.#line.length) {
      const to = this.#line.trimEnd().length;
      this.tokens.push({ from: this.#end, to, style: "comment" });
    }
  }

  /** The word that says what the statement is. */
  #start(): void {
    const [text = ""] = this.#match(/[^\s,()={}'"]+/y) ?? [];
    const keyword = text.toLowerCase();
    Object.assign(this.state, { keyword, count: 0, open: "" });
    this.state.expression = DEFINING.has(keyword) || CONDITIONS.has(keyword);
    this.state.modules ||= [".hdl", ".osdi", ".pre_osdi"].includes(keyword);
    this.#push(text.length || 1, startStyle(keyword));
  }

  #next(): void {
    const { keyword, open, expression } = this.state;
    if (FILES.has(keyword) || keyword === ".title") {
      const length = this.#end - this.#at;
      this.#push(length, keyword === ".title" ? "title" : "string");
    } else if (open !== "" || expression) {
      this.#expression();
    } else {
      this.#argument();
    }
  }

  #argument(): void {
    const character = this.#line[this.#at] ?? "";
    if (this.#opening(character)) return;
    if (character === "=") return this.#equals();
    if ("(),[]}~".includes(character)) return this.#symbol(character);
    const [word = character] = this.#match(/[^\s,()={}'"[\]]+/y) ?? [];
    this.#push(word.length, this.#argumentStyle(word.toLowerCase(), this.#at + word.length));
    if (!this.#follows("=", this.#at)) this.state.count++;
  }

  #argumentStyle(word: string, end: number): TokenStyle {
    if (this.#follows("=", end)) return "name";
    if (this.#signal) return "node";
    // The value of `name=`, which is no node.
    const isValue = this.#line.slice(0, this.#at).trimEnd().endsWith("=");
    if (isValue) return parseNumber(word) ? "number" : "text";
    if (this.#line[end] === "(" && SIGNAL.test(word)) return this.#startSignal();
    const { keyword, count, modules } = this.state;
    if (modules && keyword === ".model" && count === 1 && !findModel(word)) return "name";
    return keyword.startsWith(".")
      ? commandArgument(keyword, word, count)
      : elementArgument(keyword, word, count);
  }

  /** One piece of an expression. */
  #expression(): void {
    const character = this.#line[this.#at] ?? "";
    const { open } = this.state;
    if (character === "'" && open.endsWith("'")) return this.#close(character);
    if (character === "}" && open.endsWith("{")) return this.#close(character);
    if (this.#opening(character)) return;
    if (this.#signal && !"(),".includes(character)) {
      const [name = character] = this.#match(/[^\s,(){}']+/y) ?? [];
      return this.#push(name.length, "node");
    }
    const number = this.#match(/(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?[\p{L}\d_.#$@]*/iuy)?.[0];
    if (number) return this.#push(number.length, parseNumber(number) ? "number" : "invalid");
    const name = this.#match(/[\p{L}_@#$][\p{L}\d_.#$@]*/uy)?.[0];
    if (name) return this.#push(name.length, this.#nameStyle(name.toLowerCase()));
    if (character === "=") return this.#push(1, "operator");
    if ("(),".includes(character)) return this.#symbol(character);
    this.#push(1, "operator");
  }

  #nameStyle(name: string): TokenStyle {
    const end = this.#at + name.length;
    const { open, keyword } = this.state;
    if (this.#line[end] === "(") {
      if (name === "v" || name === "i") return this.#startSignal();
      // `.func f(x)` names a function of its own.
      return isFunction(name) || DEFINING.has(keyword) ? "function" : "text";
    }
    const defines = open === "" && DEFINING.has(keyword);
    if (defines && this.#follows("=", end) && !this.#follows("==", end)) return "name";
    return CONSTANT_NAMES.has(name) ? "constant" : "text";
  }

  #startSignal(): TokenStyle {
    this.#signal = true;
    return "function";
  }

  /** Quotes and braces. */
  #opening(character: string): boolean {
    if (character === '"') {
      const close = this.#line.indexOf('"', this.#at + 1);
      const to = close < 0 || close >= this.#end ? this.#end : close + 1;
      this.#push(to - this.#at, "string");
      return true;
    }
    if (character !== "{" && character !== "'") return false;
    if (this.state.open === "") this.state.count++;
    this.state.open += character;
    this.#push(1, "punctuation");
    return true;
  }

  #close(character: string): void {
    this.state.open = this.state.open.slice(0, -1);
    this.#push(character.length, "punctuation");
  }

  #symbol(character: string): void {
    if (character === ")") this.#signal = false;
    this.#push(1, "punctuation");
  }

  /** The values of `B1 a 0 v=...` run on without quotes. */
  #equals(): void {
    const { from = 0, to = 0 } = this.tokens.at(-1) ?? {};
    const name = this.#line.slice(from, to).toLowerCase();
    const letter = this.state.keyword.charAt(0);
    const running = { b: ["v", "i"], e: ["value", "vol"], g: ["value", "cur"] }[letter];
    this.#push(1, "operator");
    this.state.expression = running?.includes(name) ?? false;
  }

  #match(pattern: RegExp): RegExpExecArray | null {
    pattern.lastIndex = this.#at;
    const found = pattern.exec(this.#line);
    return found && found.index + found[0].length <= this.#end ? found : null;
  }

  #follows(text: string, from: number): boolean {
    return this.#line.slice(from, this.#end).trimStart().startsWith(text);
  }

  #push(length: number, style: TokenStyle): void {
    const from = this.#at;
    this.#at = Math.min(from + length, this.#end);
    if (style !== "text") this.tokens.push({ from, to: this.#at, style });
  }

  #skipSpace(): void {
    while (this.#at < this.#end && /\s/.test(this.#line[this.#at] ?? "")) this.#at++;
  }
}

function startStyle(keyword: string): TokenStyle {
  if (!keyword.startsWith(".")) return findElement(keyword) ? "element" : "invalid";
  const name = keyword.slice(1);
  if (WITHOUT_EFFECT.has(name)) return "comment";
  return findCommand(name) ? "command" : "invalid";
}

function elementArgument(keyword: string, word: string, count: number): TokenStyle {
  const letter = keyword.charAt(0);
  if (ELEMENT_WORDS.has(word)) return "keyword";
  if ("vi".includes(letter) && SOURCES.has(word)) return "keyword";
  const nodes = findElement(keyword)?.nodes ?? Number.POSITIVE_INFINITY;
  if (count < nodes) return "node";
  return parseNumber(word) ? "number" : "text";
}

function commandArgument(keyword: string, word: string, count: number): TokenStyle {
  if (keyword === ".model") {
    if (count === 1) return findModel(word) ? "keyword" : "invalid";
    return count === 0 || !parseNumber(word) ? "text" : "number";
  }
  if (keyword === ".subckt" || keyword === ".macro") return count === 0 ? "text" : "node";
  if (keyword === ".ends" || keyword === ".global") return "text";
  if (COMMAND_WORDS.has(word)) return "keyword";
  return parseNumber(word) ? "number" : "text";
}
