/** One tab for the netlist and one for each file. */

import { h } from "../../dom";
import type { FileName } from "../workspace";

export interface FileTabsOptions {
  /** The element that shows the file. */
  panel: HTMLElement;
  onSelect(file: FileName): void;
  onAdd(): void;
}

export class FileTabs {
  readonly element: HTMLElement;
  readonly #list = h("div", { class: "editor-tabs", role: "tablist", "aria-label": "Files" });
  readonly #options: FileTabsOptions;
  readonly #prefix = `file-${crypto.randomUUID()}`;
  #files: FileName[] = [];

  constructor(options: FileTabsOptions) {
    this.#options = options;
    options.panel.id = `${this.#prefix}-panel`;
    const add = h(
      "button",
      { class: "editor-add", type: "button", "aria-label": "New file", title: "New file" },
      "+",
    );
    add.addEventListener("click", options.onAdd);
    this.#list.addEventListener("keydown", (event) => this.#key(event));
    this.element = h("div", { class: "editor-files" }, this.#list, add);
  }

  /** `marked` are the files with errors. */
  show(files: string[], active: FileName, marked: ReadonlySet<FileName>): void {
    const hadFocus = this.#list.contains(document.activeElement);
    this.#files = [null, ...files];
    const tabs = this.#files.map((file) => this.#tab(file, file === active, marked.has(file)));
    this.#list.replaceChildren(...tabs);
    const selected = tabs[this.#files.indexOf(active)];
    if (selected) this.#options.panel.setAttribute("aria-labelledby", selected.id);
    if (hadFocus) selected?.focus();
  }

  #tab(file: FileName, isActive: boolean, isMarked: boolean): HTMLElement {
    const tab = h(
      "button",
      {
        ...{ class: "editor-tab", type: "button", role: "tab" },
        id: `${this.#prefix}-${this.#files.indexOf(file)}`,
        "aria-selected": String(isActive),
        "aria-controls": this.#options.panel.id,
        tabindex: isActive ? 0 : -1,
      },
      file ?? "Main file",
    );
    if (isMarked) {
      tab.append(h("span", { class: "editor-tab-mark" }, h("span", { class: "visually-hidden" }, "has errors")));
    }
    tab.addEventListener("click", () => this.#options.onSelect(file));
    return tab;
  }

  #key(event: KeyboardEvent): void {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const tabs = [...this.#list.children];
    const present = tabs.indexOf(document.activeElement as Element);
    const next = this.#files[(present + step + tabs.length) % tabs.length];
    if (next !== undefined) this.#options.onSelect(next);
  }
}
