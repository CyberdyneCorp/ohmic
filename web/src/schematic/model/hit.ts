/** What is at a place that somebody points at. */

import type { GridPoint, SchematicDocument, SchematicWire } from "../../contracts";
import { isElement } from "./catalogue";
import { bodyOf, boxAround, contains, keyOf, type PlacedPin, pinsOf } from "./geometry";

export type Hit =
  | { kind: "pin"; at: GridPoint }
  | { kind: "component"; id: string }
  | { kind: "wire"; id: string }
  | null;

const distance = (a: GridPoint, b: GridPoint): number => Math.hypot(a.x - b.x, a.y - b.y);

function nearest<Item>(items: Item[], far: (item: Item) => number, limit: number): Item | null {
  let best: Item | null = null;
  let least = limit;
  for (const item of items) {
    const length = far(item);
    if (length > least) continue;
    least = length;
    best = item;
  }
  return best;
}

function toWire({ from, to }: SchematicWire, point: GridPoint): number {
  const { left, right, top, bottom } = boxAround([from, to]);
  const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), high);
  return distance(point, { x: clamp(point.x, left, right), y: clamp(point.y, top, bottom) });
}

/** `reach` is how far a pointer may miss, in grid steps. */
export function hitTest(document: SchematicDocument, point: GridPoint, reach: number): Hit {
  const { components, wires } = document;
  // Labels and probes lie on top of pins, and moving them is what one wants.
  const marks = components.filter(({ kind }) => kind === "label" || kind.endsWith("probe"));
  const mark = marks.findLast((one) => contains(bodyOf(one), point));
  if (mark) return { kind: "component", id: mark.id };
  const pins = components.filter(({ kind }) => isElement(kind)).flatMap(pinsOf);
  const pin = nearest(pins, ({ at }) => distance(at, point), reach);
  if (pin) return { kind: "pin", at: pin.at };
  const inside = components.findLast((component) => contains(bodyOf(component), point, 0.1));
  if (inside) return { kind: "component", id: inside.id };
  const wire = nearest(wires, (one) => toWire(one, point), reach);
  if (wire) return { kind: "wire", id: wire.id };
  const near = components.findLast((component) => contains(bodyOf(component), point, reach));
  return near ? { kind: "component", id: near.id } : null;
}

/** Whether a wire that ends here is connected to something. */
export function isConnectable({ components, wires }: SchematicDocument, point: GridPoint): boolean {
  return (
    components.flatMap(pinsOf).some(({ at }) => distance(at, point) === 0) ||
    wires.some((wire) => toWire(wire, point) === 0)
  );
}

/** The pin that a current probe should watch when it is put near `point`. */
export function pinToClamp(document: SchematicDocument, point: GridPoint): PlacedPin | null {
  const pins = document.components.filter(({ kind }) => isElement(kind)).flatMap(pinsOf);
  const count = new Map<string, number>();
  for (const { at } of pins) count.set(keyOf(at), (count.get(keyOf(at)) ?? 0) + 1);
  const single = pins.filter(({ at }) => count.get(keyOf(at)) === 1);
  return nearest(single, ({ at }) => distance(at, point), 3);
}

/** The place on a wire or pin that a voltage probe should touch. */
export function pointToTouch(
  { components, wires }: SchematicDocument,
  point: GridPoint,
): GridPoint {
  const round = { x: Math.round(point.x), y: Math.round(point.y) };
  const candidates = [-1, 0, 1]
    .flatMap((x) => [-1, 0, 1].map((y) => ({ x: round.x + x, y: round.y + y })))
    .filter((place) => isConnectable({ components, wires } as SchematicDocument, place));
  return nearest(candidates, (place) => distance(place, point), 1.5) ?? round;
}
