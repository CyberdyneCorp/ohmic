/** Asking for simulations. `src/simulator` implements this with workers. */

import type { NetlistDocument } from "./netlist";
import type { AnalysisName, CheckReport, SimulationResult } from "./results";

export interface SimulationRequest {
  netlist: NetlistDocument;
  /** Values for top-level `.param` names, which they replace. */
  parameters?: Record<string, number>;
  /** Run only these. Everything that the netlist asks for when absent. */
  analyses?: AnalysisName[];
  limits?: Partial<SimulationLimits>;
  /** Whether to give the currents into terminals as well. This takes some time and memory. */
  currents?: boolean;
}

/** Beyond these, the simulator reports an error. */
export interface SimulationLimits {
  /** Elements after subcircuits are expanded. */
  elements: number;
  /** Node voltages and branch currents. */
  unknowns: number;
  /** Points of `.step` and `sweep`. */
  sweepPoints: number;
  /** Points of one `.dc`, `.ac` or similar analysis. */
  analysisPoints: number;
  /** Numbers in all results together, at 8 bytes each. */
  values: number;
}

export interface Simulator {
  /**
   * Compiles without running, beside a running simulation. Only the newest
   * check matters: older ones that did not start yet give `null`.
   */
  check(request: SimulationRequest): Promise<CheckReport | null>;
  /**
   * Runs a netlist, and stops the simulation before it. `onUpdate` gets the
   * results so far a few times a second, and the final result. The promise
   * gives the final result and never fails: see its `status`. `onBegin` is
   * called when the simulation begins, which is after the simulator is loaded.
   */
  run(
    request: SimulationRequest,
    onUpdate?: (result: SimulationResult) => void,
    onBegin?: () => void,
  ): Promise<SimulationResult>;
  /** Ends the running simulation at once and keeps its results so far. */
  stop(): void;
  /** Ends the workers. Nothing else can be asked for afterwards. */
  dispose(): void;
}
