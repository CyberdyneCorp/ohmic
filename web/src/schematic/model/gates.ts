/**
 * Gates and a flip-flop. They become `N` elements, whose modules the editor writes
 * into a file of its own. The simulator puts bridges where they meet analog parts.
 */

import type { ComponentKind } from "../../contracts";
import { isExpression, parseNumber } from "./numbers";

/** The file with the modules of the gates. */
export const GATES_FILE = "gates.v";

const HEAD = `// Gates of the schematic editor. Delays are picoseconds.
\`timescale 1ps / 1ps
`;

const gate = (name: string, inputs: string, value: string): string => `
module ${name} #(parameter delay = 10000) (input ${inputs}, output y);
    assign #delay y = ${value};
endmodule
`;

export const GATES_TEXT = [
  HEAD,
  gate("inverter", "a", "~a"),
  gate("buffer", "a", "a"),
  gate("and2", "a, b", "a & b"),
  gate("or2", "a, b", "a | b"),
  gate("nand2", "a, b", "~(a & b)"),
  gate("nor2", "a, b", "~(a | b)"),
  gate("xor2", "a, b", "a ^ b"),
  `
module flipflop #(parameter delay = 10000, start = 0) (input d, clk, output reg q, output qn);
    assign qn = ~q;
    initial q = start;
    always @(posedge clk) q <= #delay d;
endmodule
`,
].join("");

const MODULES: Partial<Record<ComponentKind, string>> = {
  ...{ inverter: "inverter", buffer: "buffer", and: "and2", or: "or2" },
  ...{ nand: "nand2", nor: "nor2", xor: "xor2", flipflop: "flipflop" },
};

export const gateModule = (kind: ComponentKind): string | null => MODULES[kind] ?? null;

export const gateOf = (module: string): ComponentKind | null =>
  (Object.entries(MODULES).find(([, name]) => name === module)?.[0] as ComponentKind | undefined) ?? null;

const PICO = 1e-12;

/** Seconds as the whole picoseconds that the modules want. */
export function delayText(seconds: string): string {
  const value = parseNumber(seconds);
  if (value !== null) return String(Math.round(value / PICO));
  return isExpression(seconds) ? `{(${seconds.slice(1, -1)})*1e12}` : seconds;
}
