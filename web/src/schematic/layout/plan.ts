/** What a drawing has to show, before anything has a place. */

import type { ComponentKind } from "../../contracts";

/** A part and the node at each of its pins. */
export interface Part {
  kind: ComponentKind;
  name: string;
  values: Record<string, string>;
  /** Node names by pin. Ground is `0`. */
  nodes: Record<string, string>;
}

/** What a probe watches: a node, or the current into a pin. */
export type Probe = { node: string } | { part: Part; pin: string };

export interface Plan {
  title: string;
  /** In the order of the netlist. */
  parts: Part[];
  /** In the order in which they show their signals. */
  probes: Probe[];
  directives: string;
  /** For the user: what is not in the drawing, and where it is. */
  notes: string[];
}

export const GROUND = "0";
