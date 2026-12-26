/** The window that lists every example: drawings first, then the decks of the repository. */

import type { Circuit } from "../contracts";
import { createDialog, type Entry, entryList } from "../dialog";
import { h } from "../dom";
import "./examples.css";

export class ExampleDialog {
  readonly element: HTMLDialogElement;
  readonly #list = h("div", { class: "examples-list" });
  readonly #search = h("input", {
    ...{ class: "field", type: "search", placeholder: "Search", "aria-label": "Search the examples" },
  });
  readonly #open: (circuit: Circuit) => void;
  #isLoaded = false;

  constructor(open: (circuit: Circuit) => void) {
    this.#open = open;
    this.#search.addEventListener("input", () => this.#filter());
    this.element = createDialog("Examples", this.#list);
    this.element.classList.add("examples");
    this.element.querySelector("h2")?.after(this.#search);
  }

  /** The examples are loaded when somebody asks for them. */
  async show(): Promise<void> {
    this.element.showModal();
    if (this.#isLoaded) return;
    const [{ EXAMPLES, DECKS }, { ELSEWHERE }, { SCHEMATIC_EXAMPLES }] = await Promise.all([
      import("./decks"),
      import("./catalogue"),
      import("../schematic"),
    ]);
    this.#isLoaded = true;
    const drawings = SCHEMATIC_EXAMPLES.map(({ document, about }) =>
      this.#entry(document.title, about, { kind: "schematic", schematic: document }),
    );
    const decks = EXAMPLES.map(([group, examples]) => {
      const entries = examples.map(({ title, summary, text }) =>
        this.#entry(title, summary, { kind: "netlist", netlist: { text, files: {} } }),
      );
      return section(`Netlists: ${group.toLowerCase()}`, entries);
    });
    const missing = Object.entries(ELSEWHERE).filter(([path]) => path in DECKS);
    this.#list.replaceChildren(
      section("Drawings", drawings),
      ...decks,
      ...missing.map(([path, why]) =>
        h("p", { class: "examples-note" }, "Not listed: ", h("code", {}, path), `. ${why}`),
      ),
    );
    this.#filter();
  }

  #entry(title: string, about: string, circuit: Circuit): Entry {
    const choose = () => {
      this.element.close();
      this.#open(circuit);
    };
    return { title, about, choose };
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

const section = (title: string, entries: Entry[]): HTMLElement =>
  h("section", {}, h("h3", {}, title), entryList(entries));
