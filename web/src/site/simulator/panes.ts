/**
 * The four panes of the simulator. In a wide window all are visible, with
 * splitters between them; in a narrow one, tabs show one at a time.
 */

import { h } from "../../dom";
import type { WorkbenchPanes } from "../../contracts";
import { clampShare, COLUMNS, INITIAL_LAYOUT, type Layout, layoutFor, type PaneName, PANES, parseLayout, toggle, tracks } from "./layout";
import { load, save } from "./store";
import "./panes.css";

const TITLES: Record<PaneName, string> = {
  schematic: "Schematic",
  netlist: "Netlist",
  scope: "Oscilloscope",
  readings: "Results",
};

/** The width from which the panes stand side by side. The style sheet has the same. */
export const WIDE = "(min-width: 56rem)";

interface Pane {
  element: HTMLElement;
  body: HTMLElement;
  fold: HTMLButtonElement;
  tab: HTMLButtonElement;
}

/** How far the arrow keys move a splitter. */
const STEP = 0.03;

export class Panes {
  readonly element: HTMLElement;
  readonly #panes = Object.fromEntries(PANES.map((name) => [name, this.#pane(name)])) as Record<PaneName, Pane>;
  readonly #grid: HTMLElement;
  readonly #sliders = h("div", { class: "panes-sliders" });
  readonly #columns: HTMLElement[];
  readonly #splitters: { element: HTMLElement; share: () => number; panes: PaneName[] }[] = [];
  readonly #wide = matchMedia(WIDE);
  readonly #listener = () => this.#show();
  /** What somebody arranged. Until then, the panes follow the circuit. */
  #own = parseLayout(load("layout"));
  #layout: Layout = this.#own ?? INITIAL_LAYOUT;
  #current: PaneName = "schematic";

