import type { Example } from "./draw";
import { OPAMP_EXAMPLES } from "./opamps";
import { PASSIVE_EXAMPLES } from "./passive";
import { TRANSISTOR_EXAMPLES } from "./transistors";

export type { Example } from "./draw";

/** Drawings to start from. Together they use every kind of component. */
export const SCHEMATIC_EXAMPLES: readonly Example[] = [
  ...PASSIVE_EXAMPLES,
  ...TRANSISTOR_EXAMPLES,
  ...OPAMP_EXAMPLES,
];
