/** From a netlist to a drawing of the same circuit. */

import type { NetlistDrawing, NetlistOutline, SchematicDocument } from "../../contracts";
import { readSchematic } from "../model/read";
import { changeDrawing } from "./change";
import { drawPlan, isFaithful } from "./layout";
import { withBuses } from "./digital";
import { planOf } from "./read";

type Drawn = Extract<NetlistDrawing, { isChange: boolean }>;

/**
 * `files` are those of the netlist: a module in one of them gives a part its pins.
 * `old` is the drawing so far. Its parts stay where they are if the circuits are much the same.
 * Throws an error that says why, if there can be no drawing.
 */
export function drawOutline(outline: NetlistOutline, old?: SchematicDocument, files: Record<string, string> = {}): Drawn {
  const plan = planOf(outline, files);
  const { notes } = plan;
  const like = old ? withBuses(plan, old) : plan;
  const changed = old ? changeDrawing(like, old) : null;
  if (changed && isFaithful(changed, like)) return { document: changed, isChange: true, notes };
  const document = drawPlan(plan);
  // Better none than one that shows another circuit, or that is gone when the page opens again.
  if (!isFaithful(document, plan)) throw new Error("some pins would be connected to the wrong nodes");
  readSchematic(document);
  return { document, isChange: false, notes };
}
