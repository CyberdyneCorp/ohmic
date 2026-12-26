/**
 * A netlist, taken apart so that it can be drawn. These types repeat
 * `crates/ohmic-wasm/src/outline.rs`; `tests/wasm` checks that both agree.
 */

import type { NetlistDocument } from "./netlist";
import type { Diagnostic } from "./results";
import type { SchematicDocument } from "./schematic";

export interface NodeText {
  /** In lower case. */
  name: string;
  /** The port of the subcircuit or code model that it is connected to. */
  port: string | null;
}

/** An element as written. */
export interface ElementText {
  /** Its name as written. */
  name: string;
  /** The line where it starts. */
  line: number;
  /** The text around the nodes, one more than there are nodes. The first starts with the name. */
  pieces: string[];
  /** The nodes between the pieces, as the simulator connects them. */
  nodes: NodeText[];
  /** The name of its model in lower case. */
  model: string | null;
  /** The type of the model, such as `npn`. */
  kind: string | null;
  /** Comments in its lines, as written. */
  comments: string[];
}

export interface HiddenElement {
  /** In lower case. */
  name: string;
  /** The included file that has it, or `null` when it depends on an `.if`. */
  file: string | null;
}

/** With errors among the diagnostics everything else is empty. */
export interface NetlistOutline {
  diagnostics: Diagnostic[];
  title: string;
  elements: ElementText[];
  /** Elements that stay in the text. */
  hidden: HiddenElement[];
  /** All other lines but `.end` as written, comments included. */
  rest: string[];
}

export interface DrawingRequest {
  netlist: NetlistDocument;
  /** The drawing so far. What it has in common with the netlist stays where it is. */
  old: SchematicDocument;
}

/** What became of a netlist that should become a drawing. */
export type NetlistDrawing =
  | {
      document: SchematicDocument;
      /** Whether it is the old drawing with changes, and not a new one. */
      isChange: boolean;
      /** What is not in the drawing, or somewhere else than in the text. */
      notes: string[];
    }
  /** With an error in the netlist there is no drawing. */
  | { document: null; diagnostics: Diagnostic[] };

/** Gives `null` for a request that a newer one replaced. `src/drafting` implements this with a worker. */
export type DrawNetlist = (request: DrawingRequest) => Promise<NetlistDrawing | null>;
