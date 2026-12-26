/** Where the words of a probe stand. */

import type { SchematicComponent } from "../../contracts";
import { type Box, bodyOf, boxAround, toDrawing } from "../model/geometry";
import { boxOfWords, LINE, type Words } from "./labels";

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

/** The room of the round head of a current probe, away from the ring that lies on a pin. */
const headOf = (component: SchematicComponent): Box =>
  boxAround([toDrawing({ x: 0.8, y: -0.8 }, component), toDrawing({ x: 1.3, y: -1.3 }, component)]);

/** The room of a probe: its symbol, and its words with a value above them. */
export function boxesOfProbe(component: SchematicComponent, signal: string): Box[] {
  const symbol = component.kind === "current-probe" ? headOf(component) : bodyOf(component);
  const words = boxOfWords(probeWords(component, signal));
  return [symbol, { ...words, top: words.top - LINE }];
}
