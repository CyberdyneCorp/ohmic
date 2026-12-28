/**
 * How the parts of the page are mounted. A part is a function that fills an
 * element and returns a handle. It touches nothing outside its element, gets
 * what it needs through methods, and tells what happened through events. No
 * part imports another one: `src/workbench` connects them.
 */

import type { NetlistDocument } from "./netlist";
import type { CheckReport, Diagnostic, OperatingValue, Place, SimulationResult } from "./results";
import type { DrawNetlist } from "./outline";
import type { GeneratedNetlist, SchematicDocument, SchematicProblem } from "./schematic";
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
  /** Asked for with the keyboard. */
  run: undefined;
}

export interface EditorHandle extends PartHandle<EditorEvents> {
  getDocument(): NetlistDocument;
  setDocument(document: NetlistDocument): void;
  /** Marks the messages of a check of the current text, and offers its signals. */
  setReport(report: CheckReport): void;
  /** Marks messages from a simulation as well. */
  setDiagnostics(diagnostics: Diagnostic[]): void;
  /** Tells that the current text runs from now on, or that it ended. */
  setRunning(running: boolean): void;
  /** Selects and shows a place. */
  reveal(place: Place): void;
  focus(): void;
}

// The schematic editor: src/schematic

export interface SchematicOptions {
  document: SchematicDocument;
  /** A place for the sliders of the drawing, which stay visible while the drawing is not. */
  sliders?: HTMLElement;
}

export interface SchematicEvents {
  /** The user changed the drawing. Not sent for `setDocument`. */
  change: {
    document: SchematicDocument;
    netlist: GeneratedNetlist;
    /** Whether another drawing was opened, and not this one edited. */
    isOther: boolean;
    /** Whether a slider is moving, and more changes will follow at once. */
    isSliding: boolean;
  };
  /** A slider was let go. The last change before it has the value. */
  slid: undefined;
  /** The user pointed the probe at a node or a component: `v(n1)`, `i(v1)`. */
  probe: { signal: string };
  run: undefined;
  /** The user wants to see currents, or no longer. */
  currents: { wanted: boolean };
  /** The time of the simulation that the drawing shows, in every frame; `null` when it shows none. */
  time: { time: number | null };
}

export interface SchematicHandle extends PartHandle<SchematicEvents> {
  getDocument(): SchematicDocument;
  setDocument(document: SchematicDocument): void;
  /**
   * Changes the drawing in one step, which the user can undo. The change is
   * told like one of the user. `isOther` shows all of it, as for a new drawing.
   */
  edit(document: SchematicDocument, options?: { isOther?: boolean }): void;
  getNetlist(): GeneratedNetlist;
  /** Shows voltages and currents in the drawing; an empty list hides them. */
  setOperatingPoint(values: OperatingValue[]): void;
  /**
   * Moves charges along the wires, from the currents of a result of the drawing
   * as it is now. `null` ends that, and `reason` tells the user why.
   */
  showCurrents(result: SimulationResult | null, reason?: string): void;
  /** Whether requests should ask for currents. */
  wantsCurrents(): boolean;
  /** Marks what the simulator says about components, until the next change. */
  setProblems(problems: SchematicProblem[]): void;
  /** Selects and shows a component. */
  reveal(component: string): void;
  /** The values that have a slider, such as `R1 4.7k, C1 100n`; empty without sliders. */
  describe(): string;
  /** Tells the user something about the sliders; an empty text ends that. */
  noteSliders(text: string): void;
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
   * the screen, and a new run keeps those that still make sense. Nothing
   * (`null`) forgets the settings as well, for another circuit. `name` tells the result from
   * others when its curves are kept to compare them.
   */
  setResult(result: SimulationResult | null, name?: string): void;
  /** Adds a signal to the screen, if the result has it. */
  showSignal(name: string): void;
  /**
   * Whether scales that follow the signals stay as they are from now on, and only grow
   * where a signal would leave the screen, so that results of a moving slider can be compared by eye.
   */
  holdScales(isHeld: boolean): void;
  /** Marks a time of the simulation where the axis shows time; `null` takes the mark away. */
  showTime(time: number | null): void;
}

// The page around them: src/site

/** Places for the parts of the workbench, for a page that arranges them itself. */
export interface WorkbenchPanes {
  schematic: HTMLElement;
  netlist: HTMLElement;
  scope: HTMLElement;
  readings: HTMLElement;
  /** Always visible, whatever else is. It is empty without sliders. */
  sliders: HTMLElement;
  /** Brings a place into view, such as the netlist when a message points to it. */
  show(name: "schematic" | "netlist" | "scope" | "readings"): void;
}

export interface WorkbenchOptions {
  simulator: Simulator;
  drawNetlist: DrawNetlist;
  mountEditor: Mount<EditorOptions, EditorHandle>;
  mountSchematic: Mount<SchematicOptions, SchematicHandle>;
  mountScope: Mount<ScopeOptions, ScopeHandle>;
  panes: WorkbenchPanes;
}

/**
 * A circuit to start from: a drawing that gives the text, with the files that
 * it includes, or a text. A text that began as a drawing keeps it beside it.
 */
export type Circuit =
  | {
      kind: "netlist";
      netlist: NetlistDocument;
      schematic?: SchematicDocument;
      /** Whether somebody typed it here, so that it is not replaced without asking. */
      isEdited?: boolean;
    }
  | { kind: "schematic"; schematic: SchematicDocument; files?: Record<string, string> };

/** What the bench does, for a lamp beside the Run button. */
export interface BenchStatus {
  /** `changed`: the results on the screen belong to an older circuit. */
  state: "ready" | "running" | "done" | "changed" | "error";
  text: string;
  /** The simulation began by itself after a change, and nobody asked for it yet. */
  isByItself?: boolean;
}

export interface RunOptions {
  /** Milliseconds after which the simulation is stopped. */
  atMost?: number;
}

export interface WorkbenchEvents {
  /** The circuit changed, for links and storage. */
  change: Circuit;
  /** Somebody asked for a run, with a button or a key. */
  run: null;
  /** The final result of a simulation. */
  result: SimulationResult;
  status: BenchStatus;
}

export interface WorkbenchHandle extends PartHandle<WorkbenchEvents> {
  getCircuit(): Circuit;
  /** The text that runs, also when a drawing gave it. */
  getNetlist(): NetlistDocument;
  /** Whether the netlist has changes by hand that opening another circuit would replace. */
  hasEdits(): boolean;
  /** Replaces the circuit, and runs it if asked to. */
  open(circuit: Circuit, options?: { run?: boolean } & RunOptions): void;
  run(options?: RunOptions): void;
  stop(): void;
  /** Whether a circuit that has run is simulated again after every change. */
  setLive(isLive: boolean): void;
}

export interface SiteOptions {
  /** For the examples of the page. */
  simulator: Simulator;
  /** Loads the bench and puts it into the panes. The page asks for it only once it is needed. */
  mountWorkbench: (panes: WorkbenchPanes) => Promise<WorkbenchHandle>;
}

/** The element already has the text of the page, from `src/site/page`. */
export type SiteHandle = PartHandle<Record<string, never>>;
