/** Makes drawings of netlists, in a worker that lives only for one of them. */

import type { DrawingRequest, DrawNetlist, NetlistDrawing } from "../contracts";

/** Milliseconds after which a drawing is given up. */
const TIMEOUT = 30_000;

/** The part of `Worker` that is used here, so that tests can replace it. */
export interface DraftWorker {
  postMessage(request: DrawingRequest): void;
  terminate(): void;
  onmessage: ((message: MessageEvent<NetlistDrawing>) => void) | null;
  onerror: ((error: ErrorEvent) => void) | null;
  onmessageerror: ((message: MessageEvent) => void) | null;
}

const startWorker = (): DraftWorker =>
  new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });

const failed = (message: string): NetlistDrawing => ({
  document: null,
  diagnostics: [{ severity: "error", code: "E1190", message, hint: null, place: null }],
});

export function createDraftsman(start: () => DraftWorker = startWorker): DrawNetlist {
  /** Ends the drawing that is under way without a result. */
  let giveUp = () => {};
  return (request) => {
    giveUp();
    return new Promise((resolve) => {
      const worker = start();
      const end = (drawing: NetlistDrawing | null) => {
        clearTimeout(timer);
        worker.terminate();
        giveUp = () => {};
        resolve(drawing);
      };
      const timer = setTimeout(() => end(failed("drawing the netlist takes too long")), TIMEOUT);
      giveUp = () => end(null);
      worker.onmessage = ({ data }) => end(data);
      worker.onerror = (error) => {
        error.preventDefault();
        end(failed(`the netlist could not be drawn: ${error.message || "the program ended"}`));
      };
      worker.onmessageerror = () => end(failed("the netlist could not be drawn"));
      worker.postMessage(request);
    });
  };
}
