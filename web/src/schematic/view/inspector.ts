/** Below the sheet: the values of the selected part, or those of the circuit. */

import type { SchematicComponent, SchematicProblem } from "../../contracts";
import { h } from "../../dom";
import { messageText } from "../../message";
import { type Suggestion, suggestAnalyses } from "../model/analyses";
import { definitionOf, isElement, type Parameter, type Rule } from "../model/catalogue";
import {
  cleaned,
  doubtAbout,
  isExpression,
  mistakeOf,
  parametersInUse,
  parseNumber,
  valueOf,
} from "../model/values";
import { logicPins } from "../model/logic";
import { paramsIn } from "../model/params";
import { pinTitle } from "../model/block";
import { canSlide, isSame, targetOf } from "../model/sliders";
import { engineering } from "../../units";
import type { Session } from "../session";
import { icon } from "./icons";

/** Values that need room. */
const WIDE: ReadonlySet<Rule> = new Set(["points", "waveform", "text", "pins"]);
let fields = 0;

interface Field {
  element: HTMLElement;
  /** Shows a value from elsewhere, such as undo, unless it is being typed. */
  refresh(): void;
}

export class Inspector {
  readonly element = h("div", { class: "sch-inspector" });
  readonly #session: Session;
  /** What is shown now. The form is only made again when this changes. */
  #shown = "";
  #fields: Field[] = [];
  #problems: SchematicProblem[] = [];
  readonly #messages = h("ul", { class: "sch-messages" });

  constructor(session: Session) {
    this.#session = session;
  }

  focus(): void {
    const input = this.element.querySelector<HTMLInputElement>("[data-first]");
    input?.focus();
    input?.select();
  }

  refresh(problems: SchematicProblem[]): void {
    this.#problems = problems;
    const { selected, selection } = this.#session;
    const shape = selected
      ? [selected.id, selected.kind, ...parametersInUse(selected).map(({ key }) => key)].join(" ")
      : `none ${selection.size}`;
    if (shape !== this.#shown) {
      const hadFocus = this.element.contains(document.activeElement);
      const active = hadFocus ? document.activeElement?.getAttribute("name") : null;
      this.#shown = shape;
      this.#build(selected);
      const names = [...this.element.querySelectorAll<HTMLElement>("[name]")];
      const field = names.find((one) => one.getAttribute("name") === active);
      field?.focus();
      // Typing the first letter of a model removes other fields. The next letter follows it.
      if (field instanceof HTMLInputElement) field.setSelectionRange(-1, -1);
    }
    for (const field of this.#fields) field.refresh();
    this.#showMessages(selected);
  }

  #build(selected: SchematicComponent | null): void {
    if (selected) {
      const { title } = definitionOf(selected.kind);
      this.#fields = this.#partFields(selected);
      const form = h("div", { class: "sch-fields" }, ...this.#fields.map(({ element }) => element));
      this.element.replaceChildren(h("p", { class: "sch-heading" }, title), form, this.#messages);
      return;
    }
    const { size } = this.#session.selection;
    if (size > 0) {
      this.#fields = [];
      const text = `${size} selected. Drag to move, R turns, M mirrors, Del deletes.`;
      this.element.replaceChildren(h("p", {}, text), this.#messages);
      return;
    }
    this.#fields = [this.#title(), this.#directives(), this.#paramSliders()];
    this.element.replaceChildren(...this.#fields.map(({ element }) => element), this.#messages);
  }

  #showMessages(selected: SchematicComponent | null): void {
    const own = selected ? this.#problems.filter(({ component }) => component === selected.id) : [];
    // Mistakes in values stand at their field already.
    const others = own.filter(({ message }) => !message.startsWith(`${selected?.name}: `));
    this.#messages.replaceChildren(
      ...others.map(({ severity, message }) => h("li", { class: severity }, ...messageText(message))),
    );
  }

  #current(id: string): SchematicComponent | undefined {
    return this.#session.document.components.find((component) => component.id === id);
  }

  #partFields(component: SchematicComponent): Field[] {
    const { id, kind } = component;
    const names: Field[] = [];
    if (kind === "label" || isElement(kind)) {
      const title = kind === "label" ? "Net name" : "Name";
      const read = () => this.#current(id)?.name ?? "";
      const isFirst = kind === "label";
      names.push(
        textField(title, "name", read, (text) => this.#session.setName(id, text), { isFirst }),
      );
    }
    const values = parametersInUse(component).map((parameter, index) =>
      this.#valueField(id, parameter, index === 0),
    );
    return [...names, ...values];
  }

  #valueField(id: string, parameter: Parameter, isFirst: boolean): Field {
    const read = () => {
      const component = this.#current(id);
      return component ? valueOf(component, parameter) : "";
    };
    const write = (text: string) => this.#session.setValue(id, parameter.key, text);
    if (parameter.choices) return choiceField(parameter, read, write);
    if (parameter.rule === "source") return this.#sourceField(id, parameter, read, write);
    const title = parameter.unit ? `${parameter.label} (${parameter.unit})` : parameter.label;
    const wide = WIDE.has(parameter.rule);
    const note = (text: string) => readingOf(this.#current(id), parameter, text);
    const field = textField(title, parameter.key, read, write, { isFirst, wide, note });
    return canSlide(parameter) ? this.#withSlider(field, id, parameter) : field;
  }

  /** The text of a file, which can be typed or opened. */
  #sourceField(id: string, { key, label }: Parameter, read: () => string, write: (text: string) => void): Field {
    const field = `sch-field-${++fields}`;
    const area = h("textarea", {
      ...{ id: field, name: key, class: "field sch-directives", rows: 8, wrap: "off" },
      ...{ spellcheck: "false", autocapitalize: "off", "aria-describedby": `${field}-note` },
    });
    area.addEventListener("input", () => write(area.value));
    const file = h("input", { type: "file", accept: ".v,.sv,text/plain", hidden: true });
    file.addEventListener("change", async () => {
      const [chosen] = file.files ?? [];
      file.value = "";
      if (chosen) this.#session.setSource(id, chosen.name, await chosen.text());
    });
    const open = h("button", { class: "sch-chip", type: "button" }, "Open a file of Verilog");
    open.addEventListener("click", () => file.click());
    const note = h("p", { id: `${field}-note`, class: "sch-note" });
    const element = h("div", { class: "sch-field wide" }, h("label", { for: field }, label), area, note, open, file);
    const refresh = () => {
      keep(area, read());
      const component = this.#current(id);
      const { pins, mistake } = component ? logicPins(component) : { pins: [], mistake: null };
      note.textContent = mistake ?? `Pins: ${pins.map(pinTitle).join(", ")}`;
      note.className = mistake === null ? "sch-note" : "sch-note error";
      area.setAttribute("aria-invalid", String(mistake !== null));
    };
    return { element, refresh };
  }

