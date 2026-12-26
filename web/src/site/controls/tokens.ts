/** The parts of a netlist line that look different, for the page and for the documentation. */

const TOKENS =
  /(?<comment>(?:^\s*\*|;).*)|(?<statement>^\s*[.+]\w*)|(?<name>^\s*[a-z]\S*)|(?<number>\b\d+(?:\.\d+)?(?:e[+-]?\d+)?[a-z]*\b)/gi;

export interface Token {
  kind: "title" | "comment" | "statement" | "name" | "number" | null;
  text: string;
}

/** The tokens of each line. The first line of a whole netlist is its title. */
export function deckTokens(text: string, hasTitle = true): Token[][] {
  const lines = text.replace(/\n$/, "").split("\n");
  return lines.map((line, index) => (hasTitle && index === 0 ? [{ kind: "title", text: line }] : tokens(line)));
}

function tokens(line: string): Token[] {
  const parts: Token[] = [];
  let end = 0;
  for (const match of line.matchAll(TOKENS)) {
    const kind = Object.entries(match.groups ?? {}).find(([, value]) => value !== undefined)?.[0];
    parts.push({ kind: null, text: line.slice(end, match.index) }, { kind: kind as Token["kind"], text: match[0] });
    end = match.index + match[0].length;
  }
  return [...parts, { kind: null, text: line.slice(end) }].filter(({ text }) => text !== "");
}
