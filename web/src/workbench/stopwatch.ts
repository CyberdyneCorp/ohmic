/** The time that a simulation takes, without that for loading the simulator before the first one. */
export class Stopwatch {
  #isRunning = false;
  #begin: number | null = null;

  /** Whether a simulation is under way, or waits for the simulator. */
  get isRunning(): boolean {
    return this.#isRunning;
  }

  /** Somebody asked for a simulation. */
  start(): void {
    this.#isRunning = true;
    this.#begin = null;
  }

  /** The simulator is there, and has begun. */
  begin(now: number): void {
    if (this.#isRunning) this.#begin = now;
  }

  /** Milliseconds so far. */
  taken(now: number): number {
    return this.#begin === null ? 0 : now - this.#begin;
  }

  stop(): void {
    this.#isRunning = false;
    this.#begin = null;
  }
}
