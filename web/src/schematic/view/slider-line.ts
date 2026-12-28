/** One slider with its name and its exact value, which can be typed. It knows nothing about what it changes. */

import { h } from "../../dom";
import { engineering } from "../../units";
import { cleaned, parseNumber, writeNumber } from "../model/numbers";
import { lastPosition, positionOf, type Range, valueAt } from "../model/range";
import "./sliders.css";

/** What the slider shows. */
export interface Reading {
  range: Range;
  /** Short, beside the slider. */
  name: string;
  /** For screen readers. */
  title: string;
  unit: string;
  text: string;
  /** `null` for an expression, which nothing here could move. */
  value: number | null;
}

export interface SliderActions {
  /** The slider moved. `gesture` is the same until it is pressed again. */
  slide(text: string, gesture: number): void;
  letGo(): void;
  mistakeIn(text: string): string | null;
  /** Another value was typed, and it has no mistake. */
  type(text: string, value: number): void;
}

export const FIELD = {
  ...{ type: "text", autocomplete: "off", autocapitalize: "off", spellcheck: "false", maxlength: 40 },
};

let count = 0;

export class SliderLine {
  readonly id = `slider-${++count}`;
  readonly mistake = h("p", { class: "slider-mistake", role: "status" });
  readonly element: HTMLElement;
  readonly #label = h("label", { class: "slider-name" });
  readonly #range = h("input", { type: "range", class: "slider-range", min: 0, step: 1 });
  readonly #value = h("input", { ...FIELD, class: "field slider-value" });
  readonly #actions: SliderActions;
  #shown: Reading | null = null;
  /** Grows with every press on the slider. */
  #gesture = 0;

  constructor(actions: SliderActions) {
    this.#actions = actions;
    this.#range.id = this.id;
    this.#label.htmlFor = this.id;
    this.mistake.id = `${this.id}-mistake`;
    this.#value.setAttribute("aria-describedby", this.mistake.id);
    this.element = h("div", { class: "slider-line" }, this.#label, this.#range, this.#value);
    this.#listen();
  }

  #listen(): void {
    const begin = () => this.#gesture++;
    this.#range.addEventListener("pointerdown", begin);
    this.#range.addEventListener("focus", begin);
    this.#range.addEventListener("input", () => {
      if (!this.#shown) return;
      const text = writeNumber(valueAt(this.#shown.range, Number(this.#range.value)));
      // Whatever somebody typed before counts no longer, a mistake neither.
      this.#complain(null);
      this.#value.value = text;
      this.#actions.slide(text, this.#gesture);
    });
    // `change` does not come when the slider is back where it began.
    for (const name of ["change", "pointerup", "pointercancel", "blur"]) {
      this.#range.addEventListener(name, () => this.#actions.letGo());
    }
    this.#value.addEventListener("change", () => this.#type());
    this.#value.addEventListener("input", () => this.#complain(null));
  }

  #type(): void {
    const text = cleaned(this.#value.value);
    const mistake = this.#actions.mistakeIn(text);
    this.#complain(mistake);
    const value = parseNumber(text);
    if (mistake === null && value !== null && text !== this.#shown?.text) this.#actions.type(text, value);
  }

  #complain(mistake: string | null): void {
    this.mistake.textContent = mistake ?? "";
    this.#value.setAttribute("aria-invalid", String(mistake !== null));
  }

  show(reading: Reading): void {
    this.#shown = reading;
    const { range, value, name, title, unit, text } = reading;
    if (this.#label.textContent !== name) this.#label.textContent = name;
    this.#range.setAttribute("aria-label", title);
    this.#value.setAttribute("aria-label", `${title}, exact value${unit ? ` in ${unit}` : ""}`);
    this.#range.max = String(lastPosition(range));
    this.#range.disabled = value === null;
    const position = String(value === null ? 0 : positionOf(range, value));
    if (this.#range.value !== position) this.#range.value = position;
    this.#range.setAttribute("aria-valuetext", value === null ? text : readingOf(value, unit));
    const isTyping = document.activeElement === this.#value || this.mistake.textContent !== "";
    if (!isTyping && this.#value.value !== text) this.#value.value = text;
  }
}

/** Such as `4.7 kΩ`, without zeros that say nothing. */
const readingOf = (value: number, unit: string): string =>
  unit === "%" ? `${value} %` : engineering(value, unit).replace(/\.0+(?=\D|$)|(\.\d*[1-9])0+(?=\D|$)/, "$1");
