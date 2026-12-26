/** Runs a netlist of the documentation and shows its results below it. */

import type { SimulationResult } from "../contracts";
import { h } from "../dom";
import { SimulatorClient } from "../simulator";
import { pushButtons } from "../site/controls/switch";
import { Tube } from "../site/controls/tube";
import { Readings } from "../workbench/readings";
import "../workbench/workbench.css";
import { type View, views } from "./views";

export class Bench {
  readonly #simulator = new SimulatorClient();
  /** What is on the page, by the element that it fills. */
  readonly #tubes = new WeakMap<HTMLElement, Tube>();

  stop(): void {
    this.#simulator.stop();
  }

  async run(text: string, place: HTMLElement): Promise<void> {
    const readings = new Readings(() => []);
    this.#tubes.get(place)?.destroy();
    const screen = h("div", { class: "circuit-screen" });
    place.replaceChildren(screen, readings.element);
    const request = { netlist: { text, files: {} } };
    const result = await this.#simulator.run(request, (result) => readings.show(result));
    readings.show(result);
    this.#showViews(result, screen, place);
  }

  #showViews(result: SimulationResult, screen: HTMLElement, place: HTMLElement): void {
    const all = views(result);
    const [first] = all;
    if (!first) return screen.remove();
    let tube: Tube | null = null;
    const frame = h("div");
    const show = (view: View) => {
      // The words for a screen reader belong to the picture, so each has a tube of its own.
      tube?.destroy();
      tube = new Tube(view.description);
      frame.replaceChildren(tube.element);
      this.#tubes.set(place, tube);
      if (view.kind === "traces") tube.draw(view.picture);
      else tube.print(view.title, view.readings);
    };
    if (all.length > 1) {
      const choices = all.map(({ title }, index) => ({ id: String(index), title }));
      screen.append(pushButtons("Show", choices, (id) => show(all[Number(id)] ?? first)));
    }
    screen.append(frame);
    show(first);
  }
}
