/** Controls that show a part of the state and change it. */

import { h } from "../../dom";
import { parseNumber } from "../model/number";

export interface Control {
  element: HTMLElement;
  /** Shows what the state says now. */
  refresh(): void;
}

export interface ChoiceOptions<Value extends string> {
  label: string;
  options: readonly (readonly [value: Value, text: string])[];
  get(): Value;
  set(value: Value): void;
  enabled?(): boolean;
}

export function choice<Value extends string>(about: ChoiceOptions<Value>): Control {
  const { label, options, get, set, enabled } = about;
  const items = options.map(([value, text]) => h("option", { value }, text));
  const select = h("select", { class: "field" }, ...items);
  select.addEventListener("change", () => set(select.value as Value));
  return {
    element: h("label", { class: "scope-field" }, h("span", {}, label), select),
    refresh() {
      select.value = get();
      select.disabled = !(enabled?.() ?? true);
    },
  };
}

export interface ToggleOptions {
  text: string;
  get(): boolean;
  set(value: boolean): void;
  enabled?(): boolean;
}

/** A button that stays pressed. */
export function toggle({ text, get, set, enabled }: ToggleOptions): Control {
  const button = h("button", { class: "button", type: "button" }, text);
  button.addEventListener("click", () => set(!get()));
  return {
    element: button,
    refresh() {
      button.setAttribute("aria-pressed", String(get()));
      button.disabled = !(enabled?.() ?? true);
    },
  };
}

export function action(text: string, press: () => void, enabled?: () => boolean): Control {
  const button = h("button", { class: "button", type: "button" }, text);
  button.addEventListener("click", press);
  return {
    element: button,
    refresh() {
      button.disabled = !(enabled?.() ?? true);
    },
  };
}

export interface NumberOptions {
  label: string;
  /** Shown while nothing is typed. */
  automatic: string;
  get(): number | null;
  /** `null` for an empty field. */
  set(value: number | null): void;
}

export function numberField({ label, automatic, get, set }: NumberOptions): Control {
  const input = h("input", {
    class: "field",
    inputmode: "text",
    autocomplete: "off",
    placeholder: automatic,
    size: 8,
  });
  const show = () => {
    const value = get();
    input.value = value === null ? "" : String(value);
    input.removeAttribute("aria-invalid");
  };
  input.addEventListener("change", () => {
    const value = parseNumber(input.value);
    const valid = input.value.trim() === "" || (value !== null && value > 0);
    if (valid) set(value);
    else input.setAttribute("aria-invalid", "true");
  });
  return {
    element: h("label", { class: "scope-field" }, h("span", {}, label), input),
    refresh() {
      if (document.activeElement !== input && !input.hasAttribute("aria-invalid")) show();
    },
  };
}

/** Controls under a common name. */
export function group(title: string, controls: Control[], more = ""): Control {
  const name = h("legend", { class: "lettering" }, title);
  const row = h("div", { class: "scope-group-row" }, ...controls.map(({ element }) => element));
  return {
    element: h("fieldset", { class: `scope-group ${more}`.trim() }, name, row),
    refresh: () => controls.forEach((control) => control.refresh()),
  };
}

export interface EntryOptions {
  label: string;
  /** An example of what to write. */
  example: string;
  /** The text of the button. */
  action: string;
  get(): string;
  set(text: string): void;
  /** Takes the text, or gives a sentence for a mistake. */
  enter(text: string): string | null;
}

let entries = 0;

/** A text with a button, and with a message below for a mistake. */
export function entry(about: EntryOptions): Control {
  const { label, example, get, set, enter } = about;
  const id = `scope-entry-${++entries}`;
  const input = h("input", {
    class: "field",
    autocomplete: "off",
    autocapitalize: "off",
    spellcheck: "false",
    placeholder: example,
    "aria-describedby": id,
  });
  const mistake = h("p", { class: "scope-mistake", id, role: "status" });
  const complain = (message: string | null) => {
    mistake.textContent = message ?? "";
    if (message) input.setAttribute("aria-invalid", "true");
    else input.removeAttribute("aria-invalid");
  };
  input.addEventListener("input", () => {
    set(input.value);
    complain(null);
  });
  const press = () => complain(enter(input.value));
  input.addEventListener("keydown", (event) => event.key === "Enter" && press());
  const button = action(about.action, press);
  const field = h("label", { class: "scope-field" }, h("span", {}, label), input);
  return {
    element: h("div", { class: "scope-entry" }, field, button.element, mistake),
    refresh() {
      if (document.activeElement !== input) input.value = get();
    },
  };
}
