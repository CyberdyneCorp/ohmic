/** Everything about a simulation that is not a waveform, and results as files. */

import type { Diagnostic, Place, SimulationResult } from "../contracts";
import { h } from "../dom";
import { messageText } from "../message";
import { setName, tableCsv, waveformCsv } from "./readings/csv";
import { type Reading, readings } from "./readings/tables";

const STATUS: Record<SimulationResult["status"], string> = {
  running: "Running",
  done: "Finished",
  invalid: "The netlist cannot run",
  failed: "An analysis failed",
  stopped: "Stopped",
  crashed: "The simulator failed and was started again",
  unloaded: "The simulator could not be downloaded. Check the connection, then press Run to try again",
};

function statusText({ status, message }: SimulationResult): string {
  if (!message) return STATUS[status];
  return status === "unloaded" ? `${STATUS[status]} (${message})` : `${STATUS[status]}: ${message}`;
}

/** A button that leads from a message to what it is about. */
export interface Link {
  text: string;
  follow(): void;
}

/** What can be saved, by the name in the list. */
type Export = { name: string; text: () => string[] };

export class Readings {
  readonly element: HTMLElement;
  readonly #status = h("p", { role: "status", class: "lettering" });
  readonly #meter = h("progress", { max: 1, value: 0, "aria-label": "Progress" });
  readonly #messages = h("ul", { class: "readings-messages", "aria-label": "Notes of the simulation" });
  readonly #values = h("div", { class: "readings-values" });
  readonly #choice = h("select", { class: "field", "aria-label": "Results to save" });
  readonly #save = h("button", { class: "button", type: "button" }, "Save as CSV");
  readonly #export = h("div", { class: "readings-export", hidden: true }, this.#choice, this.#save);
  readonly #linksTo: (place: Place) => Link[];
  readonly #of: string;
  #exports: Export[] = [];

  /** `circuit` tells the parts of several readings on one page apart, for screen readers. */
  constructor(linksTo: (place: Place) => Link[], circuit = "") {
    this.#linksTo = linksTo;
    this.#of = circuit && ` of ${circuit}`;
    this.#save.addEventListener("click", () => {
      const chosen = this.#exports[this.#choice.selectedIndex];
      if (chosen) saveCsv(chosen.name, chosen.text());
    });
    this.element = h(
      "section",
      { class: "readings", "aria-label": `Readings${this.#of}` },
      h("h2", { class: "visually-hidden" }, "Readings"),
      h("div", { class: "readings-bar" }, this.#status, this.#export),
      ...[this.#meter, this.#messages, this.#values],
    );
    this.clear();
  }

  /** Whether screen readers say nothing about a new status. */
  set isQuiet(isQuiet: boolean) {
    this.#status.setAttribute("aria-live", isQuiet ? "off" : "polite");
  }

  clear(): void {
    this.#status.textContent = "Ready";
    this.#meter.hidden = true;
    this.#messages.replaceChildren();
    this.#values.replaceChildren();
    this.#offer([]);
  }

  show(result: SimulationResult): void {
    const status = statusText(result);
    if (this.#status.textContent !== status) this.#status.textContent = status;
    this.#meter.hidden = result.status !== "running";
    this.#meter.value = result.progress.fraction;
    if (result.status === "running") return;
    this.showMessages(result.diagnostics, result.notes);
    this.#messages.append(...failures(result), ...texts(result));
    const tables = readings(result);
    this.#values.replaceChildren(...tables.map((table) => tableElement(table, this.#of)));
    this.#offer(exportsOf(result, tables));
  }

  /** Replaces the messages alone, as after a check. */
  showMessages(diagnostics: Diagnostic[], notes: string[] = []): void {
    const items = notes.map((note) => h("li", {}, ...messageText(note)));
    this.#messages.replaceChildren(...diagnostics.map((diagnostic) => this.#message(diagnostic)), ...items);
  }

  #offer(exports: Export[]): void {
    const chosen = this.#choice.value;
    this.#exports = exports;
    this.#export.hidden = exports.length === 0;
    this.#choice.replaceChildren(...exports.map(({ name }) => h("option", {}, name)));
    if (exports.some(({ name }) => name === chosen)) this.#choice.value = chosen;
  }

  #message({ severity, message, hint, place }: Diagnostic): HTMLElement {
    const item = h("li", { class: severity }, ...messageText(hint ? `${message}: ${hint}` : message));
    const buttons = (place ? this.#linksTo(place) : []).map(({ text, follow }) => {
      const button = h("button", { class: "button", type: "button" }, text);
      button.addEventListener("click", follow);
      return button;
    });
    item.prepend(...buttons.flatMap((button) => [button, " "]));
    return item;
  }
}

/** What models in Verilog-A wrote. */
const texts = ({ points }: SimulationResult): HTMLElement[] =>
  points.flatMap(({ analyses }) => analyses.flatMap(({ texts }) => texts.map((text) => h("li", {}, text))));

function failures({ points, analyses }: SimulationResult): HTMLElement[] {
  const line = (label: string, error: string | null) =>
    error === null ? [] : [h("li", { class: "error" }, ...messageText(label ? `${label}: ${error}` : error))];
  return points.flatMap((point) => [
    ...line(point.label, point.error),
    ...point.analyses.flatMap(({ error }, index) =>
      line([point.label, `.${analyses[index]?.name}`].filter(Boolean).join(" "), error),
    ),
  ]);
}

function tableElement({ title, head, shown }: Reading, of: string): HTMLElement {
  const columns = head.map((name) => h("th", { scope: "col" }, name));
  const rows = shown.map(([name = "", ...values]) =>
    h("tr", {}, h("th", { scope: "row" }, name), ...values.map((value) => h("td", {}, value))),
  );
  const table = h("table", {}, h("thead", {}, h("tr", {}, ...columns)), h("tbody", {}, ...rows));
  // Long tables scroll, so they must be reachable by keyboard.
  const frame = { class: "readings-table", role: "region", tabindex: 0, "aria-label": `${title}${of}` };
  return h("div", { class: "readings-reading" }, h("h3", {}, title), h("div", frame, table));
}

function exportsOf(result: SimulationResult, tables: Reading[]): Export[] {
  return [
    ...result.sets
      .filter(({ length }) => length > 0)
      .map((set) => ({ name: setName(result, set), text: () => waveformCsv(set) })),
    ...tables
      .filter(({ title }) => title !== "Operating point")
      .map((table) => ({ name: table.title, text: () => [tableCsv(table)] })),
  ];
}

function saveCsv(name: string, text: string[]): void {
  const address = URL.createObjectURL(new Blob(text, { type: "text/csv;charset=utf-8" }));
  const file = name.toLowerCase().replace(/[^a-z0-9.]+/g, "-").replace(/^-|-$/g, "");
  h("a", { href: address, download: `${file || "results"}.csv` }).click();
  // The browser needs the address until the download has started.
  setTimeout(() => URL.revokeObjectURL(address), 10_000);
}
