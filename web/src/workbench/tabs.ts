import { h } from "../dom";

/** Tabs with the usual keys: arrows move between them. */
export class Tabs<Name extends string> {
  readonly element: HTMLElement;
  readonly #entries: { name: Name; tab: HTMLButtonElement; panel: HTMLElement }[];

  constructor(label: string, titles: Record<Name, string>) {
    const prefix = `tabs-${crypto.randomUUID()}`;
    this.#entries = (Object.entries(titles) as [Name, string][]).map(([name, title]) => {
      const [id, panelId] = [`${prefix}-${name}`, `${prefix}-${name}-panel`];
      const attributes = { class: "button", type: "button", role: "tab", id, "aria-controls": panelId };
      const tab = h("button", attributes, title);
      tab.addEventListener("click", () => this.select(name));
      tab.addEventListener("keydown", (event) => this.#move(event));
      const panel = h("div", { role: "tabpanel", id: panelId, "aria-labelledby": id });
      return { name, tab, panel };
    });
    const list = h("div", { class: "tabs", role: "tablist", "aria-label": label });
    list.append(...this.#entries.map(({ tab }) => tab));
    this.element = h("div", {}, list, ...this.#entries.map(({ panel }) => panel));
    const first = this.#entries[0];
    if (first) this.select(first.name);
  }

  panel(name: Name): HTMLElement {
    const entry = this.#entries.find((entry) => entry.name === name);
    if (!entry) throw new Error(`there is no tab ${name}`);
    return entry.panel;
  }

  select(name: Name): void {
    for (const { name: other, tab, panel } of this.#entries) {
      const selected = other === name;
      tab.setAttribute("aria-selected", String(selected));
      tab.tabIndex = selected ? 0 : -1;
      panel.hidden = !selected;
    }
  }

  #move(event: KeyboardEvent): void {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    const count = this.#entries.length;
    const current = this.#entries.findIndex(({ tab }) => tab === event.currentTarget);
    const next = this.#entries[(current + step + count) % count];
    if (!next) return;
    event.preventDefault();
    this.select(next.name);
    next.tab.focus();
  }
}
