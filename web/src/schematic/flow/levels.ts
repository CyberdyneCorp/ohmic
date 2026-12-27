/** The voltages that 0 and 1 stand for, to colour the wires between digital parts. */

import { shapeOf } from "../model/block";
import { definitionOf } from "../model/catalogue";
import { isLogic } from "../model/logic";
import type { Circuit } from "../model/netlist";
import { parseNumber, valueOf } from "../model/values";

/** By the name of the node. Parts at one node have the same levels, or the simulator refuses them. */
export function levelsOf({ document, nodes }: Circuit): Map<string, readonly [low: number, high: number]> {
  const levels = new Map<string, readonly [number, number]>();
  for (const component of document.components) {
    if (!isLogic(component.kind)) continue;
    const { parameters } = definitionOf(component.kind);
    const read = (key: string, usual: number): number => {
      const parameter = parameters.find((one) => one.key === key);
      return (parameter && parseNumber(valueOf(component, parameter))) ?? usual;
    };
    const own = [read("vlow", 0), read("vhigh", 5)] as const;
    for (const { name } of shapeOf(component).pins) levels.set(nodes[component.id]?.[name] ?? "", own);
  }
  return levels;
}
