/** The pictures of a result, of which one is on the screen. */

import type { SimulationResult } from "../contracts";
import { h } from "../dom";
import { pushButtons } from "../site/controls/switch";
import { Tube } from "../site/controls/tube";
import { type View, views } from "./views";

export class Screen {
  readonly element = h("div", { class: "circuit-screen" });
  readonly #tube = new Tube("");
  readonly #note = h("p", { class: "circuit-note" }, "Thin lines: the netlist as it is in the text.");
  #views: View[] = [];
  /** The view that somebody chose, which stays for the next result. */
  #title = "";
  #choices = "";

  show(result: SimulationResult, kept: SimulationResult | null): void {
    this.#views = views(result, kept);
    const titles = this.#views.map(({ title }) => title);
    if (titles.length === 0) {
      this.#choices = "";
      return this.element.replaceChildren();
    }
    if (!titles.includes(this.#title)) this.#title = titles[0] ?? "";
    this.#offer(titles);
    this.#draw();
  }

  #offer(titles: string[]): void {
    const choices = titles.join("\n");
    if (choices === this.#choices) return;
    this.#choices = choices;
    const choose = (id: string) => {
      this.#title = titles[Number(id)] ?? "";
      this.#draw();
    };
    const buttons = titles.map((title, index) => ({ id: String(index), title }));
    const chosen = titles.indexOf(this.#title);
    const row = titles.length > 1 ? [pushButtons("Show", buttons, choose, String(chosen))] : [];
    this.element.replaceChildren(...row, this.#tube.element, this.#note);
  }

  #draw(): void {
    const view = this.#views.find(({ title }) => title === this.#title);
    if (!view) return;
    this.#tube.describe(view.description);
    if (view.kind === "traces") this.#tube.draw(view.picture);
    else this.#tube.print(view.title, view.readings);
    this.#note.hidden = view.kind !== "traces" || !view.picture.traces.some(({ kept }) => kept);
  }

  destroy(): void {
    this.#tube.destroy();
  }
}
