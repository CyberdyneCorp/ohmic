/** Shows a netlist with its parts told apart. It is not an editor. */

import { h } from "../../dom";
import "./deck.css";
import { deckTokens } from "./tokens";

export function deckLines(text: string): HTMLElement[] {
  return deckTokens(text).map((tokens) => {
    const parts = tokens.map(({ kind, text }) => (kind ? h("span", { class: `deck-${kind}` }, text) : text));
    return h("span", { class: "deck-line" }, ...parts, "\n");
  });
}

/** Marks the lines that `isNew` picks, such as the ones that a choice changed. */
export function showDeck(element: HTMLElement, text: string, isNew = (_line: string) => false): void {
  const lines = deckLines(text);
  for (const line of lines) line.classList.toggle("deck-new", isNew(line.textContent ?? ""));
  element.replaceChildren(h("code", {}, ...lines));
}