  constructor() {
    this.#columns = COLUMNS.map(([upper, lower], column) => {
      const splitter = this.#splitter(
        `Height of ${TITLES[upper]} and ${TITLES[lower]}`,
        [upper, lower],
        () => this.#layout.rows[column] ?? 0.5,
        (share) => {
          const rows: Layout["rows"] = [...this.#layout.rows];
          rows[column] = share;
          return { ...this.#layout, rows };
        },
      );
      const children = [this.#panes[upper].element, splitter, this.#panes[lower].element];
      return h("div", { class: "panes-column" }, ...children);
    });
    const [left, right] = this.#columns;
    const middle = this.#splitter("Width of the circuit and its results", [], () => this.#layout.columns, (columns) => ({
      ...this.#layout,
      columns,
    }));
    const tabs = h("div", { class: "panes-tabs", role: "tablist", "aria-label": "Parts of the simulator" });
    tabs.append(...PANES.map((name) => this.#panes[name].tab));
    tabs.addEventListener("keydown", (event) => this.#moveTab(event));
    const grid = h("div", { class: "panes-grid" }, left ?? "", middle, right ?? "");
    this.element = h("div", { class: "panes" }, tabs, grid, this.#sliders);
    this.#grid = grid;
    this.#wide.addEventListener("change", this.#listener);
    this.#show();
  }

  /** The places for the parts, as the workbench wants them. */
  get contract(): WorkbenchPanes {
    const { schematic, netlist, scope, readings } = this.#panes;
    return {
      schematic: schematic.body,
      netlist: netlist.body,
      scope: scope.body,
      readings: readings.body,
      sliders: this.#sliders,
      show: (name) => this.show(name),
    };
  }

  /** Whether only one pane is visible at a time. */
  get narrow(): boolean {
    return !this.#wide.matches;
  }

  /** Brings a pane into view: opens it, or selects its tab. */
  show(name: PaneName): void {
    this.#current = name;
    if (this.#layout.collapsed.includes(name)) this.#layout = toggle(this.#layout, name);
    this.#show();
    // Large text makes the row of tabs wider than a phone.
    this.#panes[name].tab.scrollIntoView?.({ block: "nearest", inline: "center" });
  }

  /** Puts the focus on the sheet, or into the text while that is open instead. */
  focusCircuit(): void {
    const { collapsed } = this.#layout;
    const isText = this.narrow ? this.#current === "netlist" : collapsed.includes("schematic");
    const name = isText && !(collapsed.includes("netlist") && !this.narrow) ? "netlist" : "schematic";
    this.show(name);
    const inside = name === "netlist" ? "[role=textbox]" : "[role=application]";
    this.#panes[name].body.querySelector<HTMLElement>(inside)?.focus();
  }

  /** Gives the room to the drawing or to the text, unless somebody arranged the panes. */
  favour(kind: "schematic" | "netlist"): void {
    if (this.#own) return;
    this.#layout = layoutFor(kind, innerHeight);
    this.#show();
  }

  destroy(): void {
    this.#wide.removeEventListener("change", this.#listener);
    this.element.remove();
  }

  #pane(name: PaneName): Pane {
    const [title, body, tab] = [`pane-${name}-title`, `pane-${name}`, `pane-${name}-tab`];
    const fold = h("button", { type: "button", class: "pane-fold", id: title, "aria-controls": body }, TITLES[name]);
    fold.addEventListener("click", () => {
      this.#layout = toggle(this.#layout, name);
      this.#changed();
    });
    const button = h("button", { type: "button", class: "pane-tab", role: "tab", id: tab, "aria-controls": body }, TITLES[name]);
    button.addEventListener("click", () => this.show(name));
    // These two may hold nothing to focus, and must scroll by keyboard as well.
    const scrolls = name === "scope" || name === "readings";
    const content = h("div", { class: "pane-body", id: body, ...(scrolls && { tabindex: 0 }) });
    const element = h("div", { class: "pane", "data-pane": name }, h("h2", {}, fold), content);
    return { element, body: content, fold, tab: button };
  }

  /** A bar between two panes, or between the columns if `panes` is empty. */
  #splitter(
    label: string,
    panes: PaneName[],
    share: () => number,
    change: (share: number) => Layout,
  ): HTMLElement {
    const orientation = panes.length === 0 ? "vertical" : "horizontal";
    const attributes = { role: "separator", tabindex: 0, "aria-label": label, "aria-orientation": orientation };
    const element = h("div", { class: "splitter", ...attributes, "aria-valuemin": 15, "aria-valuemax": 85 });
    const move = (to: number) => {
      this.#layout = change(clampShare(to));
      this.#changed();
    };
    const keys = orientation === "vertical" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    element.addEventListener("keydown", (event) => {
      const direction = keys.indexOf(event.key);
      if (direction < 0) return;
      event.preventDefault();
      move(share() + (direction === 0 ? -STEP : STEP));
    });
    element.addEventListener("pointerdown", (down) => {
      down.preventDefault();
      element.setPointerCapture(down.pointerId);
      const box = element.parentElement?.getBoundingClientRect() ?? new DOMRect();
      const ending = new AbortController();
      const drag = ({ clientX, clientY }: PointerEvent) =>
        move(orientation === "vertical" ? (clientX - box.left) / box.width : (clientY - box.top) / box.height);
      element.addEventListener("pointermove", drag, { signal: ending.signal });
      element.addEventListener("lostpointercapture", () => ending.abort(), { signal: ending.signal });
    });
    this.#splitters.push({ element, share, panes });
    return element;
  }

  #moveTab(event: KeyboardEvent): void {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const next = PANES[(PANES.indexOf(this.#current) + step + PANES.length) % PANES.length];
    if (!next) return;
    this.show(next);
    this.#panes[next].tab.focus();
  }

  #changed(): void {
    this.#own = this.#layout;
    save("layout", this.#layout);
    this.#show();
  }

  #show(): void {
    const { columns, rows, strips } = tracks(this.#layout);
    this.#grid.style.gridTemplateColumns = columns;
    this.#columns.forEach((column, index) => {
      column.style.gridTemplateRows = rows[index] ?? "";
      column.classList.toggle("panes-strip", strips[index] ?? false);
    });
    for (const { element, share, panes } of this.#splitters) {
      const fixed = panes.length === 0 ? strips.some(Boolean) : panes.some((pane) => this.#layout.collapsed.includes(pane));
      element.style.visibility = fixed ? "hidden" : "";
      element.setAttribute("aria-valuenow", String(Math.round(share() * 100)));
    }
    for (const name of PANES) this.#showPane(name);
  }

  #showPane(name: PaneName): void {
    const { element, body, fold, tab } = this.#panes[name];
    const collapsed = this.#layout.collapsed.includes(name);
    const current = name === this.#current;
    element.classList.toggle("pane-closed", collapsed);
    element.classList.toggle("pane-current", current);
    fold.setAttribute("aria-expanded", String(!collapsed));
    tab.setAttribute("aria-selected", String(current));
    tab.tabIndex = current ? 0 : -1;
    body.setAttribute("role", this.narrow ? "tabpanel" : "group");
    body.setAttribute("aria-labelledby", this.narrow ? tab.id : fold.id);
  }
}
