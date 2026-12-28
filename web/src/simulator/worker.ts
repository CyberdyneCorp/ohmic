/** Runs the simulator, so that the page stays responsive. */

import type { SimulationEvent } from "../contracts";
import start, { check, simulate } from "../wasm/ohmic_wasm.js";
import type { FromWorker, ToWorker } from "./messages";

interface WorkerScope {
  postMessage(message: FromWorker, transfer?: Transferable[]): void;
  onmessage: ((message: MessageEvent<ToWorker>) => void) | null;
}

const scope = globalThis as unknown as WorkerScope;
const textOf = (error: unknown): string => (error instanceof Error ? error.message : String(error));

start().then(
  () => scope.postMessage({ type: "ready" }),
  (error: unknown) => scope.postMessage({ type: "unloaded", message: textOf(error) }),
);

/** The memory of columns moves to the page instead of being copied. */
function buffers(event: SimulationEvent): Transferable[] {
  if (event.type === "currents") return [event.times.buffer, event.values.buffer];
  if (event.type !== "rows") return [];
  return event.columns.flatMap(({ real, imaginary }) =>
    imaginary ? [real.buffer, imaginary.buffer] : [real.buffer],
  );
}

function answer(message: ToWorker): void {
  const { id, request } = message;
  if (message.type === "check") {
    scope.postMessage({ type: "report", id, report: check(request) });
    return;
  }
  simulate(request, (event: SimulationEvent) => {
    scope.postMessage({ type: "event", id, event }, buffers(event));
  });
  scope.postMessage({ type: "done", id });
}

/** Messages come only after `ready`. */
scope.onmessage = ({ data }) => {
  try {
    answer(data);
  } catch (error) {
    // After a panic the memory of the simulator cannot be trusted any more.
    scope.postMessage({ type: "crashed", message: textOf(error) });
  }
};
