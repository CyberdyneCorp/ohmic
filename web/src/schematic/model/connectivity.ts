/**
 * Which pins are connected. A wire connects everything that touches it, but two
 * wires that only cross, without an end of one on the other, stay apart.
 */

import { lowerName } from "./case";
import type { GridPoint, SchematicDocument, SchematicWire } from "../../contracts";
import { endsAt, keyOf, onWire, type PlacedPin, pinsOf } from "./geometry";

/** Everything that has the same voltage. */
export interface Net {
  pins: PlacedPin[];
  wires: SchematicWire[];
}

/** The most bits that a pin of the net stands for. */
export const widthOf = ({ pins }: Net): number => Math.max(...pins.map(({ width }) => width));

export const isBus = (net: Net): boolean => widthOf(net) > 1;

class Groups {
  readonly #parents = new Map<string, string>();

  find(key: string): string {
    let root = key;
    for (let next = this.#parents.get(root); next !== undefined; next = this.#parents.get(root)) {
      root = next;
    }
    if (root !== key) this.#parents.set(key, root);
    return root;
  }

  join(a: string, b: string): void {
    const [from, to] = [this.find(a), this.find(b)];
    if (from !== to) this.#parents.set(from, to);
  }
}

const isGround = ({ component: { kind, name } }: PlacedPin): boolean =>
  kind === "ground" || (kind === "label" && isGroundName(name));

/** `gnd` is another name of node 0, as in the simulator. */
export const isGroundName = (name: string): boolean => /^(0|gnd)$/i.test(name.trim());

/** Pins far apart that share a name: every ground, and labels of one name. */
export function nameKeyOf(pin: PlacedPin): string | null {
  if (isGround(pin)) return "name:0";
  const { kind, name } = pin.component;
  return kind === "label" && name.trim() !== "" ? `name:${lowerName(name.trim())}` : null;
}

/** The nets that have pins, in the order of the components. */
export function findNets({ components, wires }: SchematicDocument): Net[] {
  const pins = components.flatMap(pinsOf);
  const groups = new Groups();
  const points = new Map<string, GridPoint>();
  for (const { at } of pins) points.set(keyOf(at), at);
  for (const { from, to } of wires) points.set(keyOf(from), from).set(keyOf(to), to);
  for (const wire of wires) {
    for (const [key, point] of points) {
      if (onWire(wire, point)) groups.join(key, keyOf(wire.from));
    }
  }
  for (const pin of pins) {
    const name = nameKeyOf(pin);
    if (name) groups.join(keyOf(pin.at), name);
  }
  const nets = new Map<string, Net>();
  for (const pin of pins) {
    const root = groups.find(keyOf(pin.at));
    const net = nets.get(root) ?? { pins: [], wires: [] };
    net.pins.push(pin);
    nets.set(root, net);
  }
  for (const wire of wires) nets.get(groups.find(keyOf(wire.from)))?.wires.push(wire);
  return [...nets.values()];
}

/** Whether two drawings of the same parts connect the same pins. */
export function haveSameNets(a: SchematicDocument, b: SchematicDocument): boolean {
  const list = (document: SchematicDocument) =>
    findNets(document)
      .map(({ pins }) =>
        pins
          .map(({ component, pin }) => `${component.id}.${pin}`)
          .sort()
          .join(" "),
      )
      .sort()
      .join("\n");
  return list(a) === list(b);
}

/** Places where three or more wires and pins meet, which get a dot. */
export function findJunctions({ components, wires }: SchematicDocument): GridPoint[] {
  const branches = new Map<string, number>();
  const count = (point: GridPoint, by: number) =>
    branches.set(keyOf(point), (branches.get(keyOf(point)) ?? 0) + by);
  const points = new Map<string, GridPoint>();
  for (const { from, to } of wires) points.set(keyOf(from), from).set(keyOf(to), to);
  for (const component of components) {
    if (component.kind.endsWith("probe")) continue;
    for (const { at } of pinsOf(component)) {
      points.set(keyOf(at), at);
      count(at, 1);
    }
  }
  for (const wire of wires) {
    for (const point of points.values()) {
      if (onWire(wire, point)) count(point, endsAt(wire, point) ? 1 : 2);
    }
  }
  return [...points.values()].filter((point) => (branches.get(keyOf(point)) ?? 0) > 2);
}