  /** A button beside the field that gives its value a slider. */
  #withSlider({ element, refresh }: Field, id: string, { key, label }: Parameter): Field {
    const button = h("button", { class: "sch-slide", type: "button", "aria-label": `Slider for ${label}` }, icon("slider"));
    button.addEventListener("click", () => this.#session.toggleSlider(id, key));
    element.querySelector("input")?.after(button);
    element.classList.add("sliding");
    return {
      element,
      refresh: () => {
        refresh();
        const { document } = this.#session;
        const isOn = document.sliders?.some((slider) => isSame(slider, { component: id, key })) ?? false;
        const canMove = isOn || targetOf(document, { component: id, key })?.value != null;
        button.setAttribute("aria-pressed", String(isOn));
        button.setAttribute("aria-disabled", String(!canMove));
        button.title = isOn ? "Remove the slider" : canMove ? "Add a slider for this value" : "A slider needs a number";
      },
    };
  }

  /** A button for each `.param` that has a number, which gives it a slider. */
  #paramSliders(): Field {
    const chips = h("div", { class: "sch-chips" });
    const element = h("div", { class: "sch-analysis", role: "group", "aria-label": "Sliders for parameters" }, h("span", { class: "sch-chips-title" }, "Sliders for .param"), chips);
    let shown = "";
    const refresh = () => {
      const { directives, sliders = [] } = this.#session.document;
      const names = paramsIn(directives).filter(({ text }) => parseNumber(text) !== null).map(({ name }) => name);
      element.hidden = names.length === 0;
      if (names.join(" ") !== shown) {
        shown = names.join(" ");
        chips.replaceChildren(...names.map((name) => {
          const button = h("button", { class: "sch-chip sch-chip-switch", type: "button" }, name);
          button.addEventListener("click", () => this.#session.toggleSlider(null, name));
          return button;
        }));
      }
      names.forEach((key, index) => {
        const isOn = sliders.some((slider) => isSame(slider, { component: null, key }));
        chips.children[index]?.setAttribute("aria-pressed", String(isOn));
      });
    };
    return { element, refresh };
  }

