/** A row of push-buttons of which one is down. */

import { h } from "../../dom";
import "./switch.css";

export interface Choice<Id extends string> {
  id: Id;
  title: string;
}

export function pushButtons<Id extends string>(
  label: string,
  choices: readonly Choice<Id>[],
  onChoose: (id: Id) => void,
  chosen = choices[0]?.id,
): HTMLElement {
  const group = `choice-${crypto.randomUUID()}`;
  const buttons = choices.map(({ id, title }) => {
    const input = h("input", { type: "radio", name: group, value: id, checked: id === chosen });
    input.addEventListener("change", () => onChoose(id));
    return h("label", { class: "push-button" }, input, h("span", {}, title));
  });
  return h("fieldset", { class: "push-buttons" }, h("legend", { class: "lettering" }, label), ...buttons);
}
