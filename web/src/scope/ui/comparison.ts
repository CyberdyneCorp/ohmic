/** The line below the screen about the run that was kept: its dashes, its name, and an end to it. */

import { h } from "../../dom";
import type { Kept } from "../model/kept";

export interface ComparisonActions {
  rename(name: string): void;
  drop(): void;
}

const PART = "Only the channels of this run were kept, because all of its signals would need too much memory.";

export class Comparison {
  readonly element: HTMLElement;
  readonly #name = h("input", { class: "field", type: "text", maxlength: 60, autocomplete: "off", "aria-label": "Name of the kept curves" });
  readonly #kept: HTMLElement;
  readonly #message = h("p", { role: "status" });

  constructor({ rename, drop }: ComparisonActions) {
    const button = h("button", { class: "button", type: "button", "aria-label": "Drop the kept curves" }, "Drop");
    button.addEventListener("click", drop);
    this.#name.addEventListener("input", () => rename(this.#name.value.trim() || "Reference"));
    this.#kept = h(
      "div",
      { class: "scope-kept", role: "group", "aria-label": "Kept curves", hidden: true },
      ...[h("span", { class: "scope-kept-sample", "aria-hidden": "true" }), h("span", {}, "Compared with"), this.#name, button],
    );
    this.element = h("div", { class: "scope-comparison" }, this.#kept, this.#message);
  }

  show(kept: Kept | null): void {
    this.#kept.hidden = kept === null;
    this.#name.value = kept?.name ?? "";
    this.say(kept?.isPart ? PART : "");
  }

  say(text: string): void {
    this.#message.textContent = text;
  }
}