  #title(): Field {
    const read = () => this.#session.document.title;
    const write = (text: string) => this.#session.setText("title", text);
    return textField("Title", "title", read, write, { wide: true });
  }

  #directives(): Field {
    const id = `sch-field-${++fields}`;
    const area = h("textarea", {
      id,
      class: "field sch-directives",
      name: "directives",
      rows: 4,
      spellcheck: "false",
      autocapitalize: "off",
    });
    const write = (text: string) => this.#session.setText("directives", text);
    area.addEventListener("input", () => write(area.value));
    const suggestions = () => suggestAnalyses(this.#session.document);
    const buttons = suggestions().map(({ title }, index) => {
      const button = h("button", { class: "sch-chip", type: "button" }, title);
      button.addEventListener("click", () => {
        const { statement } = suggestions()[index] ?? {};
        const { directives } = this.#session.document;
        if (statement) write([directives.trimEnd(), statement].filter(Boolean).join("\n"));
      });
      return button;
    });
    const refresh = () => {
      keep(area, this.#session.document.directives);
      suggestions().forEach((suggestion, index) => describe(buttons[index], suggestion));
    };
    const element = h(
      "div",
      { class: "sch-analysis" },
      h("label", { for: id }, "Analyses and other statements"),
      area,
      h("div", { class: "sch-chips", role: "group", "aria-label": "Add an analysis" }, ...buttons),
    );
    return { element, refresh };
  }
}

/** Says what a button would add, or what it needs before it can. */
function describe(button: HTMLElement | undefined, { statement, needs }: Suggestion): void {
  // Not `disabled`: then nobody could read why.
  button?.setAttribute("aria-disabled", String(statement === null));
  button?.setAttribute("title", statement ?? needs);
}

/** Sets a value without moving the caret of somebody who types it. */
function keep(
  input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
  text: string,
): void {
  if (input.value !== text) input.value = text;
}

interface Note {
  text: string;
  severity: "error" | "warning" | null;
}

/** What the simulator will understand, or why it will not. */
function readingOf(
  component: SchematicComponent | undefined,
  parameter: Parameter,
  text: string,
): Note {
  const mistake = component ? mistakeOf(component, parameter, text) : null;
  if (mistake) return { text: mistake, severity: "error" };
  const value = parseNumber(text);
  const doubt = doubtAbout(parameter, text);
  const isPlain = value === null || parameter.unit === "%" || parameter.unit === "";
  const reading = isPlain ? "" : `= ${engineering(value, parameter.unit, 3)}`;
  if (doubt) return { text: `${reading}. ${doubt}`, severity: "warning" };
  if (isExpression(text)) return { text: "an expression", severity: null };
  return { text: cleaned(text) === "" ? "not used" : reading, severity: null };
}

interface FieldOptions {
  isFirst?: boolean;
  wide?: boolean;
  note?: (text: string) => Note;
}

function textField(
  title: string,
  name: string,
  read: () => string,
  write: (text: string) => void,
  { isFirst = false, wide = false, note }: FieldOptions = {},
): Field {
  const id = `sch-field-${++fields}`;
  const input = h("input", {
    id,
    name,
    class: "field",
    type: "text",
    autocomplete: "off",
    autocapitalize: "off",
    spellcheck: "false",
    maxlength: name === "name" ? 60 : 2000,
    "data-first": isFirst,
    "aria-describedby": note ? `${id}-note` : false,
  });
  const message = h("p", { id: `${id}-note`, class: "sch-note" });
  input.addEventListener("input", () => write(input.value));
  const element = h("div", { class: wide ? "sch-field wide" : "sch-field" });
  element.append(h("label", { for: id }, title), input);
  if (note) element.append(message);
  const refresh = () => {
    keep(input, read());
    if (!note) return;
    const { text, severity } = note(input.value);
    message.textContent = text;
    message.className = `sch-note ${severity ?? ""}`.trim();
    input.setAttribute("aria-invalid", String(severity === "error"));
  };
  return { element, refresh };
}

function choiceField(
  { label, key, choices = [] }: Parameter,
  read: () => string,
  write: (text: string) => void,
): Field {
  const id = `sch-field-${++fields}`;
  const options = choices.map((choice) => h("option", { value: choice }, choice));
  const select = h("select", { id, name: key, class: "field" }, ...options);
  select.addEventListener("change", () => write(select.value));
  const element = h("div", { class: "sch-field" }, h("label", { for: id }, label), select);
  return { element, refresh: () => keep(select, read()) };
}
