/** A round control for one value. The keyboard and screen readers use the range input inside. */

import { h, svg } from "../../dom";
import "./knob.css";

/** The pointer turns by three quarters of a circle. */
const TURN = 270;
const STEPS = 100;
/** Pixels of dragging from one end to the other. */
const TRAVEL = 220;

export interface KnobOptions {
  label: string;
  from: number;
  to: number;
  value: number;
  /** Equal steps multiply the value instead of adding to it. */
  log?: boolean;
  channel: 1 | 2 | 3 | 4 | 5 | 6;
  format: (value: number) => string;
  onChange: (value: number) => void;
  /** Called once when a turn has ended, by whatever means. */
  onRelease?: () => void;
}

/** From 0 to 1 along the knob, and back. */
export function position({ from, to, log }: KnobOptions, value: number): number {
  return log ? Math.log(value / from) / Math.log(to / from) : (value - from) / (to - from);
}

export function valueAt({ from, to, log }: KnobOptions, at: number): number {
  const value = log ? from * (to / from) ** at : from + at * (to - from);
  return Number(value.toPrecision(2));
}

export class Knob {
  readonly element: HTMLElement;
  readonly #options: KnobOptions;
  readonly #input: HTMLInputElement;
  readonly #pointer = svg("g", {}, svg("path", { class: "knob-pointer", d: "M0 -30V-14" }));
  readonly #reading = h("output", { class: "knob-reading" });
  #value: number;
  #isTurning = false;

  constructor(options: KnobOptions) {
    this.#options = options;
    this.#value = options.value;
    const range = { type: "range", min: 0, max: STEPS, step: 1, "aria-label": options.label };
    this.#input = h("input", { ...range, class: "visually-hidden" });
    const dial = svg(
      "svg",
      { viewBox: "-50 -50 100 100", class: "knob-dial", "aria-hidden": true },
      svg("path", { class: "knob-scale", d: scale() }),
      svg("circle", { class: "knob-ring", "data-ring": options.channel, r: 35 }),
      svg("circle", { class: "knob-cap", r: 30 }),
      this.#pointer,
    );
    const name = h("span", { class: "lettering", "aria-hidden": true }, options.label);
    this.element = h("div", { class: "knob" }, name, this.#input, dial, this.#reading);
    this.#input.addEventListener("input", () => this.#turn(Number(this.#input.value) / STEPS));
    this.#input.addEventListener("change", () => this.#release());
    dial.addEventListener("pointerdown", (event) => this.#drag(dial, event));
    dial.addEventListener("dblclick", () => {
      this.#turn(position(options, options.value));
      this.#release();
    });
    this.#show();
  }

  get value(): number {
    return this.#value;
  }

  /** Turns the knob without telling anybody. */
  set(value: number): void {
    this.#value = value;
    this.#show();
  }

  set disabled(disabled: boolean) {
    this.#input.disabled = disabled;
    this.element.classList.toggle("knob-disabled", disabled);
  }

  #turn(at: number): void {
    const value = valueAt(this.#options, Math.min(Math.max(at, 0), 1));
    if (value === this.#value) return;
    this.#value = value;
    this.#show();
    this.#isTurning = true;
    this.#options.onChange(value);
  }

  #release(): void {
    if (!this.#isTurning) return;
    this.#isTurning = false;
    this.#options.onRelease?.();
  }

  #show(): void {
    const at = position(this.#options, this.#value);
    this.#pointer.setAttribute("transform", `rotate(${(at - 0.5) * TURN})`);
    this.#input.value = String(Math.round(at * STEPS));
    const text = this.#options.format(this.#value);
    this.#input.setAttribute("aria-valuetext", text);
    this.#reading.textContent = text;
  }

  /** Up or to the right turns the knob clockwise. */
  #drag(dial: SVGSVGElement, down: PointerEvent): void {
    if (this.#input.disabled || down.button !== 0) return;
    down.preventDefault();
    this.#input.focus({ preventScroll: true });
    dial.setPointerCapture(down.pointerId);
    const start = position(this.#options, this.#value);
    const ending = new AbortController();
    const { signal } = ending;
    const move = ({ clientX, clientY }: PointerEvent) =>
      this.#turn(start + (clientX - down.clientX - (clientY - down.clientY)) / TRAVEL);
    dial.addEventListener("pointermove", move, { signal });
    const end = () => {
      ending.abort();
      this.#release();
    };
    dial.addEventListener("lostpointercapture", end, { signal });
  }
}

/** Eleven marks around the knob. */
function scale(): string {
  return Array.from({ length: 11 }, (_, index) => {
    const angle = ((index / 10 - 0.5) * TURN * Math.PI) / 180;
    const point = (radius: number) =>
      `${(radius * Math.sin(angle)).toFixed(2)} ${(-radius * Math.cos(angle)).toFixed(2)}`;
    return `M${point(40)}L${point(index % 5 === 0 ? 48 : 45)}`;
  }).join("");
}
