/** Controls that show a part of the state and change it. */

import { h } from "../../dom";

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

const FACTORS: Record<string, number> = {
  f: 1e-15,
  p: 1e-12,
  n: 1e-9,
  u: 1e-6,
  µ: 1e-6,
  m: 1e-3,
  "": 1,
  k: 1e3,
  meg: 1e6,
  g: 1e9,
  t: 1e12,
};

/**
 * A number such as `4.7k` or `2meg`; a unit may follow. Unlike in netlists, a
 * capital `M` is mega: these are frequencies, and nobody means millihertz.
 */
export function parseNumber(text: string): number | null {
  const match = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*(meg|[fpnuµmkgt]?)(?:hz|v|a|s)?$/i.exec(
    text.trim(),
  );
  if (!match) return null;
  const prefix = match[2]!;
  return Number(match[1]) * (prefix === "M" ? 1e6 : FACTORS[prefix.toLowerCase()]!);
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
