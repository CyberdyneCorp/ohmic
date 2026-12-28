/**
 * The sliders of a drawing, one line each: name, slider, exact value, and a
 * button for the range. They stand outside of the sheet, so that they can be
 * moved while the waveforms are on the screen.
 */

import type { SchematicSlider } from "../../contracts";
import { h } from "../../dom";
import {
  isSame,
  mistakeInRange,
  mistakeInSlid,
  rangeFor,
  ROWS,
  shownSliders,
  type Target,
} from "../model/sliders";
import { parseNumber, writeNumber } from "../model/values";
import type { Session } from "../session";
import { icon } from "./icons";
import { FIELD, SliderLine } from "./slider-line";
import "./sliders.css";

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
  readonly #line: SliderLine;
  readonly #settings: Settings;
  #shown: Shown;

  constructor(session: Session, shown: Shown) {
    this.#shown = shown;
    this.#line = new SliderLine({
      slide: (text, gesture) => session.slide(this.slider, text, gesture),
      letGo: () => session.letGo(),
      mistakeIn: (text) => mistakeInSlid(this.#shown.target, text),
      type: (text, value) => session.typeSlid(this.slider, text, value),
    });
    this.#settings = new Settings(session, this.#line.id, () => this.#shown);
    this.#line.element.append(this.#settings.button);
    this.element = h("li", { class: "slider" }, this.#line.element, this.#line.mistake, this.#settings.element);
  }

  get slider(): SchematicSlider {
    return this.#shown.slider;
  }

  refresh(shown: Shown): void {
    this.#shown = shown;
    this.#line.show({ range: shown.slider, ...shown.target });
    this.#settings.refresh(shown.target);
  }
}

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
