/** Windows above the page, all with the same head, keys and look. */

import { h } from "./dom";

export function createDialog(title: string, ...content: Node[]): HTMLDialogElement {
  const close = h("button", { class: "button", type: "button" }, "Close");
  const head = h("div", { class: "dialog-head" }, h("h2", {}, title), close);
  const body = h("div", { class: "dialog-body", tabindex: 0 }, ...content);
  const dialog = h("dialog", { class: "dialog", "aria-label": title }, head, body);
  close.addEventListener("click", () => dialog.close());
  dialog.addEventListener("click", (event) => {
    // A click on the backdrop has the dialog itself as its target.
    if (event.target === dialog) dialog.close();
  });
  return dialog;
}

/** Keys and what they do. */
export function keyTable(rows: readonly (readonly [keys: string, action: string])[]): HTMLElement {
  const row = ([keys, action]: readonly [string, string]) =>
    h("div", {}, h("dt", {}, keys), h("dd", {}, action));
  return h("dl", { class: "dialog-keys" }, ...rows.map(row));
}

export interface Entry {
  title: string;
  about: string;
  choose(): void;
}

/** Things to choose from. */
export function entryList(entries: readonly Entry[]): HTMLElement {
  const items = entries.map(({ title, about, choose }) => {
    const button = h("button", { class: "dialog-entry", type: "button" }, h("strong", {}, title), about);
    button.addEventListener("click", choose);
    return h("li", {}, button);
  });
  return h("ul", { class: "dialog-entries" }, ...items);
}
