/** Which lines start a block that can be folded. */

import { readLines, type Statement } from "./lines";

const CLOSES: Record<string, string> = {
  ".ends": ".subckt",
  ".eom": ".subckt",
  ".endif": ".if",
  ".endl": ".lib",
};
const OPENS: Record<string, string> = {
  ".subckt": ".subckt",
  ".macro": ".subckt",
  ".if": ".if",
  ".lib": ".lib",
};

/**
 * Ranges to fold, by the start of their first line: from the end of that line
 * to the end of the block.
 */
export function foldableBlocks(
  text: string,
  hasTitle: boolean,
): Map<number, { from: number; to: number }> {
  const { statements, scripts } = readLines(text, hasTitle);
  const blocks = new Map<number, { from: number; to: number }>();
  const add = (start: number, to: number) => {
    const lineStart = text.lastIndexOf("\n", start - 1) + 1;
    const lineEnd = text.indexOf("\n", start);
    if (lineEnd >= 0 && lineEnd < to) blocks.set(lineStart, { from: lineEnd, to });
  };
  for (const { from, to } of scripts) add(from, to);
  const open: { kind: string; from: number }[] = [];
  for (const statement of statements) {
    const opens = opening(statement);
    if (opens) open.push({ kind: opens, from: statement.from });
    const closes = CLOSES[statement.keyword];
    const at = closes ? open.findLastIndex(({ kind }) => kind === closes) : -1;
    if (at < 0) continue;
    const [block] = open.splice(at);
    if (block) add(block.from, statement.to);
  }
  return blocks;
}

function opening({ keyword, text }: Statement): string | undefined {
  // `.lib file section` reads a file; only `.lib section` starts a block.
  if (keyword === ".lib" && text.split(/\s+/).length !== 2) return undefined;
  return OPENS[keyword];
}
