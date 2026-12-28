/**
 * Decides when a circuit runs while a slider moves. One simulation runs at a
 * time. Values that come meanwhile replace each other, and the last of them
 * runs next, so that every picture is newer than the one before and the last
 * value always arrives. A circuit that takes too long to follow the slider
 * runs when it is let go.
 */

import { Stopwatch } from "./stopwatch";

/** Milliseconds of a simulation up to which the waveforms follow a slider. */
export const PATIENCE = 300;

export interface Runner {
  /** Runs the circuit as it is now. A simulation that is under way is dropped. */
  start(): void;
  /** Whether the simulation that is under way, or the last one, has the circuit as it is now. */
  isCurrent(): boolean;
  /** Tells the user something, or no longer. */
  note(text: string): void;
}

export class Slides {
  readonly #runner: Runner;
  #isHeld = false;
  /** Whether a slider moved since somebody else ran the circuit. */
  #isActive = false;
  /** The simulation that is under way. */
  readonly #watch = new Stopwatch();
  /** What the last simulation took that a slider began. */
  #taken = 0;
  /** Drops a simulation that has an old value and takes too long, once the slider is let go. */
  #timer: ReturnType<typeof setTimeout> | null = null;

  constructor(runner: Runner) {
    this.#runner = runner;
  }

  /** Whether a slider is in the hand. */
  get isHeld(): boolean {
    return this.#isHeld;
  }

  /** Whether the runs that are under way or still to come are those of a slider. */
  get isBusy(): boolean {
    return this.#isHeld || this.#timer !== null || (this.#isActive && this.#watch.isRunning);
  }

  get #isSlow(): boolean {
    return this.#taken > PATIENCE;
  }

  moved(now: number): void {
    this.#isHeld = true;
    this.#isActive = true;
    if (this.#watch.isRunning) this.#taken = Math.max(this.#taken, this.#watch.taken(now));
    else if (!this.#isSlow) this.#run();
    this.#tell();
  }

  letGo(now: number): void {
    if (!this.#isHeld) return;
    this.#isHeld = false;
    if (this.#runner.isCurrent()) return;
    if (!this.#watch.isRunning) return this.#run();
    const left = this.#isSlow ? 0 : PATIENCE - this.#watch.taken(now);
    if (left <= 0) return this.#run();
    this.#timer = setTimeout(() => this.#run(), left);
  }

  /** A simulation began, whoever wanted it. */
  started(): void {
    this.#forgetTimer();
    this.#watch.start();
    this.#isActive = this.#isHeld;
  }

  /** The simulator is loaded, and the simulation begins. */
  began(now: number): void {
    this.#watch.begin(now);
  }

  #run(): void {
    this.#runner.start();
    this.#isActive = true;
  }

  /** The simulation came to its end. */
  ended(now: number): void {
    this.#forgetTimer();
    if (!this.#watch.isRunning) return;
    const taken = this.#watch.taken(now);
    this.#watch.stop();
    if (!this.#isActive) return;
    this.#taken = taken;
    this.#tell();
    const mayRun = !this.#isHeld || !this.#isSlow;
    if (mayRun && !this.#runner.isCurrent()) this.#run();
  }

  /** Another circuit is there, or somebody pressed Stop. */
  forget(): void {
    this.#forgetTimer();
    this.#isHeld = this.#isActive = false;
    this.#watch.stop();
    this.#taken = 0;
    this.#runner.note("");
  }

  #forgetTimer(): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
  }

  #tell(): void {
    this.#runner.note(this.#isSlow ? "This circuit takes longer to simulate, so it runs when you let the slider go." : "");
  }
}
