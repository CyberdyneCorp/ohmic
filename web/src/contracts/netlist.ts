/** The text that the editor edits and the simulator runs. */

export interface NetlistDocument {
  /** As in SPICE, the first line is the title. Lines end with `\n`. */
  text: string;
  /** Texts that `.include` and `.lib` can name, by relative path. */
  files: Readonly<Record<string, string>>;
}

export const EMPTY_NETLIST: NetlistDocument = { text: "", files: {} };
