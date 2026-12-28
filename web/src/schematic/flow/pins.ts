/** Which terminals of the netlist belong to each pin of the drawing. */

import type { SchematicComponent } from "../../contracts";
import { placesOf } from "../model/block";
import { lowerName } from "../model/case";
import { definitionOf } from "../model/catalogue";
import { windingsOf } from "../model/elements";
import { isLogic } from "../model/logic";
import { elementName } from "../model/names";

/** A terminal of an element, as in `TerminalCurrents`. */
export type Terminal = readonly [element: string, index: number];

/** The current into the pin is the sum of the currents into these. */
export function terminalsOf(component: SchematicComponent, pin: string): Terminal[] {
  const name = lowerName(elementName(component));
  const index = definitionOf(component.kind).pins.findIndex((one) => one.name === pin);
  // The simulator does not tell what flows in digital parts.
  if (isLogic(component.kind)) return [];
  switch (component.kind) {
    case "ground":
    case "label":
    case "voltage-probe":
    case "current-probe":
      return [];
    // The rest is what `model/elements.ts` writes.
    case "potentiometer":
      if (pin === "wiper") return [[`${name}a`, 1], [`${name}b`, 0]];
      return pin === "a" ? [[`${name}a`, 0]] : [[`${name}b`, 1]];
    case "transformer":
      return [[lowerName(windingsOf(component)[index < 2 ? 0 : 1]), index % 2]];
    case "nmos":
    case "pmos":
      // The body is connected to the source.
      return pin === "s" ? [[name, 2], [name, 3]] : [[name, index]];
    case "switch":
      // The control pins only measure a voltage.
      return index < 2 ? [[name, index]] : [];
    case "block":
      return placesOf(component, pin).map((place) => [name, place]);
    default:
      return [[name, index]];
  }
}
