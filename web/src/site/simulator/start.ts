import type { SchematicComponent, SchematicDocument } from "../../contracts";

type Part = Pick<SchematicComponent, "kind" | "name" | "at" | "values" | "rotation">;

const parts: Part[] = [
  { kind: "voltage-source", name: "V1", at: { x: 0, y: 0 }, rotation: 90, values: { value: "pulse(0 1 0 1u 1u 2m 4m)" } },
  { kind: "label", name: "in", at: { x: 0, y: 0 }, rotation: 0, values: {} },
  { kind: "resistor", name: "R1", at: { x: 0, y: 0 }, rotation: 0, values: { value: "1000" } },
  { kind: "label", name: "out", at: { x: 4, y: 0 }, rotation: 0, values: {} },
  { kind: "capacitor", name: "C1", at: { x: 4, y: 0 }, rotation: 90, values: { value: "0.5u" } },
  { kind: "ground", name: "0", at: { x: 0, y: 4 }, rotation: 0, values: {} },
  { kind: "ground", name: "0", at: { x: 4, y: 4 }, rotation: 0, values: {} },
];

/** A low-pass filter that is charged and discharged. */
export const rcCircuit: SchematicDocument = {
  version: 1,
  title: "RC low-pass filter",
  components: parts.map((part, index) => ({ ...part, id: `c${index}`, mirrored: false })),
  wires: [],
  directives: ".op\n.tran 10u 8m\n.print tran v(in) v(out)\n.meas tran peak max v(out)",
};
