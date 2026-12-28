/** What the page and its simulation workers say to each other. */

import type { CheckReport, SimulationEvent, SimulationLimits } from "../contracts";

/** The request of `crates/ohmic-wasm/src/compile.rs`. */
export interface WasmRequest {
  netlist: string;
  files: Readonly<Record<string, string>>;
  parameters: Record<string, number>;
  analyses: string[];
  limits: Partial<SimulationLimits>;
  currents: boolean;
}

export type ToWorker =
  | { type: "check"; id: number; request: WasmRequest }
  | { type: "simulate"; id: number; request: WasmRequest };

export type FromWorker =
  /** The simulator is loaded, and everything after this is its own time. */
  | { type: "ready" }
  /** The simulator could not be loaded. */
  | { type: "unloaded"; message: string }
  | { type: "report"; id: number; report: CheckReport }
  | { type: "event"; id: number; event: SimulationEvent }
  | { type: "done"; id: number }
  /** The worker cannot be used any more. */
  | { type: "crashed"; message: string };
