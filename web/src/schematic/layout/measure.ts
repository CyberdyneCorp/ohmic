/** How good a drawing is, in numbers. */

import type { SchematicComponent, SchematicDocument } from "../../contracts";
import { type Box, bodyOf, isHorizontal, overlap, passes, samePoint } from "../model/geometry";
import { probedSignals, readCircuit } from "../model/netlist";
import { arrange } from "../view/arrange";
import { boxOfWords, flagBox } from "../view/labels";
import { Crowd } from "./crowd";
import { boxesOfProbe, boxOfPiece } from "./tags";

export interface Quality {
  /** Places where two nets cross. */
  crossings: number;
  bends: number;
  /** Of all wires, in grid steps. */
  length: number;
  /** The shared area of parts, words, labels and wires. */
  overlap: number;
  collisions: Collision[];
  /** Width and height of the sheet that the parts take. */
  size: [number, number];
}

export function measure(document: SchematicDocument): Quality {
  const { wires, components } = document;
  const flat = wires.filter(isHorizontal);
  const upright = wires.filter((wire) => !isHorizontal(wire));
  let crossings = 0;
  let bends = 0;
  for (const one of flat) {
    for (const { from, to } of upright) {
      const at = { x: from.x, y: one.from.y };
      if (passes(one, at) && passes({ id: "", from, to }, at)) crossings++;
      const isEnd = (end: typeof at) => samePoint(end, from) || samePoint(end, to);
      if (isEnd(one.from) || isEnd(one.to)) bends++;
    }
  }
  const length = wires.reduce(
    (sum, { from, to }) => sum + Math.abs(from.x - to.x) + Math.abs(from.y - to.y),
    0,
  );
  const collisions = findCollisions(document);
  const covered = collisions.reduce((sum, { area }) => sum + area, 0);
  const boxes = components.map(bodyOf);
  const width = Math.max(0, ...boxes.map(({ right }) => right)) - Math.min(0, ...boxes.map(({ left }) => left));
  const height = Math.max(0, ...boxes.map(({ bottom }) => bottom)) - Math.min(0, ...boxes.map(({ top }) => top));
  return { crossings, bends, length, overlap: covered, collisions, size: [width, height] };
}

/** Two things that lie on each other, and the area that they share. */
export interface Collision {
  names: [string, string];
  area: number;
  /** Where one of them is. */
  box: Box;
}

/** Everything that lies on something else but should not, with words where the page puts them. */
export function findCollisions(document: SchematicDocument): Collision[] {
  const circuit = readCircuit(document);
  const { components, wires } = document;
  const signals = new Map<string, string>();
  for (const component of components) {
    if (!component.kind.endsWith("probe")) continue;
    const alone = { ...circuit, document: { ...document, components: [component] } };
    signals.set(component.id, probedSignals(alone)[0] ?? "");
  }
  const { words } = arrange(circuit, signals, () => "");
  const crowd = new Crowd();
  const collisions: Collision[] = [];
  const look = (box: Box, name: string) =>
    crowd.visit(box, (area, other) => {
      if (area > UNSEEN) collisions.push({ names: [other.name, name], area, box });
    });
  const put = (boxes: Box[], name: string) => {
    for (const box of boxes) look(shrunk(box), name);
    for (const box of boxes) crowd.take(box, 1, name);
  };
  for (const component of components) {
    const { id, kind, name } = component;
    put(roomOf(component, signals.get(id) ?? ""), `${kind} ${name}`);
  }
  for (const { id, name, kind } of components) {
    // An op-amp has its name inside.
    if (kind === "opamp") continue;
    put((words.get(id) ?? []).map(boxOfWords), `words of ${name}`);
  }
  for (const wire of wires) {
    crowd.visit(boxOfPiece(wire), (_, other) => {
      // Wires end at the edges of things, so only what is further inside counts.
      const area = overlap(boxOfPiece(wire, THIN), shrunk(other.box, INSIDE)) * (WIRE / THIN);
      if (area > UNSEEN) collisions.push({ names: [other.name, "a wire"], area, box: other.box });
    });
  }
  return collisions;
}

function roomOf(component: SchematicComponent, signal: string): Box[] {
  switch (component.kind) {
    case "label":
      return [flagBox(component)];
    case "voltage-probe":
      return boxesOfProbe(component, signal);
    case "current-probe":
      // Its ring lies on the pin that it is about.
      return boxesOfProbe(component, signal).slice(1);
    default:
      return [bodyOf(component)];
  }
}

const [WIRE, THIN] = [0.2, 0.01];
const INSIDE = 0.2;
/** Areas up to this do not show. */
const UNSEEN = 0.08;

/** Things that only touch lie apart. */
const shrunk = ({ left, top, right, bottom }: Box, by = 0.1): Box => {
  const [x, y] = [Math.min(by, (right - left) / 2 - 0.01), Math.min(by, (bottom - top) / 2 - 0.01)];
  return { left: left + x, right: right - x, top: top + y, bottom: bottom - y };
};
