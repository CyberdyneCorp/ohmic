/** A block of code in the text that turns into a field, and back into what the page says. */

import { h } from "../dom";
import { deckLines } from "../site/controls/deck";

const same = (a: string, b: string): boolean => a.trimEnd() === b.trimEnd();

const plainLines = (text: string): HTMLElement[] =>
  text.split("\n").map((line) => h("span", { class: "deck-line" }, `${line}\n`));

export class Editable {
  /** As the page was written. */
  readonly original: string;
  readonly change = h("button", { class: "button", type: "button" }, "Change");
  readonly undo = h("button", { class: "button", type: "button", hidden: true }, "Undo changes");
  /** Somebody typed, or something else changed the text. */
  onText = () => {};
  /** Somebody wants the text of the page again. */
  onUndo = () => {};
  readonly #block: HTMLElement;
  readonly #inside: Node[];
  #text: string;
  #field: HTMLTextAreaElement | null = null;

  constructor(block: HTMLElement) {
    this.#block = block;
    this.#inside = [...block.childNodes];
    this.original = block.textContent ?? "";
    this.#text = this.original;
    this.change.addEventListener("click", () => this.#edit());
    this.undo.addEventListener("click", () => {
      this.#close();
      this.text = this.original;
      this.onUndo();
      this.change.focus();
    });
  }

  get text(): string {
    return this.#field?.value ?? this.#text;
  }

  /** Shows another text and marks its new lines. */
  set text(text: string) {
    if (same(text, this.text)) return;
    this.#text = text;
    if (this.#field) this.#field.value = text.trimEnd();
    this.#show();
    this.onText();
  }

  get isChanged(): boolean {
    return !same(this.text, this.original);
  }

  #show(): void {
    this.undo.hidden = !this.#field && !this.isChanged;
    if (!this.isChanged) return this.#block.replaceChildren(...this.#inside);
    const text = this.#text.trimEnd();
    const lines = this.#block.classList.contains("deck") ? deckLines(text) : plainLines(text);
    const known = new Set(this.original.split("\n"));
    for (const line of lines) line.classList.toggle("deck-new", !known.has((line.textContent ?? "").trimEnd()));
    this.#block.replaceChildren(h("code", {}, ...lines));
  }

  #edit(): void {
    const label = this.#block.getAttribute("aria-label") ?? "Text";
    const text = this.#text.trimEnd();
    this.#field = h("textarea", {
      ...{ class: "deck deck-field", "aria-label": label, rows: text.split("\n").length + 1 },
      ...{ spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off" },
    });
    this.#field.value = text;
    this.#field.addEventListener("input", () => this.onText());
    this.#block.replaceWith(this.#field);
    this.change.hidden = true;
    this.undo.hidden = false;
    this.#field.focus();
  }

  #close(): void {
    if (!this.#field) return;
    this.#text = this.#field.value;
    this.#field.replaceWith(this.#block);
    this.#field = null;
    this.change.hidden = false;
  }
}
