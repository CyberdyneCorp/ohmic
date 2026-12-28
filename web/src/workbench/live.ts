/** Decides whether a changed circuit is simulated again by itself. */

import { Stopwatch } from "./stopwatch";

/** Milliseconds. A circuit that takes longer waits for the Run button. */
export const SLOW = 2000;

export class Live {
  isOn = true;
  /** Only circuits that somebody ran are run again. */
  #hasRun = false;
  readonly #watch = new Stopwatch();
  #duration = 0;

  started(): void {
    this.#hasRun = true;
    this.#watch.start();
  }

  /** The simulator is loaded, and the simulation begins. */
  began(now: number): void {
    this.#watch.begin(now);
  }

  ended(now: number): void {
    if (this.#watch.isRunning) this.#duration = this.#watch.taken(now);
    this.#watch.stop();
  }

  /** Somebody stopped the simulation or opened another circuit. */
  halt(): void {
    this.#hasRun = false;
    this.#watch.stop();
  }

  isDue(now: number): boolean {
    return this.isOn && this.#hasRun && this.isQuick(now);
  }

  /** Whether another run takes so little time that nobody has to ask for it. */
  isQuick(now: number): boolean {
    const taken = this.#watch.isRunning ? this.#watch.taken(now) : this.#duration;
    return taken <= SLOW;
  }
}
