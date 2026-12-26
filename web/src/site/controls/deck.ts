/** Shows a netlist with its parts told apart. It is not an editor. */

import { h } from "../../dom";
import "./deck.css";

const TOKENS =
  /(?<comment>(?:^\s*\*|;).*)|(?<statement>^\s*[.+]\w*)|(?<name>^\s*[a-z]\S*)|(?<number>\b\d+(?:\.\d+)?(?:e[+-]?\d+)?[a-z]*\b)/gi;

export function deckLines(text: string): HTMLElement[] {
  return text.replace(/\n$/, "").split("\n").map((line, index) => {
    const parts = index === 0 ? [h("span", { class: "deck-title" }, line)] : tokens(line);
    return h("span", { class: "deck-line" }, ...parts, "\n");
  });
}

function tokens(line: string): (Node | string)[] {
  const parts: (Node | string)[] = [];
  let end = 0;
  for (const match of line.matchAll(TOKENS)) {
    const kind = Object.entries(match.groups ?? {}).find(([, value]) => value !== undefined)?.[0];
    parts.push(line.slice(end, match.index), h("span", { class: `deck-${kind}` }, match[0]));
    end = match.index + match[0].length;
  }
  return [...parts, line.slice(end)];
}

/** Marks the lines that `isNew` picks, such as the ones that a choice changed. */
export function showDeck(element: HTMLElement, text: string, isNew = (_line: string) => false): void {
  const lines = deckLines(text);
  for (const line of lines) line.classList.toggle("deck-new", isNew(line.textContent ?? ""));
  element.replaceChildren(h("code", {}, ...lines));
}
