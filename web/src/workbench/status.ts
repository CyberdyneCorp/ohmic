/** What the lamp beside the Run button says once a simulation has ended. */

import type { BenchStatus, SimulationResult } from "../contracts";

export function statusOf({ status }: SimulationResult, milliseconds: number): BenchStatus {
  switch (status) {
    case "running":
      return { state: "running", text: "Running" };
    case "done":
      return { state: "done", text: `Finished in ${duration(milliseconds)}` };
    case "stopped":
      return { state: "ready", text: "Stopped" };
    case "invalid":
      return { state: "error", text: "The netlist cannot run" };
    case "failed":
      return { state: "error", text: "An analysis failed" };
    case "crashed":
      return { state: "error", text: "The simulator failed and was started again" };
    case "unloaded":
      return { state: "error", text: "The simulator was not downloaded" };
  }
}

const duration = (milliseconds: number): string =>
  milliseconds < 1000 ? `${Math.max(1, Math.round(milliseconds))} ms` : `${(milliseconds / 1000).toFixed(1)} s`;
