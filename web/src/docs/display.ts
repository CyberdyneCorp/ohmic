/** What stands below a netlist that ran: sliders, pictures and numbers. */

import type { SimulationResult } from "../contracts";
import { Readings } from "../workbench/readings";
import "../workbench/workbench.css";
import { Slides } from "../workbench/slides";
import type { Slide } from "./lesson/slide";
import { Screen } from "./screen";
import { SlideRows } from "./slide-rows";

/** The netlist to which it belongs. */
export interface Subject {
  /** The first line of the netlist on the page. */
  readonly title: string;
  text: string;
  /** Whether the last simulation had the netlist as it is now. */
  readonly isCurrent: boolean;
  run(by: "slider"): unknown;
}

export class Display {
  /** Decides when the netlist runs while a slider moves. */
  readonly slides: Slides | null = null;
  readonly #rows: SlideRows | null = null;
  readonly #screen = new Screen();
  readonly #readings: Readings;

  constructor(place: HTMLElement, slides: Slide[], subject: Subject) {
    this.#readings = new Readings(() => [], subject.title);
    if (slides.length > 0) {
      const runner = {
        start: () => void subject.run("slider"),
        isCurrent: () => subject.isCurrent,
        note: (text: string) => this.#rows?.note(text),
      };
      this.slides = new Slides(runner);
      this.#rows = new SlideRows(slides, subject, this.slides);
      place.append(this.#rows.element);
    }
    place.append(this.#screen.element, this.#readings.element);
  }

  /** The text of the netlist is another one. */
  refresh(): void {
    this.#rows?.refresh();
  }

  showProgress(result: SimulationResult): void {
    this.#readings.show(result);
  }

  /** Screen readers do not tell about results for which nobody asked. */
  show(result: SimulationResult, kept: SimulationResult | null, isQuiet: boolean): void {
    this.#readings.isQuiet = isQuiet;
    this.#readings.show(result);
    this.#screen.show(result, kept);
  }
}
