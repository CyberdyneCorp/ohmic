/** Which nets need a label, so that the netlist of the drawing has the same names. */

import type { SchematicComponent } from "../../contracts";
import { shapeOf } from "../model/block";
import type { Net } from "../model/connectivity";
import { nameNets } from "../model/names";
import { GROUND, type Part } from "./plan";

export const componentOf = (part: Part, id: string): SchematicComponent => ({
  ...{ id, kind: part.kind, name: part.name, values: part.values },
  ...{ at: { x: 0, y: 0 }, rotation: 0, mirrored: false },
});

const labelFor = (name: string): SchematicComponent => ({
  ...{ id: "", kind: "label", name, values: {} },
  ...{ at: { x: 0, y: 0 }, rotation: 0, mirrored: false },
});

/** `given` are nodes that get labels in any case. */
export function namesToLabel(parts: Part[], given: Iterable<string>): Set<string> {
  const labelled = new Set([GROUND, ...given]);
  const nets = new Map<string, Net>();
  for (const part of parts) {
    const component = componentOf(part, "");
    for (const { name: pin, width = 1 } of shapeOf(component).pins) {
      const node = part.nodes[pin] ?? "";
      const net = nets.get(node) ?? { pins: [], wires: [] };
      net.pins.push({ component, pin, at: component.at, width });
      nets.set(node, net);
    }
  }
  // A label can take the name that another net had, so this goes on until nothing changes.
  for (;;) {
    const withLabels = [...nets].map(([node, { pins }]): [string, Net] => {
      const label = { component: labelFor(node), pin: "at", at: { x: 0, y: 0 }, width: 1 };
      return [node, { pins: labelled.has(node) ? [...pins, label] : [...pins], wires: [] }];
    });
    const names = nameNets(withLabels.map(([, net]) => net));
    const wrong = withLabels.filter(([node, net]) => names.get(net) !== node && !labelled.has(node));
    if (wrong.length === 0) return labelled;
    for (const [node] of wrong) labelled.add(node);
  }
}
