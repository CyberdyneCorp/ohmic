/** Tables of numbers below the screen. */

import { h } from "../../dom";
import { engineering } from "../../units";

/** The first column names the rows. A name in the head may have the colour of a channel. */
export interface TableContent {
  title: string;
  head: { text: string; channel?: number }[];
  rows: string[][];
}

export function dataTable({ title, head, rows }: TableContent): HTMLElement {
  const cells = head.map(({ text, channel = 0 }) =>
    text === ""
      ? h("td")
      : h("th", { scope: "col", ...(channel ? { "data-channel": channel } : {}) }, text),
  );
  const body = rows.map(([name = "", ...values]) =>
    h("tr", {}, h("th", { scope: "row" }, name), ...values.map((value) => h("td", {}, value))),
  );
  const table = h(
    "table",
    { class: "scope-table" },
    h("caption", { class: "lettering" }, title),
    h("thead", {}, h("tr", {}, ...cells)),
    h("tbody", {}, ...body),
  );
  // Wide tables scroll by themselves, also with the keyboard.
  return h("div", { class: "scope-table-frame", tabindex: 0, role: "group", "aria-label": title }, table);
}

/** With a proper minus sign, and none before a zero. */
const signed = (text: string) => text.replace(/^-(?=0(\.0*)?(?![\d.]))/, "").replace(/^-/, "−");

/** A value with its unit: decibels and degrees without prefixes. */
export function reading(value: number | null, unit: string): string {
  if (value === null || Number.isNaN(value)) return "–";
  if (value === -Infinity) return "−∞";
  if (value === Infinity) return "∞";
  if (unit === "°") return signed(`${value.toFixed(1)}°`);
  if (unit.startsWith("dB")) return signed(`${value.toFixed(2)} ${unit}`);
  return signed(engineering(value, unit));
}

export const percent = (share: number | null): string =>
  share === null ? "–" : `${Number((100 * share).toPrecision(4))} %`;
