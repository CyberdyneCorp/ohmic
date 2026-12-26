/** From a netlist to a drawing of the same circuit. */

import type { NetlistDrawing, NetlistOutline, SchematicDocument } from "../../contracts";
import { readSchematic } from "../model/read";
import { changeDrawing } from "./change";
import { drawPlan, isFaithful } from "./layout";
import { planOf } from "./read";

type Drawn = Extract<NetlistDrawing, { isChange: boolean }>;

/**
 * `old` is the drawing so far. Its parts stay where they are if the circuits are much the same.
 * Throws an error that says why, if there can be no drawing.
 */
export function drawOutline(outline: NetlistOutline, old?: SchematicDocument): Drawn {
  const plan = planOf(outline);
  const { notes } = plan;
  const changed = old ? changeDrawing(plan, old) : null;
  if (changed && isFaithful(changed, plan)) return { document: changed, isChange: true, notes };
  const document = drawPlan(plan);
  // Better none than one that shows another circuit, or that is gone when the page opens again.
  if (!isFaithful(document, plan)) throw new Error("some pins would be connected to the wrong nodes");
  readSchematic(document);
  return { document, isChange: false, notes };
}
