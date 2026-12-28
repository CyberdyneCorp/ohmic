/** Simulations of the netlists of a page: one after another, since one simulator serves them all. */

import type { NetlistDocument, SimulationResult } from "../contracts";
import { persistently } from "../retry";

/** Who wants a simulation. The page itself does when a netlist comes into view. */
export type Asker = "reader" | "slider" | "page";

export interface Order {
  netlist: NetlistDocument;
  by: Asker;
  /** Whether the result has the currents for the moving charges. */
  currents?: boolean;
  /** The simulation itself begins, after others and after the simulator is loaded. */
  onBegin?: () => void;
  onUpdate?: (result: SimulationResult) => void;
}

/** - `late`: nobody asked for the simulation, and it takes long */
export type Outcome = { result: SimulationResult } | { result: null; reason: "stopped" | "late" | "unloaded" };

type Tools = typeof import("./tools");

/** Milliseconds for a simulation that nobody asked for. */
export const LIMIT = 3000;

let loading: Promise<Tools> | null = null;

/** The simulator and what shows its results. They load when a netlist runs for the first time. */
export function loadTools(): Promise<Tools> {
  loading ??= persistently(() => import("./tools"));
  loading.catch(() => (loading = null));
  return loading;
}

export class Run {
  readonly #order: Order;
  #state: "waiting" | "running" | "over" = "waiting";
  #by: Asker;
  #limit: ReturnType<typeof setTimeout> | null = null;
  #end: (outcome: Outcome) => void = () => {};
  readonly ended = new Promise<Outcome>((resolve) => (this.#end = resolve));

  constructor(order: Order) {
    this.#order = order;
    this.#by = order.by;
  }

  get by(): Asker {
    return this.#by;
  }

  /** Whether another one is under way. */
  get isWaiting(): boolean {
    return this.#state === "waiting";
  }

  /** Somebody pressed Run for what the page began by itself. */
  adopt(): void {
    this.#by = "reader";
    this.#forgetLimit();
  }

  stop(reason: "stopped" | "late" = "stopped"): void {
    if (this.#state === "over") return;
    const isRunning = this.#state === "running";
    this.#finish({ result: null, reason });
    if (isRunning) void loadTools().then(({ simulator }) => simulator.stop());
  }

  async start(): Promise<void> {
    if (this.#state !== "waiting") return;
    this.#state = "running";
    const { netlist, currents = false, onUpdate } = this.#order;
    try {
      const { simulator } = await loadTools();
      // Loading takes a while, in which somebody may press Stop.
      if (this.#isOver) return;
      const update = (result: SimulationResult) => {
        if (!this.#isOver) onUpdate?.(result);
      };
      const result = await simulator.run({ netlist, currents }, update, () => this.#begin());
      this.#finish({ result });
    } catch {
      this.#finish({ result: null, reason: "unloaded" });
    }
  }

  /** A function, as the compiler believes that the state stays what it was before a wait. */
  get #isOver(): boolean {
    return this.#state === "over";
  }

  #begin(): void {
    if (this.#isOver) return;
    if (this.#by === "page") this.#limit = setTimeout(() => this.stop("late"), LIMIT);
    this.#order.onBegin?.();
  }

  #forgetLimit(): void {
    if (this.#limit) clearTimeout(this.#limit);
    this.#limit = null;
  }

  #finish(outcome: Outcome): void {
    this.#forgetLimit();
    this.#state = "over";
    this.#end(outcome);
  }
}

/** Those of the page itself come last. */
export class Queue {
  #waiting: Run[] = [];
  #isBusy = false;

  add(order: Order): Run {
    const run = new Run(order);
    this.#waiting.push(run);
    void this.#go();
    return run;
  }

  async #go(): Promise<void> {
    if (this.#isBusy) return;
    this.#isBusy = true;
    for (let run = this.#next(); run; run = this.#next()) await run.start();
    this.#isBusy = false;
  }

  #next(): Run | undefined {
    this.#waiting = this.#waiting.filter(({ isWaiting }) => isWaiting);
    const next = this.#waiting.find(({ by }) => by !== "page") ?? this.#waiting[0];
    this.#waiting = this.#waiting.filter((run) => run !== next);
    return next;
  }
}
