/** Keeps one worker available: started when needed, and again after its end. */

import { PAUSES } from "../retry";
import type { FromWorker, ToWorker } from "./messages";

/** The part of `Worker` that is used here, so that tests can replace it. */
export interface WorkerLike {
  postMessage(message: ToWorker): void;
  terminate(): void;
  onmessage: ((message: MessageEvent<FromWorker>) => void) | null;
  onerror: ((error: ErrorEvent) => void) | null;
}

export type StartWorker = () => WorkerLike;

/** A message on its way to a worker that may still load. */
interface Waiting {
  message: ToWorker;
  onBegin: (() => void) | undefined;
}

export class WorkerSlot {
  readonly #start: StartWorker;
  readonly #receive: (message: FromWorker) => void;
  #worker: WorkerLike | null = null;
  /** Whether the worker has loaded the simulator. */
  #isReady = false;
  #waiting: Waiting | null = null;
  /** The attempts to load that failed since somebody asked. */
  #failures = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;

  constructor(start: StartWorker, receive: (message: FromWorker) => void) {
    this.#start = start;
    this.#receive = receive;
  }

  /** `onBegin` is called when the worker has the message, which is after it has loaded. */
  send(message: ToWorker, onBegin?: () => void): void {
    this.#waiting = { message, onBegin };
    if (this.#isReady) return this.#pass();
    if (this.#worker || this.#timer) return;
    this.#failures = 0;
    this.#open();
  }

  /**
   * Ends what the worker does; the next message starts a new one. A worker that is
   * still loading goes on with that, since it does nothing else yet.
   */
  end(): void {
    this.#waiting = null;
    if (this.#isReady) this.close();
  }

  /** Ends the worker, whatever it does. */
  close(): void {
    this.#waiting = null;
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    this.#drop();
  }

  #drop(): void {
    this.#isReady = false;
    if (!this.#worker) return;
    this.#worker.onmessage = null;
    this.#worker.onerror = null;
    this.#worker.terminate();
    this.#worker = null;
  }

  #pass(): void {
    const waiting = this.#waiting;
    this.#waiting = null;
    if (!waiting) return;
    this.#worker?.postMessage(waiting.message);
    waiting.onBegin?.();
  }

  #open(): void {
    const worker = this.#start();
    this.#worker = worker;
    worker.onmessage = ({ data }) => {
      if (data.type === "ready") {
        this.#isReady = true;
        return this.#pass();
      }
      if (data.type === "unloaded") return this.#failed(data.message);
      if (data.type === "crashed") this.#drop();
      this.#receive(data);
    };
    worker.onerror = ({ message }) => {
      // Before it is ready, the file of the worker could not be loaded.
      if (!this.#isReady) return this.#failed(message || "no answer from the server");
      this.#drop();
      this.#receive({ type: "crashed", message: message || "unknown error" });
    };
  }

  /** Tries to load again after a while, as long as somebody waits for it. */
  #failed(message: string): void {
    this.#drop();
    if (!this.#waiting) return;
    const pause = PAUSES[this.#failures++];
    if (pause === undefined) {
      this.#waiting = null;
      return this.#receive({ type: "unloaded", message });
    }
    this.#timer = setTimeout(() => {
      this.#timer = null;
      if (this.#waiting) this.#open();
    }, pause);
  }
}
