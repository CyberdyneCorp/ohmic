/**
 * Turns a schematic into a netlist. This is a stub that knows two-pin parts and
 * ground whose pins touch at the same point; the real one follows the wires.
 */

import type { ComponentKind, GeneratedNetlist, GridPoint, SchematicDocument } from "../contracts";

/** Where the second pin is. The first one is at the place of the component. */
const LENGTH = 4;
const TWO_PINS: ComponentKind[] = ["resistor", "capacitor", "inductor", "voltage-source"];

export function generateNetlist(document: SchematicDocument): GeneratedNetlist {
  const names = new Map<string, string>();
  const key = ({ x, y }: GridPoint) => `${x},${y}`;
  for (const { kind, name, at } of document.components) {
    if (kind === "ground") names.set(key(at), "0");
    if (kind === "label") names.set(key(at), name);
  }
  const node = (point: GridPoint) => {
    const known = names.get(key(point)) ?? `n${names.size + 1}`;
    names.set(key(point), known);
    return known;
  };
  const result: GeneratedNetlist = { text: "", nodes: {}, problems: [] };
  const lines = [document.title];
  for (const { id, kind, name, at, rotation, values } of document.components) {
    if (kind === "ground" || kind === "label") continue;
    if (!TWO_PINS.includes(kind)) {
      const message = `${name}: this component is not finished yet`;
      result.problems.push({ severity: "error", message, component: id });
      continue;
    }
    const turned = rotation === 90 || rotation === 270;
    const end = { x: at.x + (turned ? 0 : LENGTH), y: at.y + (turned ? LENGTH : 0) };
    const [a, b] = [node(at), node(end)];
    result.nodes[id] = { a, b };
    lines.push(`${name} ${a} ${b} ${values["value"] ?? ""}`.trimEnd());
  }
  result.text = [...lines, "", document.directives, ".end", ""].join("\n");
  return result;
}
