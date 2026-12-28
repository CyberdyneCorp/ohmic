/** A block of code in the text that turns into a field, and back into what the page says. */

import { h } from "../dom";

export class Editable {
  readonly button = h("button", { class: "button", type: "button" }, "Change");
  readonly #block: HTMLElement;
  /** As the page was written. */
  readonly #original: string;
  #field: HTMLTextAreaElement | null = null;

  constructor(block: HTMLElement) {
    this.#block = block;
    this.#original = block.textContent ?? "";
    this.button.addEventListener("click", () => (this.#field ? this.#restore(this.#field) : this.#edit()));
  }

  get text(): string {
    return this.#field?.value ?? this.#original;
  }

  get isChanged(): boolean {
    return this.text.trimEnd() !== this.#original.trimEnd();
  }

  #edit(): void {
    const label = this.#block.getAttribute("aria-label") ?? "Text";
    const text = this.#original.replace(/\n$/, "");
    this.#field = h("textarea", {
      ...{ class: "deck deck-field", "aria-label": label, rows: text.split("\n").length + 1 },
      ...{ spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off" },
    });
    this.#field.value = text;
    this.#block.replaceWith(this.#field);
    this.button.textContent = "Undo changes";
    this.#field.focus();
  }

  #restore(field: HTMLTextAreaElement): void {
    field.replaceWith(this.#block);
    this.#field = null;
    this.button.textContent = "Change";
  }
}
