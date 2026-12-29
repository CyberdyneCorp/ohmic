/** The sliders of a netlist in the text. */

import { h } from "../dom";
import { cleaned, parseNumber } from "../schematic/model/numbers";
import { SliderLine } from "../schematic/view/slider-line";
import type { Slides } from "../workbench/slides";
import { type Slide, valueIn, withValue } from "./lesson/slide";

export class SlideRows {
  readonly element: HTMLElement;
  readonly #note = h("p", { class: "sliders-note", role: "status" });
  readonly #subject: { text: string; title: string };
  readonly #rows: { slide: Slide; line: SliderLine; element: HTMLElement }[];

  constructor(slides: Slide[], subject: { text: string; title: string }, timing: Slides) {
    this.#subject = subject;
    this.#rows = slides.map((slide) => {
      const set = (text: string) => {
        subject.text = withValue(subject.text, slide, text);
        timing.moved(performance.now());
      };
      const line = new SliderLine({
        slide: set,
        letGo: () => timing.letGo(performance.now()),
        mistakeIn: (text) => mistakeIn(slide, text),
        type: (text) => {
          set(text);
          timing.letGo(performance.now());
        },
      });
      return { slide, line, element: h("li", { class: "slider" }, line.element, line.mistake) };
    });
    const list = h("ul", { class: "sliders-list" }, ...this.#rows.map(({ element }) => element));
    this.element = h("section", { class: "circuit-sliders", "aria-label": `Sliders of ${subject.title}` }, list, this.#note);
    this.refresh();
  }

  note(text: string): void {
    if (this.#note.textContent !== text) this.#note.textContent = text;
  }

  /** Shows the values of the netlist as it is now. A line that is gone has no slider. */
  refresh(): void {
    for (const { slide, line, element } of this.#rows) {
      const text = valueIn(this.#subject.text, slide);
      element.hidden = text === null;
      if (text === null) continue;
      const { name, unit, range } = slide;
      const label = slide.isNamed && unit ? `${name} in ${unit}` : name;
      line.show({ range, name: label, title: name, unit, text, value: parseNumber(text) });
    }
    this.element.hidden = this.#rows.every(({ element }) => element.hidden);
  }
}

function mistakeIn({ range }: Slide, text: string): string | null {
  const value = parseNumber(cleaned(text));
  if (value === null) return `is not a number: ${text}`;
  return range.low > 0 && value <= 0 ? "must be more than 0" : null;
}
