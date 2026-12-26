/** Programs in the documentation, for the tests that run them. */

export interface CodeBlock {
  /** Such as `js`. */
  language: string;
  text: string;
  /** What the page promises in a block after `It prints:`, if it does. */
  prints: string | null;
}

const BLOCK = /^```(?<language>\w+)\n(?<text>[\s\S]*?)^```$(?:\n+It prints:\n+```text\n(?<prints>[\s\S]*?)^```$)?/gm;

export function codeBlocks(markdown: string): CodeBlock[] {
  return [...markdown.matchAll(BLOCK)].map(({ groups }) => ({
    language: groups?.["language"] ?? "",
    text: groups?.["text"] ?? "",
    prints: groups?.["prints"] ?? null,
  }));
}
