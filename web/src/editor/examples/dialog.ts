/** The window that lists the examples. */

import { h } from "../../dom";
import type { Example } from "./decks";

export class ExampleDialog {
  readonly element: HTMLDialogElement;
  readonly #list = h("div", { class: "examples-list" });
  readonly #search = h("input", {
    ...{ class: "field", type: "search", placeholder: "Search", "aria-label": "Search the examples" },
  });
  readonly #open: (example: Example) => void;
  #isLoaded = false;

  constructor(open: (example: Example) => void) {
    this.#open = open;
    const close = h("button", { class: "button", type: "button" }, "Close");
    close.addEventListener("click", () => this.element.close());
    this.#search.addEventListener("input", () => this.#filter());
    this.element = h(
      "dialog",
      { class: "examples panel", "aria-label": "Examples" },
      h("div", { class: "examples-bar" }, h("h2", { class: "lettering" }, "Examples"), this.#search, close),
      this.#list,
    );
    this.element.addEventListener("click", (event) => {
      if (event.target === this.element) this.element.close();
    });
  }

  /** The decks are loaded when somebody asks for them. */
  async show(): Promise<void> {
    this.element.showModal();
    if (this.#isLoaded) return;
    const [{ EXAMPLES, DECKS }, { ELSEWHERE }] = await Promise.all([
      import("./decks"),
      import("./catalogue"),
    ]);
    this.#isLoaded = true;
    const missing = Object.entries(ELSEWHERE).filter(([path]) => path in DECKS);
    this.#list.replaceChildren(
      ...EXAMPLES.map(([group, examples]) => this.#group(group, examples)),
      ...missing.map(([path, why]) =>
        h("p", { class: "examples-note" }, "Not listed: ", h("code", {}, path), `. ${why}`),
      ),
    );
    this.#filter();
  }

  #group(name: string, examples: Example[]): HTMLElement {
    const rows = examples.map((example) => {
      const button = h(
        "button",
        { class: "examples-item", type: "button" },
        h("span", { class: "examples-title" }, example.title),
        h("span", { class: "examples-summary" }, example.summary),
      );
      button.addEventListener("click", () => {
        this.element.close();
        this.#open(example);
      });
      return h("li", {}, button);
    });
    return h("section", {}, h("h3", {}, name), h("ul", {}, ...rows));
  }

  #filter(): void {
    const wanted = this.#search.value.trim().toLowerCase();
    for (const section of this.#list.querySelectorAll("section")) {
      const items = [...section.querySelectorAll("li")];
      for (const item of items) {
        item.hidden = !(item.textContent ?? "").toLowerCase().includes(wanted);
      }
      section.hidden = items.every((item) => item.hidden);
    }
  }
}
