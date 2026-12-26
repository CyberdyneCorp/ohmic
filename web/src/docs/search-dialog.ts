/** The window that searches the documentation. Its index loads when it opens for the first time. */

import { createDialog } from "../dialog";
import { h } from "../dom";
import { type Hit, type IndexedPage, search } from "./search";

export function mountSearch(page: Document): void {
  const button = page.querySelector<HTMLButtonElement>("[data-search]");
  if (!button) return;
  const dialog = new SearchDialog();
  page.body.append(dialog.element);
  button.hidden = false;
  button.addEventListener("click", () => dialog.open());
  page.addEventListener("keydown", (event) => {
    if (dialog.element.open || !isSearchKey(event)) return;
    event.preventDefault();
    dialog.open();
  });
}

function isSearchKey(event: KeyboardEvent): boolean {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") return true;
  const isTyping = event.target instanceof HTMLElement && event.target.matches("input, textarea, select");
  return event.key === "/" && !isTyping && !event.ctrlKey && !event.metaKey && !event.altKey;
}

class SearchDialog {
  readonly element: HTMLDialogElement;
  readonly #input = h("input", {
    ...{ class: "field", type: "search", id: "docs-query", autocomplete: "off", spellcheck: "false" },
    ...{ enterkeyhint: "go", autofocus: true },
  });
  readonly #count = h("p", { role: "status", class: "search-count" });
  readonly #list = h("ol", { class: "search-hits" });
  #index: Promise<IndexedPage[]> | null = null;

  constructor() {
    const label = h("label", { for: "docs-query" }, "Words to look for");
    this.element = createDialog("Search the documentation", label, this.#input, this.#count, this.#list);
    this.element.classList.add("search");
    this.#input.addEventListener("input", () => void this.#search());
    this.element.addEventListener("keydown", (event) => this.#move(event));
    // A link to the page that is open already leads away from the window too.
    this.#list.addEventListener("click", (event) => {
      if ((event.target as Element).closest("a")) this.element.close();
    });
  }

  open(): void {
    this.element.showModal();
    this.#input.select();
    void this.#load();
  }

  #load(): Promise<IndexedPage[]> {
    this.#index ??= import("virtual:docs-index").then((module) => module.default);
    return this.#index;
  }

  async #search(): Promise<void> {
    const query = this.#input.value;
    let index: IndexedPage[];
    try {
      index = await this.#load();
    } catch {
      this.#index = null;
      this.#count.textContent = "The search could not be loaded. Check the connection.";
      return;
    }
    // Somebody typed on while the index was loading.
    if (query !== this.#input.value) return;
    const hits = search(index, query);
    this.#list.replaceChildren(...hits.map(hitElement));
    this.#count.textContent = query.trim() === "" ? "" : countText(hits.length);
  }

  /** The arrows go through the links; Enter in the field opens the first one. */
  #move(event: KeyboardEvent): void {
    const links = [...this.#list.querySelectorAll("a")];
    const at = links.indexOf(document.activeElement as HTMLAnchorElement);
    if (event.key === "Enter" && event.target === this.#input) links[0]?.click();
    else if (event.key === "ArrowDown") links[Math.min(at + 1, links.length - 1)]?.focus();
    else if (event.key === "ArrowUp" && at >= 0) (links[at - 1] ?? this.#input).focus();
    else return;
    event.preventDefault();
  }
}

const countText = (count: number) =>
  count === 0 ? "Nothing found. Try fewer or shorter words." : count === 1 ? "1 place" : `${count} places`;

function hitElement({ title, heading, path, anchor, excerpt }: Hit): HTMLElement {
  const address = `${import.meta.env.BASE_URL}docs/${path && `${path}/`}${anchor && `#${anchor}`}`;
  const text = excerpt.map((part, index) => (index % 2 === 1 ? h("mark", {}, part) : part));
  const name = heading === "" ? [title] : [heading, " ", h("span", {}, title)];
  return h("li", {}, h("a", { href: address }, h("strong", {}, ...name), h("span", { class: "search-text" }, ...text)));
}
