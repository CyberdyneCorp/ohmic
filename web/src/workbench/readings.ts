/** Everything about a simulation that is not a waveform. */

import type { AnalysisResult, Place, PointResult, SimulationResult } from "../contracts";
import { operatingPoint } from "../contracts";
import { h } from "../dom";
import { engineering } from "../units";

const STATUS: Record<SimulationResult["status"], string> = {
  running: "Running",
  done: "Finished",
  invalid: "The netlist cannot run",
  failed: "An analysis failed",
  stopped: "Stopped",
  crashed: "The simulator failed and was started again",
};

export class Readings {
  readonly element: HTMLElement;
  readonly #status = h("p", { role: "status", class: "lettering" });
  readonly #meter = h("progress", { max: 1, value: 0, "aria-label": "Progress" });
  readonly #messages = h("ul", { class: "readings-messages" });
  readonly #values = h("div", { class: "readings-values" });
  readonly #reveal: (place: Place) => void;

  constructor(reveal: (place: Place) => void) {
    this.#reveal = reveal;
    const parts = [this.#status, this.#meter, this.#messages, this.#values];
    this.element = h("section", { class: "readings", "aria-label": "Readings" }, ...parts);
    this.clear();
  }

  clear(): void {
    this.#status.textContent = "Ready";
    this.#meter.hidden = true;
    this.#messages.replaceChildren();
    this.#values.replaceChildren();
  }

  show(result: SimulationResult): void {
    const status = STATUS[result.status] + (result.message ? `: ${result.message}` : "");
    if (this.#status.textContent !== status) this.#status.textContent = status;
    this.#meter.hidden = result.status !== "running";
    this.#meter.value = result.progress.fraction;
    if (result.status === "running") return;
    this.#messages.replaceChildren(...this.#diagnostics(result), ...failures(result));
    this.#values.replaceChildren(...tables(result));
  }

  #diagnostics({ diagnostics }: SimulationResult): HTMLElement[] {
    return diagnostics.map(({ severity, message, hint, place }) => {
      const item = h("li", { class: severity }, message, hint ? `: ${hint}` : "");
      if (place && place.file === null) {
        const show = h("button", { class: "button", type: "button" }, `Line ${place.line}`);
        show.addEventListener("click", () => this.#reveal(place));
        item.prepend(show, " ");
      } else if (place) {
        item.prepend(`${place.file}, line ${place.line}: `);
      }
      return item;
    });
  }
}

function failures({ points, analyses }: SimulationResult): HTMLElement[] {
  const line = (label: string, error: string | null) =>
    error === null ? [] : [h("li", { class: "error" }, label ? `${label}: ${error}` : error)];
  return points.flatMap((point) => [
    ...line(point.label, point.error),
    ...point.analyses.flatMap(({ error }, index) =>
      line([point.label, `.${analyses[index]?.name}`].filter(Boolean).join(" "), error),
    ),
  ]);
}

function tables(result: SimulationResult): HTMLElement[] {
  const operating = operatingPoint(result).map(({ name, value, unit }) => {
    return [name, engineering(value, unit)];
  });
  const measured = result.points.flatMap((point) =>
    point.analyses.flatMap((analysis) => measurements(point, analysis)),
  );
  return [...table("Operating point", operating), ...table("Measurements", measured)];
}

function measurements({ label }: PointResult, analysis: AnalysisResult): string[][] {
  const named = (name: string) => (label ? `${name} (${label})` : name);
  return [
    ...analysis.measurements.map(({ name, value, error }) => [
      named(name),
      value === null ? (error ?? "") : engineering(value),
    ]),
    ...analysis.fourier.map(({ signal, distortion, error }) => [
      named(`THD of ${signal}`),
      error ?? (distortion === null ? "no fundamental" : `${distortion.toPrecision(4)} %`),
    ]),
  ];
}

function table(title: string, rows: string[][]): HTMLElement[] {
  if (rows.length === 0) return [];
  const body = rows.map(([name = "", value = ""]) =>
    h("tr", {}, h("th", { scope: "row" }, name), h("td", {}, value)),
  );
  return [h("table", {}, h("caption", {}, title), h("tbody", {}, ...body))];
}
