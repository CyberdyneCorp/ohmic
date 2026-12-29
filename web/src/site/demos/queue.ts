/**
 * Runs the simulations of the page one after another. Asking the simulator for
 * another one directly would stop the first and start its worker again.
 */

import type { SimulationResult, Simulator } from "../../contracts";

export interface Answer {
  result: SimulationResult;
  /** How long it took, without loading the simulator. */
  milliseconds: number;
}

interface Job {
  netlist: string;
  files: Readonly<Record<string, string>>;
  resolve: (answer: Answer | null) => void;
}

export class SimulationQueue {
  readonly #simulator: Simulator;
  readonly #jobs = new Map<string, Job>();
  #busy = false;
  #paused = false;
  #loaded = false;

  constructor(simulator: Simulator) {
    this.#simulator = simulator;
  }

  /** Whether the next simulation starts without loading anything. */
  get loaded(): boolean {
    return this.#loaded;
  }

  /** Gives `null` if a newer netlist with the same key comes before this one starts. */
  run(key: string, netlist: string, files: Job["files"] = {}): Promise<Answer | null> {
    return new Promise((resolve) => {
      this.#jobs.get(key)?.resolve(null);
      this.#jobs.set(key, { netlist, files, resolve });
      void this.#next();
    });
  }

  /** Leaves the simulator to others. What waits here goes on after `resume`. */
  pause(): void {
    this.#paused = true;
    if (this.#busy) this.#simulator.stop();
  }

  resume(): void {
    this.#paused = false;
    void this.#next();
  }

  async #next(): Promise<void> {
    const [key] = this.#jobs.keys();
    if (this.#busy || this.#paused || key === undefined) return;
    const job = this.#jobs.get(key);
    if (!job) return;
    this.#jobs.delete(key);
    this.#busy = true;
    let start = performance.now();
    const begin = () => (start = performance.now());
    const result = await this.#simulator.run({ netlist: { text: job.netlist, files: { ...job.files } } }, undefined, begin);
    const milliseconds = performance.now() - start;
    this.#busy = false;
    this.#loaded = !["crashed", "stopped", "unloaded"].includes(result.status);
    if (result.status !== "stopped") job.resolve({ result, milliseconds });
    else if (this.#jobs.has(key)) job.resolve(null);
    else this.#jobs.set(key, job);
    void this.#next();
  }
}
