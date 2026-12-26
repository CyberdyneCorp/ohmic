/** The controls of the moving picture: play, time, rate, repeat, scale and what the colours mean. */

import { type ScaleName, SCALES } from "../../charges";
import { h } from "../../dom";
import { engineering } from "../../units";
import { iconButton } from "../view/toolbar";
import { icon } from "../view/icons";
import { ratesAround } from "./rates";

export interface BarActions {
  play(isPlaying: boolean): void;
  /** From 0 at the start to 1 at the end. */
  seek(share: number): void;
  setRate(rate: number): void;
  setRepeating(isRepeating: boolean): void;
  setScale(scale: ScaleName): void;
}

/** What the bar shows for one recording. */
export interface Reel {
  isSteady: boolean;
  usualRate: number;
  rate: number;
  volts: readonly [low: number, high: number];
  /** Such as the first point of a sweep. */
  note: string;
  /** What the picture leaves out, or an empty text. */
  warning: string;
}

const STEPS = 1000;
/** Digits of the time that is shown. More would only flicker. */
const DIGITS = 3;

/** Such as `100 µs/s`. */
const rateText = (rate: number): string => `${engineering(rate, "s", 1)}/s`;

function choice(label: string, className: string): HTMLSelectElement {
  return h("select", { class: `field ${className}`, "aria-label": label, title: label });
}

export class Bar {
  readonly element = h("div", { class: "sch-flow-bar", role: "group", "aria-label": "Moving charges" });
  readonly #reason = h("p", { class: "sch-flow-reason" });
  readonly #warning = h("p", { class: "sch-flow-warning" });
  readonly #play = iconButton("pause", "Pause");
  readonly #slider = h("input", {
    ...{ type: "range", min: 0, max: STEPS, step: 1, value: 0 },
    ...{ class: "sch-flow-slider", "aria-label": "Time of the simulation" },
  });
  readonly #time = h("span", { class: "sch-flow-time" });
  readonly #rate = choice("Seconds of the simulation in one second", "sch-flow-rate");
  readonly #repeat = iconButton("repeat", "Repeat");
  readonly #scale = choice("How the speed of the charges follows the current", "sch-flow-scale");
  readonly #low = h("span");
  readonly #high = h("span");
  readonly #ramp = h("span", { class: "sch-flow-ramp" });
  /** Stands on the sheet, beside the colours that it explains. */
  readonly legend = h("p", { class: "sch-flow-legend", hidden: true });
  readonly #note = h("span", { class: "sch-flow-note" });
  #isSteady = false;

  constructor(actions: BarActions) {
    this.legend.append(h("span", { class: "visually-hidden" }, "Colours of wires: "), this.#low, this.#ramp, this.#high, this.#note);
    this.#play.addEventListener("click", () => actions.play(this.#play.dataset["state"] !== "playing"));
    this.#slider.addEventListener("input", () => actions.seek(Number(this.#slider.value) / STEPS));
    this.#rate.addEventListener("change", () => actions.setRate(Number(this.#rate.value)));
    this.#repeat.addEventListener("click", () =>
      actions.setRepeating(this.#repeat.getAttribute("aria-pressed") !== "true"),
    );
    this.#scale.append(...SCALES.map(({ name, title }) => h("option", { value: name }, title)));
    this.#scale.addEventListener("change", () => actions.setScale(this.#scale.value as ScaleName));
    this.element.append(
      this.#reason,
      this.#warning,
      h("div", { class: "sch-flow-run" }, this.#play, this.#slider, this.#time),
      h("div", { class: "sch-flow-settings" }, this.#rate, this.#repeat, this.#scale),
    );
    this.showReason("");
  }

  /** Only a text, when there is nothing to play. */
  showReason(text: string): void {
    this.#reason.textContent = text;
    this.element.dataset["state"] = "empty";
    this.legend.hidden = true;
  }

  showReel({ isSteady, usualRate, rate, volts: [low, high], note, warning }: Reel): void {
    this.#isSteady = isSteady;
    this.legend.hidden = false;
    this.element.dataset["state"] = isSteady ? "steady" : "moving";
    this.#note.textContent = note;
    this.#warning.textContent = warning;
    this.#low.textContent = engineering(low, "V", 3);
    this.#high.textContent = engineering(high, "V", 3);
    if (isSteady) return;
    const rates = [...new Set([...ratesAround(usualRate), rate])].sort((a, b) => a - b);
    this.#rate.replaceChildren(...rates.map((one) => h("option", { value: one }, rateText(one))));
    this.#rate.value = String(rate);
  }

  /** From the lowest to the highest voltage. */
  showRamp(colours: readonly string[]): void {
    this.#ramp.style.background = `linear-gradient(to right, ${colours.join(", ")})`;
  }

  showPlaying(isPlaying: boolean): void {
    const state = isPlaying ? "playing" : "paused";
    if (this.#play.dataset["state"] === state) return;
    this.#play.dataset["state"] = state;
    this.#play.replaceChildren(icon(isPlaying ? "pause" : "play"));
    this.#play.setAttribute("aria-label", isPlaying ? "Pause" : "Play");
    this.#play.title = isPlaying ? "Pause" : "Play";
  }

  showSettings(isRepeating: boolean, scale: ScaleName): void {
    this.#repeat.setAttribute("aria-pressed", String(isRepeating));
    this.#scale.value = scale;
  }

  /** The text for screen readers changes only while nothing moves, so that they stay quiet. */
  showTime(time: number, share: number, isStill: boolean): void {
    if (this.#isSteady) return;
    const value = String(Math.round(share * STEPS));
    if (this.#slider.value !== value) this.#slider.value = value;
    const text = engineering(time, "s", DIGITS);
    if (this.#time.textContent !== text) this.#time.textContent = text;
    if (isStill) this.#slider.setAttribute("aria-valuetext", text);
  }
}
