/**
 * One live example: it shows a recorded result at once, and replaces it by one
 * that was computed in the page as soon as the simulator can. A lamp says which
 * of the two is on the screen.
 */

import type { SimulationResult } from "../../contracts";
import { h } from "../../dom";
import type { RecordingName } from "../records";
import { loadRecording } from "../records";
import type { SimulationQueue } from "./queue";

export interface LiveOptions {
  /** The name of this example in the queue. */
  key: string;
  queue: SimulationQueue;
  /** Also gets the netlist, since a knob may have turned while it was simulated. */
  show: (result: SimulationResult, netlist: string) => void;
  /** What the netlists read. */
  files?: Readonly<Record<string, string>>;
}

const UNLOADED = "the simulator could not be downloaded. Check the connection, then change a value to try again";

const canSimulate = () => typeof WebAssembly === "object" && typeof Worker === "function";

export class Live {
  /** The lamp and its text. */
  readonly status = h("p", { class: "lamp", "data-state": "waiting" });
  readonly #options: LiveOptions;
  #shown = 0;
  #asked = 0;
  #since = 0;
  #isWaiting = false;

  constructor(options: LiveOptions) {
    this.#options = options;
  }

  /** Whether values can be changed at all. */
  get works(): boolean {
    return canSimulate();
  }

  /**
   * Simulates a netlist. With a recording, the example shows something new: the
   * recording appears first, and results of earlier netlists no longer count.
   */
  async run(netlist: string, recording?: RecordingName): Promise<void> {
    const request = ++this.#asked;
    this.#isWaiting = false;
    if (recording) this.#since = request;
    const playBack = recording && !this.#options.queue.loaded && this.#playBack(request, netlist, recording);
    if (!this.works) {
      await playBack;
      return this.#light("recorded", "Recorded result: this browser has no WebAssembly");
    }
    const answer = await this.#options.queue.run(this.#options.key, netlist, this.#options.files);
    if (!answer || request < this.#since) return;
    const { result, milliseconds } = answer;
    if (result.status !== "done") {
      await playBack;
      const message = result.status === "unloaded" ? UNLOADED : (result.message ?? problems(result));
      const start = this.#shown < this.#since ? "Recorded result" : "This did not work";
      return this.#light("recorded", `${start}: ${message}`);
    }
    this.#shown = request;
    this.#options.show(result, netlist);
    // What is on the screen no longer belongs to the knobs.
    if (!this.#isWaiting) this.#light("live", `Live: simulated in this page in ${Math.max(1, Math.round(milliseconds))} ms`);
  }

  /** From the next netlist on, results of earlier ones no longer count. */
  forget(): void {
    this.#since = this.#asked + 1;
  }

  /** Says that something has to happen before the next simulation. */
  wait(text: string): void {
    this.#isWaiting = true;
    this.#light("waiting", text);
  }

  async #playBack(request: number, netlist: string, recording: RecordingName): Promise<void> {
    const result = await loadRecording(recording);
    if (request !== this.#asked || this.#shown === request) return;
    this.#options.show(result, netlist);
    if (this.works) this.#light("recorded", "Recorded result, until the simulator has loaded");
  }

  #light(state: "waiting" | "recorded" | "live", text: string): void {
    this.status.dataset["state"] = state;
    this.status.textContent = text;
  }
}

function problems({ diagnostics, points }: SimulationResult): string {
  const failure = points.flatMap((point) => [point.error, ...point.analyses.map(({ error }) => error)]);
  return diagnostics[0]?.message ?? failure.find((error) => error !== null) ?? "no reason given";
}

/** Calls `start` once, when an element comes near the visible part of the page. The result ends the wait. */
export function whenNear(element: Element, start: () => void): () => void {
  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some(({ isIntersecting }) => isIntersecting)) return;
      observer.disconnect();
      start();
    },
    { rootMargin: "400px" },
  );
  observer.observe(element);
  return () => observer.disconnect();
}
