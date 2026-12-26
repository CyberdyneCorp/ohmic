/** A button with a list of commands, with the usual keys. */

import { h } from "../dom";

export interface MenuItem {
  label: string;
  /** Such as `Ctrl+F`. */
  key?: string;
  action(): void;
}

export class Menu {
  readonly element: HTMLElement;
  readonly #button: HTMLButtonElement;
  readonly #list = h("div", { class: "menu-list panel", role: "menu", hidden: true });
  readonly #items: () => MenuItem[];

  /** `items` is asked every time the menu opens. */
  constructor(title: string, items: () => MenuItem[]) {
    this.#items = items;
    this.#button = h(
      "button",
      { class: "button", type: "button", "aria-haspopup": "menu", "aria-expanded": "false" },
      title,
    );
    this.#button.addEventListener("click", () => this.#toggle(this.#list.hidden !== false));
    this.element = h("div", { class: "menu" }, this.#button, this.#list);
    this.element.addEventListener("keydown", (event) => this.#key(event));
    this.element.addEventListener("focusout", ({ relatedTarget }) => {
      if (!this.element.contains(relatedTarget as Node | null)) this.#toggle(false);
    });
  }

  #toggle(isOpen: boolean): void {
    this.#button.setAttribute("aria-expanded", String(isOpen));
    this.#list.hidden = !isOpen;
    this.#list.replaceChildren(...(isOpen ? this.#items().map((item) => this.#row(item)) : []));
    if (!isOpen) return;
    this.#buttons()[0]?.focus();
    this.#list.scrollIntoView({ block: "nearest" });
  }

  #row({ label, key, action }: MenuItem): HTMLElement {
    const row = h("button", { class: "menu-item", type: "button", role: "menuitem", tabindex: -1 }, label);
    if (key) row.append(h("kbd", {}, key));
    row.addEventListener("click", () => {
      this.#button.focus();
      this.#toggle(false);
      action();
    });
    return row;
  }

  #buttons(): HTMLButtonElement[] {
    return [...this.#list.querySelectorAll("button")];
  }

  #key(event: KeyboardEvent): void {
    if (event.key === "Escape" && !this.#list.hidden) {
      this.#button.focus();
      this.#toggle(false);
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    if (this.#list.hidden) return this.#toggle(true);
    const buttons = this.#buttons();
    const present = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(present + step + buttons.length) % buttons.length]?.focus();
  }
}
