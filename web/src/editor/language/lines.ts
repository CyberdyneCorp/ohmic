/**
 * How a netlist falls into statements: comments, continuation lines and scripts.
 * This follows `crates/ohmic-syntax/src/card.rs`.
 */

/** A statement as one text, and where its pieces came from. */
export interface Statement {
  /** Without comments, and with continuation lines joined by a space. */
  text: string;
  /** Start of each piece in `text` and in the source. */
  pieces: { joined: number; source: number }[];
  /** The range in the source, up to the end of its last piece. */
  from: number;
  to: number;
  /** The first word in lower case, such as `.param` or `r1`. */
  keyword: string;
}

export interface SourceLines {
  statements: Statement[];
  /** Ranges from `.control` to `.endc`, or to the end without one. */
  scripts: { from: number; to: number }[];
  /** Where `.end` stopped the reading. */
  end: number | null;
}

const SPACE = /\s/;
/** The global nodes of digital devices in PSpice, which begin with a `$`. */
const PSPICE_NODE = /^\$(?:g_\w|d_(?:hi|lo|x|nc)\b)/i;
const PATHS = new Set([".include", ".inc", ".lib"]);

export function firstWord(text: string): string {
  return /^\s*(\S*)/.exec(text)?.[1]?.toLowerCase() ?? "";
}

/** Whether the whole line is a comment. */
export function isCommentLine(line: string): boolean {
  return /^\s*[*#]/.test(line);
}

/** Where a `;`, `$` or `//` comment starts, or the length of the line. */
export function commentStart(line: string): number {
  const isPath = PATHS.has(firstWord(line));
  for (let at = 0; at < line.length; at++) {
    const character = line[at];
    const spaced = at === 0 || /[ \t,]/.test(line[at - 1] ?? "");
    if (character === ";") return at;
    if (character === "$" && spaced && !PSPICE_NODE.test(line.slice(at))) return at;
    if (character === "/" && line[at + 1] === "/" && (spaced || !isPath)) return at;
    if (character === "'" || character === '"') {
      // A quote that is not closed on this line is an ordinary character.
      const close = line.indexOf(character, at + 1);
      if (close > 0) at = close;
    }
  }
  return line.length;
}

/** Splits a source. Only the netlist itself has a title, not an included file. */
export function readLines(text: string, hasTitle: boolean): SourceLines {
  const result: SourceLines = { statements: [], scripts: [], end: null };
  let script: { from: number; to: number } | null = null;
  let offset = 0;
  for (const [index, line] of text.split("\n").entries()) {
    const start = offset;
    offset += line.length + 1;
    if ((index === 0 && hasTitle) || line.trim() === "" || isCommentLine(line)) continue;
    const word = firstWord(line);
    if (script) {
      script.to = start + line.length;
      if (word === ".endc") script = null;
      continue;
    }
    if (word === ".control") {
      script = { from: start, to: start + line.length };
      result.scripts.push(script);
      continue;
    }
    if (word === ".end") {
      result.end = start;
      break;
    }
    addLine(result.statements, line, start);
  }
  if (script) script.to = text.length;
  return result;
}

function addLine(statements: Statement[], line: string, start: number): void {
  const body = line.slice(0, commentStart(line)).trimEnd();
  const indent = body.search(/\S/);
  if (indent < 0) return;
  const last = statements.at(-1);
  if (body[indent] !== "+") {
    const [from, content] = [start + indent, body.slice(indent)];
    statements.push({
      text: content,
      pieces: [{ joined: 0, source: from }],
      from,
      to: start + body.length,
      keyword: firstWord(content),
    });
  } else if (last) {
    const content = body.slice(indent + 1).trimStart();
    last.text += " ";
    last.pieces.push({ joined: last.text.length, source: start + body.length - content.length });
    last.text += content;
    last.to = start + body.length;
  }
}

/** The place in the source of an offset in the text of a statement. */
export function sourceOffset({ pieces }: Statement, offset: number): number {
  const piece = pieces.findLast(({ joined }) => joined <= offset) ?? pieces[0];
  return piece ? piece.source + offset - piece.joined : offset;
}

export type WordKind = "word" | "quoted" | "symbol";

export interface Word {
  kind: WordKind;
  /** In lower case, except inside quotes. */
  text: string;
  from: number;
  to: number;
}

const SYMBOLS = ",()=[]";
const ENDS = ",()={}'\"";

/** The words of a statement: `v(a)=1` has six. Expressions stay whole. */
export function words(text: string): Word[] {
  const found: Word[] = [];
  let at = 0;
  while (at < text.length) {
    const character = text[at] ?? "";
    if (SPACE.test(character)) {
      at++;
      continue;
    }
    const kind = wordKind(character);
    const to = kind === "word" ? wordEnd(text, at) : kind === "quoted" ? quoteEnd(text, at) : at + 1;
    const content = text.slice(at, to);
    found.push({ kind, text: kind === "word" ? content.toLowerCase() : content, from: at, to });
    at = to;
  }
  return found;
}

function wordKind(character: string): WordKind {
  if ("{'\"".includes(character)) return "quoted";
  return SYMBOLS.includes(character) || character === "}" ? "symbol" : "word";
}

function wordEnd(text: string, from: number): number {
  let to = from;
  while (to < text.length && !SPACE.test(text[to] ?? "") && !ENDS.includes(text[to] ?? "")) {
    if (to > from && "[]".includes(text[to] ?? "")) break;
    to++;
  }
  return to;
}

/** The end of an expression in quotes or braces, or of the text. */
export function quoteEnd(text: string, from: number): number {
  const open = text[from] ?? "";
  if (open !== "{") {
    const close = text.indexOf(open, from + 1);
    return close < 0 ? text.length : close + 1;
  }
  let depth = 0;
  for (let at = from; at < text.length; at++) {
    if (text[at] === "{") depth++;
    if (text[at] === "}" && --depth === 0) return at + 1;
  }
  return text.length;
}
