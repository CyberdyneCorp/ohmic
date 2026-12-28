/** A circuit that a lesson shows as a picture. */

import type { SchematicDocument } from "../../contracts";
import type { Box } from "../../schematic/model/geometry";

/** A part without a symbol of its own: a box with its name, between places where wires end. */
export interface Block {
  name: string;
  text: string;
  box: Box;
  /** In the order of the netlist, with the words beside each inside the box. */
  pins: [x: number, y: number, label?: string][];
}

export interface Drawing {
  /** The name of the file, without `.svg`. */
  file: string;
  document: SchematicDocument;
  blocks: Block[];
  /** What stands below the name of a part in place of its value. */
  captions: Record<string, string>;
}
