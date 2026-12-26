/** Decides whether a changed circuit is simulated again by itself. */

/** Milliseconds. A circuit that takes longer waits for the Run button. */
export const SLOW = 2000;

export class Live {
  isOn = true;
  /** Only circuits that somebody ran are run again. */
  #hasRun = false;
  #start: number | null = null;
  #duration = 0;

  started(now: number): void {
    this.#hasRun = true;
    this.#start = now;
  }

  ended(now: number): void {
    if (this.#start !== null) this.#duration = now - this.#start;
    this.#start = null;
  }

  /** Somebody stopped the simulation or opened another circuit. */
  halt(): void {
    this.#hasRun = false;
    this.#start = null;
  }

  isDue(now: number): boolean {
    return this.isOn && this.#hasRun && this.isQuick(now);
  }

  /** Whether another run takes so little time that nobody has to ask for it. */
  isQuick(now: number): boolean {
    const taken = this.#start === null ? this.#duration : now - this.#start;
    return taken <= SLOW;
  }
}
