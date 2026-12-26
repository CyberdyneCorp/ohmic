/**
 * How the parts of the page are mounted. A part is a function that fills an
 * element and returns a handle. It touches nothing outside its element, gets
 * what it needs through methods, and tells what happened through events. No
 * part imports another one: `src/workbench` connects them.
 */

import type { NetlistDocument } from "./netlist";
import type { CheckReport, Diagnostic, OperatingValue, Place, SimulationResult } from "./results";
import type { GeneratedNetlist, SchematicDocument } from "./schematic";
import type { Simulator } from "./simulator";

/** The events of a part, by name, with what they carry. */
export interface PartHandle<Events> {
  /** Calls `listener` from now on. The result ends that. */
  on<Name extends keyof Events>(
    name: Name,
    listener: (event: Events[Name]) => void,
  ): () => void;
  /** Empties the element and frees everything. */
  destroy(): void;
}

export type Mount<Options, Handle> = (element: HTMLElement, options: Options) => Handle;

// The netlist editor: src/editor

export interface EditorOptions {
  document: NetlistDocument;
}

export interface EditorEvents {
  /** The user changed the text or a file. Not sent for `setDocument`. */
  change: NetlistDocument;
  run: undefined;
  stop: undefined;
}

export interface EditorHandle extends PartHandle<EditorEvents> {
  getDocument(): NetlistDocument;
  setDocument(document: NetlistDocument): void;
  /** Marks the messages of a check of the current text, and offers its signals. */
  setReport(report: CheckReport): void;
  /** Marks messages from a simulation as well. */
  setDiagnostics(diagnostics: Diagnostic[]): void;
  setRunning(running: boolean): void;
  /** Selects and shows a place. */
  reveal(place: Place): void;
  focus(): void;
}

// The schematic editor: src/schematic

export interface SchematicOptions {
  document: SchematicDocument;
}

export interface SchematicEvents {
  /** The user changed the drawing. Not sent for `setDocument`. */
  change: { document: SchematicDocument; netlist: GeneratedNetlist };
  /** The user pointed the probe at a node or a component: `v(n1)`, `i(v1)`. */
  probe: { signal: string };
  run: undefined;
}

export interface SchematicHandle extends PartHandle<SchematicEvents> {
  getDocument(): SchematicDocument;
  setDocument(document: SchematicDocument): void;
  getNetlist(): GeneratedNetlist;
  /** Shows voltages and currents in the drawing; an empty list hides them. */
  setOperatingPoint(values: OperatingValue[]): void;
}

// The oscilloscope: src/scope

export type ScopeOptions = Record<string, never>;

export interface ScopeEvents {
  /** The signals on the screen changed, such as `v(out)`. */
  signals: { shown: string[] };
}

export interface ScopeHandle extends PartHandle<ScopeEvents> {
  /**
   * Shows a result, or nothing. Updates of the same `run` keep the settings of
   * the screen, and a new run keeps those that still make sense.
   */
  setResult(result: SimulationResult | null): void;
  /** Adds a signal to the screen, if the result has it. */
  showSignal(name: string): void;
}

// The page around them: src/site

export interface WorkbenchOptions {
  simulator: Simulator;
  mountEditor: Mount<EditorOptions, EditorHandle>;
  mountSchematic: Mount<SchematicOptions, SchematicHandle>;
  mountScope: Mount<ScopeOptions, ScopeHandle>;
}

/** A circuit to start from: a text, or a drawing that gives the text. */
export type Circuit =
  | { kind: "netlist"; netlist: NetlistDocument }
  | { kind: "schematic"; schematic: SchematicDocument };

export interface WorkbenchEvents {
  /** The circuit changed, for links and storage. */
  change: Circuit;
  result: SimulationResult;
}

export interface WorkbenchHandle extends PartHandle<WorkbenchEvents> {
  getCircuit(): Circuit;
  /** Replaces the circuit, and runs it if asked to. */
  open(circuit: Circuit, options?: { run?: boolean }): void;
  run(): void;
  stop(): void;
}

export interface SiteOptions {
  /** Mounts the bench. The site chooses where and with which circuit. */
  mountWorkbench: (element: HTMLElement) => WorkbenchHandle;
}

export type SiteHandle = PartHandle<Record<string, never>>;
