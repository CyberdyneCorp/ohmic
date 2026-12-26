/** Where the words of a probe stand. */

import type { SchematicComponent } from "../../contracts";
import { toDrawing } from "../model/geometry";
import type { Words } from "./labels";

/** What a probe measures, beside its head. */
export function probeWords(component: SchematicComponent, signal: string): Words {
  const isVoltage = component.kind === "voltage-probe";
  const head = toDrawing(isVoltage ? { x: 1.9, y: -1.9 } : { x: 1.4, y: -1.1 }, component);
  const isRight = head.x > component.at.x;
  return {
    text: signal,
    x: head.x + (isRight ? 0.2 : -0.2),
    y: head.y,
    anchor: isRight ? "start" : "end",
    strong: false,
  };
}
