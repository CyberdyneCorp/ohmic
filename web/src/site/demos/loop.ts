/** Charges that move round the first circuit of the instrument, with the current that was simulated. */

import { lengthOf, Row, SCALES, speedOf, strengthOf } from "../../charges";
import type { SimulationResult } from "../../contracts";
import { h, svg } from "../../dom";
import { column, NOTHING, table } from "./read";

/** Units of the drawing for a grid step, on which charges have their distance. */
const UNIT = 9;
/** Real seconds for the whole simulation. */
const DURATION = 14;
const LONGEST_FRAME = 0.1;

/** From one ground through source, resistor, inductor and capacitor to the other. */
const CORNERS =
  "40 104 40 20 83 20 86 12 92 28 98 12 104 28 110 12 114 20 170 20 " +
  "171 16.5 175 14 179 16.5 180 20 181 16.5 185 14 189 16.5 190 20 " +
  "191 16.5 195 14 199 16.5 200 20 201 16.5 205 14 209 16.5 210 20 250 20 250 60 250 68 250 104";
/** The place between the plates of the capacitor, from its first corner. */
const PLATES = 2;

function lineOf(corners: string) {
  const numbers = corners.split(" ").map((one) => Number(one) / UNIT);
  const path = numbers.flatMap((x, at) => (at % 2 === 0 ? [{ x, y: numbers[at + 1] ?? 0 }] : []));
  const [near, far] = [PLATES, PLATES - 1].map((back) => lengthOf(path.slice(0, path.length - back)));
  return { path, length: lengthOf(path), isClosed: false, gaps: [[near ?? 0, far ?? 0]] as const };
}

export class Loop {
  /** Stops and starts the charges, which move for longer than a few seconds. */
  readonly button = h("button", { class: "loop-button", type: "button", hidden: true });
  readonly #row = new Row(lineOf(CORNERS));
  readonly #dots = Array.from({ length: this.#row.count }, () => svg("circle", { class: "charge", r: 0 }));
  readonly #layer = svg("g", {}, ...this.#dots);
  readonly #drawing: Element;
  readonly #watcher: IntersectionObserver;
  #times: Float64Array = NOTHING;
  #currents: Float64Array = NOTHING;
  #reference = 0;
  #time = 0;
  #step = 0;
  #isVisible = false;
  #isPlaying = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  #frame: number | null = null;
  #last: number | null = null;

  constructor(drawing: Element) {
    this.#drawing = drawing;
    drawing.append(this.#layer);
    this.button.addEventListener("click", () => {
      this.#isPlaying = !this.#isPlaying;
      this.#wake();
    });
    // A hidden drawing is not visible either.
    this.#watcher = new IntersectionObserver((entries) => {
      this.#isVisible = entries.at(-1)?.isIntersecting ?? false;
      this.#wake();
    });
    this.#watcher.observe(drawing);
    document.addEventListener("visibilitychange", this.#wake);
  }

  show(result: SimulationResult): void {
    const set = table(result, "tran");
    // A recorded result has only the voltages.
    if (!set?.scale || !set.waves.some(({ name }) => name === "i(l1)")) return;
    this.#times = set.scale.real;
    this.#currents = column(set, "i(l1)");
    this.#step = 0;
    this.#reference = this.#currents.reduce((most, one) => Math.max(most, Math.abs(one)), 0) / 2;
    this.button.hidden = false;
    this.#wake();
  }

  destroy(): void {
    this.#stop();
    this.#watcher.disconnect();
    document.removeEventListener("visibilitychange", this.#wake);
  }

  readonly #wake = (): void => {
    this.button.textContent = this.#isPlaying ? "Stop the charges" : "Move the charges";
    this.button.toggleAttribute("hidden", this.#times.length === 0 || this.#drawing.hasAttribute("hidden"));
    const runs = this.#isPlaying && this.#isVisible && document.visibilityState !== "hidden";
    if (!runs || this.#times.length === 0) return this.#stop();
    this.#frame ??= requestAnimationFrame(this.#tick);
  };

  #stop(): void {
    if (this.#frame !== null) cancelAnimationFrame(this.#frame);
    this.#frame = this.#last = null;
  }

  readonly #tick = (now: number): void => {
    this.#frame = requestAnimationFrame(this.#tick);
    const seconds = this.#last === null ? 0 : Math.min((now - this.#last) / 1000, LONGEST_FRAME);
    this.#last = now;
    const speed = speedOf(this.#currentAfter(seconds), this.#reference, SCALES[0].power);
    this.#row.move(speed * seconds);
    this.#layer.setAttribute("opacity", strengthOf(speed).toFixed(2));
    let next = 0;
    this.#row.place((x, y, size) => {
      const dot = this.#dots[next++];
      dot?.setAttribute("cx", (x * UNIT).toFixed(1));
      dot?.setAttribute("cy", (y * UNIT).toFixed(1));
      dot?.setAttribute("r", (2.6 * size).toFixed(2));
    });
    for (; next < this.#dots.length; next++) this.#dots[next]?.setAttribute("r", "0");
  };

  /** Goes on in time, and round to the start. */
  #currentAfter(seconds: number): number {
    const end = this.#times.at(-1) ?? 0;
    this.#time += (seconds * end) / DURATION;
    if (this.#time >= end) [this.#time, this.#step] = [0, 0];
    while ((this.#times[this.#step + 1] ?? Infinity) <= this.#time) this.#step++;
    const [before, after] = [this.#times[this.#step] ?? 0, this.#times[this.#step + 1] ?? end];
    const [from, to] = [this.#currents[this.#step] ?? 0, this.#currents[this.#step + 1] ?? 0];
    return after > before ? from + ((to - from) * (this.#time - before)) / (after - before) : from;
  }
}
