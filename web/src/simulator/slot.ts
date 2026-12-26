/** Keeps one worker available: started when needed, and again after its end. */

import type { FromWorker, ToWorker } from "./messages";

/** The part of `Worker` that is used here, so that tests can replace it. */
export interface WorkerLike {
  postMessage(message: ToWorker): void;
  terminate(): void;
  onmessage: ((message: MessageEvent<FromWorker>) => void) | null;
  onerror: ((error: ErrorEvent) => void) | null;
}

export type StartWorker = () => WorkerLike;

export class WorkerSlot {
  readonly #start: StartWorker;
  readonly #receive: (message: FromWorker) => void;
  #worker: WorkerLike | null = null;

  constructor(start: StartWorker, receive: (message: FromWorker) => void) {
    this.#start = start;
    this.#receive = receive;
  }

  send(message: ToWorker): void {
    this.#worker ??= this.#open();
    this.#worker.postMessage(message);
  }

  /** Ends the worker, whatever it does. The next message starts a new one. */
  end(): void {
    if (!this.#worker) return;
    this.#worker.onmessage = null;
    this.#worker.onerror = null;
    this.#worker.terminate();
    this.#worker = null;
  }

  #open(): WorkerLike {
    const worker = this.#start();
    worker.onmessage = ({ data }) => {
      if (data.type === "crashed") this.end();
      this.#receive(data);
    };
    worker.onerror = (error) => {
      // Without a message, the file of the worker could not be loaded.
      const message = error.message || "the simulator could not be loaded";
      this.end();
      this.#receive({ type: "crashed", message });
    };
    return worker;
  }
}
