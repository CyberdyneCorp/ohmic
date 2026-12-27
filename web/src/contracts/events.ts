/**
 * What the simulator sends while it runs. These types repeat
 * `crates/ohmic-wasm/src/event.rs`, where the fields are explained; the tests in
 * `tests/wasm` check that both agree. Parts of the page use `results.ts` instead.
 */

import type {
  Bus,
  CheckReport,
  Diagnostic,
  FourierResult,
  Measurement,
  Quantity,
  TerminalCurrents,
} from "./results";

export interface EventColumn {
  real: Float64Array;
  imaginary: Float64Array | null;
}

export interface EventVariable {
  name: string;
  quantity: Quantity;
  unit: string;
  requested: boolean;
}

export type SimulationEvent =
  | ({ type: "loaded" } & CheckReport)
  | {
      type: "point";
      index: number;
      label: string;
      values: [name: string, value: number][];
      diagnostics: Diagnostic[];
      error: string | null;
    }
  | { type: "progress"; point: number; analysis: number; fraction: number; fallback: string | null }
  | {
      type: "table";
      table: number;
      point: number;
      analysis: number;
      name: string;
      complex: boolean;
      hasScale: boolean;
      outerSweeps: number;
      variables: EventVariable[];
      buses: Bus[];
    }
  | { type: "openings"; table: number; nodes: { column: number; times: number[] }[] }
  | { type: "rows"; table: number; count: number; columns: EventColumn[] }
  | ({ type: "currents" } & TerminalCurrents)
  | { type: "table-end"; table: number; complete: boolean }
  | {
      type: "analysis-end";
      point: number;
      analysis: number;
      measurements: Measurement[];
      fourier: FourierResult[];
      diagnostics: Diagnostic[];
      /** What models in Verilog-A wrote, as with `$strobe`. */
      texts: string[];
      error: string | null;
    }
  | { type: "finished"; diagnostics: Diagnostic[] };
