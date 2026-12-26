/** Drawings for tests, and what is connected in them. */

import type { SchematicDocument } from "../../contracts";
import { draw, type part } from "../examples/draw";
import { findNets } from "./connectivity";

export const drawing = (
  parts: ReturnType<typeof part>[],
  lines: number[][] = [],
  directives: string[] = [],
): SchematicDocument => draw("test", "Test", "", directives, parts, lines).document;

/** The pins of every net, such as `R1.a R2.b`, in a fixed order. */
export function netsOf(document: SchematicDocument): string[] {
  const names = new Map(document.components.map(({ id, kind, name }) => [id, name || kind]));
  return findNets(document)
    .map(({ pins }) =>
      pins
        .map(({ component, pin }) => `${names.get(component.id)}.${pin}`)
        .sort()
        .join(" "),
    )
    .sort();
}
