/**
 * The sliders of a drawing, one line each: name, slider, exact value, and a
 * button for the range. They stand outside of the sheet, so that they can be
 * moved while the waveforms are on the screen.
 */

import type { SchematicSlider } from "../../contracts";
import { h } from "../../dom";
import { engineering } from "../../units";
import {
  isSame,
  lastPosition,
  mistakeInRange,
  mistakeInSlid,
  positionOf,
  rangeFor,
  ROWS,
  shownSliders,
  type Target,
  valueAt,
} from "../model/sliders";
import { cleaned, parseNumber, writeNumber } from "../model/values";
import type { Session } from "../session";
import { icon } from "./icons";
import "./sliders.css";

let count = 0;

/** One slider with what it changes. */
type Shown = ReturnType<typeof shownSliders>[number];

export class SliderPanel {
  readonly element = h("section", { class: "sliders", "aria-label": "Sliders", hidden: true });
  readonly #list = h("ul", { class: "sliders-list" });
  readonly #note = h("p", { class: "sliders-note", role: "status" });
  readonly #session: Session;
  #rows: Row[] = [];

  constructor(session: Session) {
    this.#session = session;
    this.element.append(this.#note, this.#list);
  }

  note(text: string): void {
    if (this.#note.textContent !== text) this.#note.textContent = text;
  }

  /** Shows the values as they are now. A slider that is moving keeps its element. */
  refresh(): void {
    const shown = shownSliders(this.#session.document);
    const rows = shown.map((one) => this.#rows.find((row) => isSame(row.slider, one.slider)) ?? new Row(this.#session, one));
    const isOther = rows.length !== this.#rows.length || rows.some((row, index) => row !== this.#rows[index]);
    if (isOther) {
      this.#rows = rows;
      this.#list.replaceChildren(...rows.map(({ element }) => element));
      this.element.hidden = rows.length === 0;
      if (rows.length === 0) this.note("");
    }
    shown.forEach((one, index) => rows[index]?.refresh(one));
  }
}

class Row {
  readonly element: HTMLLIElement;
  readonly #session: Session;
  readonly #label = h("label", { class: "slider-name" });
  readonly #range = h("input", { type: "range", class: "slider-range", min: 0, step: 1 });
  readonly #value = h("input", { ...FIELD, class: "field slider-value" });
  readonly #mistake = h("p", { class: "slider-mistake", role: "status" });
  readonly #settings: Settings;
  #shown: Shown;
  /** Grows with every press on the slider. */
  #gesture = 0;

  constructor(session: Session, shown: Shown) {
    this.#session = session;
    this.#shown = shown;
    const id = `slider-${++count}`;
    this.#range.id = id;
    this.#label.htmlFor = id;
    this.#mistake.id = `${id}-mistake`;
    this.#value.setAttribute("aria-describedby", this.#mistake.id);
    this.#settings = new Settings(session, id, () => this.#shown);
    this.element = h(
      "li",
      { class: "slider" },
      h("div", { class: "slider-line" }, this.#label, this.#range, this.#value, this.#settings.button),
      ...[this.#mistake, this.#settings.element],
    );
    this.#listen();
  }

  get slider(): SchematicSlider {
    return this.#shown.slider;
  }

  #listen(): void {
    const begin = () => this.#gesture++;
    this.#range.addEventListener("pointerdown", begin);
    this.#range.addEventListener("focus", begin);
    this.#range.addEventListener("input", () => {
      const { slider } = this.#shown;
      const text = writeNumber(valueAt(slider, Number(this.#range.value)));
      // Whatever somebody typed before counts no longer, a mistake neither.
      this.#complain(null);
      this.#value.value = text;
      this.#session.slide(slider, text, this.#gesture);
    });
    // `change` does not come when the slider is back where it began.
    for (const name of ["change", "pointerup", "pointercancel", "blur"]) {
      this.#range.addEventListener(name, () => this.#session.letGo());
    }
    this.#value.addEventListener("change", () => this.#type());
    this.#value.addEventListener("input", () => this.#complain(null));
  }

  #type(): void {
    const { slider, target } = this.#shown;
    const text = cleaned(this.#value.value);
    const mistake = mistakeInSlid(target, text);
    this.#complain(mistake);
    const value = parseNumber(text);
    if (mistake === null && value !== null && text !== target.text) this.#session.typeSlid(slider, text, value);
  }

  #complain(mistake: string | null): void {
    this.#mistake.textContent = mistake ?? "";
    this.#value.setAttribute("aria-invalid", String(mistake !== null));
  }

  refresh(shown: Shown): void {
    this.#shown = shown;
    const { slider, target } = shown;
    const { value, name, title, unit, text } = target;
    if (this.#label.textContent !== name) this.#label.textContent = name;
    this.#range.setAttribute("aria-label", title);
    this.#value.setAttribute("aria-label", `${title}, exact value${unit ? ` in ${unit}` : ""}`);
    this.#range.max = String(lastPosition(slider));
    // An expression is for the simulator to calculate, and nothing here could move it.
    this.#range.disabled = value === null;
    const position = String(value === null ? 0 : positionOf(slider, value));
    if (this.#range.value !== position) this.#range.value = position;
    this.#range.setAttribute("aria-valuetext", value === null ? text : readingOf(value, unit));
    const isTyping = document.activeElement === this.#value || this.#mistake.textContent !== "";
    if (!isTyping && this.#value.value !== text) this.#value.value = text;
    this.#settings.refresh(target);
  }
}

const FIELD = {
  ...{ type: "text", autocomplete: "off", autocapitalize: "off", spellcheck: "false", maxlength: 40 },
};

/** Such as `4.7 kΩ`, without zeros that say nothing. */
const readingOf = (value: number, unit: string): string =>
  unit === "%" ? `${value} %` : engineering(value, unit).replace(/\.0+(?=\D|$)|(\.\d*[1-9])0+(?=\D|$)/, "$1");

/** The range of a slider and its steps, which open below it. */
class Settings {
  readonly button = h("button", { class: "slider-more", type: "button", "aria-expanded": "false" }, icon("settings"));
  readonly element: HTMLElement;
  readonly #session: Session;
  readonly #current: () => Shown;
  readonly #low = h("input", { ...FIELD, class: "field" });
  readonly #high = h("input", { ...FIELD, class: "field" });
  readonly #log = h("select", { class: "field" }, h("option", { value: "log" }, "Logarithmic"), h("option", { value: "linear" }, "Linear"));
  readonly #row = h("select", { class: "field" }, ...[0, ...ROWS].map((row) => h("option", { value: row }, row === 0 ? "Smooth" : `E${row} values`)));
  readonly #step = h("input", { ...FIELD, class: "field" });
  readonly #rowField = labelled("Steps", this.#row);
  readonly #stepField = labelled("Step", this.#step);
  readonly #mistake = h("p", { class: "slider-mistake", role: "status" });

  constructor(session: Session, id: string, current: () => Shown) {
    this.#session = session;
    this.#current = current;
    const remove = h("button", { class: "button", type: "button" }, "Remove");
    remove.addEventListener("click", () => {
      const { component, key } = this.#current().slider;
      session.toggleSlider(component, key);
    });
    const fields = [labelled("From", this.#low), labelled("To", this.#high), labelled("Scale", this.#log)];
    this.element = h(
      "div",
      { class: "slider-settings", id: `${id}-settings`, role: "group", hidden: true },
      ...[...fields, this.#rowField, this.#stepField, remove, this.#mistake],
    );
    this.button.setAttribute("aria-controls", this.element.id);
    this.button.addEventListener("click", () => {
      this.element.hidden = !this.element.hidden;
      this.button.setAttribute("aria-expanded", String(!this.element.hidden));
      if (this.element.hidden) return;
      this.refresh(this.#current().target);
      this.element.scrollIntoView({ block: "nearest" });
    });
    for (const field of [this.#low, this.#high, this.#step]) field.addEventListener("change", () => this.#change());
    this.#row.addEventListener("change", () => this.#change());
    this.#log.addEventListener("change", () => this.#rescale());
  }

  #change(): void {
    const { slider } = this.#current();
    const [low, high, step] = [this.#low, this.#high, this.#step].map(({ value }) => parseNumber(value) ?? NaN);
    const range = { low: low ?? NaN, high: high ?? NaN, step: slider.log ? Number(this.#row.value) : (step ?? NaN) };
    this.#set({ ...slider, ...range });
  }

  /** The other scale, with a start that it can have and steps that suit it. */
  #rescale(): void {
    const { slider, target } = this.#current();
    const log = this.#log.value === "log";
    const usual = rangeFor({ ...target, value: slider.high / 2, unit: "V" });
    const low = log && !(slider.low > 0) ? slider.high / 1000 : slider.low;
    this.#set({ ...slider, low, log, step: log ? 0 : usual.step });
  }

  #set(slider: SchematicSlider): void {
    const mistake = mistakeInRange(slider);
    this.#mistake.textContent = mistake ?? "";
    if (mistake === null) this.#session.changeSlider(slider);
  }

  refresh({ title }: Target): void {
    const { slider } = this.#current();
    this.button.setAttribute("aria-label", `Range of ${title}`);
    this.button.title = `Range of ${title}`;
    this.element.setAttribute("aria-label", `Range of ${title}`);
    if (this.element.hidden || this.#mistake.textContent !== "") return;
    const active = document.activeElement;
    const show = (field: HTMLInputElement, value: number) => {
      if (field !== active) field.value = writeNumber(value);
    };
    show(this.#low, slider.low);
    show(this.#high, slider.high);
    if (!slider.log) show(this.#step, slider.step);
    this.#log.value = slider.log ? "log" : "linear";
    this.#row.value = slider.log ? String(slider.step) : "0";
    this.#rowField.hidden = !slider.log;
    this.#stepField.hidden = slider.log;
  }
}

const labelled = (text: string, field: HTMLElement): HTMLElement =>
  h("label", { class: "slider-field" }, h("span", {}, text), field);
