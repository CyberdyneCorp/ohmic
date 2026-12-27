/** The list of messages below the text. */

import type { Diagnostic } from "../contracts";
import { h } from "../dom";
import { messageText } from "../message";

export class Problems {
  readonly element: HTMLElement;
  readonly #summary = h("p", { class: "editor-summary", role: "status" });
  /** It scrolls, and messages without a place have no button that the keyboard could reach. */
  readonly #list = h("ul", { class: "editor-messages", "aria-label": "Messages", tabindex: 0 });
  readonly #reveal: (diagnostic: Diagnostic) => void;

  constructor(reveal: (diagnostic: Diagnostic) => void) {
    this.#reveal = reveal;
    this.element = h("div", { class: "editor-problems" }, this.#summary, this.#list);
  }

  show(diagnostics: Diagnostic[]): void {
    const errors = diagnostics.filter(({ severity }) => severity === "error").length;
    const text = [count(errors, "error"), count(diagnostics.length - errors, "warning")]
      .filter(Boolean)
      .join(", ");
    if (this.#summary.textContent !== text) this.#summary.textContent = text;
    this.#list.replaceChildren(...diagnostics.map((diagnostic) => this.#row(diagnostic)));
  }

  #row(diagnostic: Diagnostic): HTMLElement {
    const { severity, message, hint, place } = diagnostic;
    const text = h("span", {}, ...messageText(message));
    if (hint) text.append(h("span", { class: "editor-hint" }, ...messageText(hint)));
    if (!place) return h("li", { class: severity }, h("span", {}, "Netlist"), text);
    const where = `${place.file ? `${place.file}, line` : "Line"} ${place.line}`;
    const show = h("button", { type: "button" }, h("span", {}, where), text);
    show.addEventListener("click", () => this.#reveal(diagnostic));
    return h("li", { class: severity }, show);
  }
}

function count(number: number, name: string): string {
  return number === 0 ? "" : `${number} ${name}${number === 1 ? "" : "s"}`;
}
