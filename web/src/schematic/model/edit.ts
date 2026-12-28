/** Changes of a drawing. Each gives a new document and leaves the old one. */

import { lowerName } from "./case";
import type {
  ComponentKind,
  GridPoint,
  SchematicComponent,
  SchematicDocument,
  SchematicSlider,
  SchematicWire,
} from "../../contracts";
import { prefixOf } from "./block";
import { definitionOf, initialValues } from "./catalogue";
import {
  add,
  type Box,
  bodyOf,
  boxAround,
  centreOf,
  contains,
  joinBoxes,
  pinsOf,
  rotate,
  subtract,
  turned,
} from "./geometry";
import { moduleFor, sourceOf } from "./logic";
import { addPieces, cutBetween, freshIds, type Piece, tidyWires } from "./wires";

/** Parts that are put into a drawing together. */
export interface Fragment {
  components: SchematicComponent[];
  wires: SchematicWire[];
}

export type Ids = ReadonlySet<string>;

export function pick({ components, wires }: Fragment, ids: Ids): Fragment {
  return {
    components: components.filter(({ id }) => ids.has(id)),
    wires: wires.filter(({ id }) => ids.has(id)),
  };
}

export function newComponent(kind: ComponentKind): SchematicComponent {
  return {
    id: "new",
    kind,
    name: { ground: "0", label: "out" }[kind as string] ?? definitionOf(kind).prefix,
    at: { x: 0, y: 0 },
    rotation: definitionOf(kind).rotation,
    mirrored: false,
    values: initialValues(kind),
  };
}

/** The first free name, such as `R3`. Labels keep theirs: that connects them. */
function freeName(component: SchematicComponent, used: Set<string>): string {
  const { name } = component;
  const prefix = prefixOf(component);
  if (prefix === "") return name;
  let number = 1;
  while (used.has(lowerName(`${prefix}${number}`))) number++;
  const free = name !== prefix && !used.has(lowerName(name)) ? name : `${prefix}${number}`;
  used.add(lowerName(free));
  return free;
}

/** Puts a fragment into a drawing, and tells the ids that it got there. */
export function insert(
  document: SchematicDocument,
  fragment: Fragment,
  by: GridPoint,
): { document: SchematicDocument; ids: Set<string> } {
  const used = new Set(document.components.map(({ name }) => lowerName(name)));
  const ids = freshIds("c", fragment.components.length, document.components);
  const components = fragment.components.map((component, index) => ({
    ...component,
    id: ids[index] ?? "",
    name: freeName(component, used),
    at: add(component.at, by),
  }));
  const pieces = fragment.wires.map(({ from, to }) => ({ from: add(from, by), to: add(to, by) }));
  const wires = components.reduce(openFor, document.wires);
  const next = {
    ...document,
    components: [...document.components, ...components],
    wires: addPieces(wires, pieces),
  };
  return { document: next, ids: new Set(ids) };
}

/** A part that is put on a wire goes into it, not beside it. */
function openFor(wires: SchematicWire[], component: SchematicComponent): SchematicWire[] {
  const pins = pinsOf(component);
  return pins.reduce(
    (left, { at }, index) =>
      pins.slice(index + 1).reduce((rest, other) => cutBetween(rest, at, other.at), left),
    wires,
  );
}

export function addWire(document: SchematicDocument, pieces: Piece[]): SchematicDocument {
  return { ...document, wires: addPieces(document.wires, pieces) };
}

export function remove(document: SchematicDocument, ids: Ids): SchematicDocument {
  const { sliders } = document;
  const isLeft = ({ component }: SchematicSlider) => component === null || !ids.has(component);
  return {
    ...document,
    components: document.components.filter(({ id }) => !ids.has(id)),
    wires: tidyWires(document.wires.filter(({ id }) => !ids.has(id))),
    ...(sliders && { sliders: sliders.filter(isLeft) }),
  };
}

/** The box around pins and wires, which lies on the grid. */
function gridBox({ components, wires }: Fragment): Box {
  return boxAround([
    ...components.flatMap((component) => [
      component.at,
      ...pinsOf(component).map(({ at }) => at),
    ]),
    ...wires.flatMap(({ from, to }) => [from, to]),
  ]);
}

/** Halves go to the even neighbour, so that turning again finds the same point. */
function halve(sum: number): number {
  const low = Math.floor(sum / 2);
  return sum % 2 !== 0 && low % 2 !== 0 ? low + 1 : low;
}

/** The point about which a selection turns. One part turns about itself. */
export function pivotOf(fragment: Fragment): GridPoint {
  const [only] = fragment.components;
  if (only && fragment.components.length === 1) return centreOf(only);
  const { left, top, right, bottom } = gridBox(fragment);
  return { x: halve(left + right), y: halve(top + bottom) };
}

export function turnFragment(fragment: Fragment): Fragment {
  const pivot = pivotOf(fragment);
  const turn = (point: GridPoint) => add(pivot, rotate(subtract(point, pivot), 90));
  return {
    components: fragment.components.map((component) => ({
      ...component,
      at: turn(component.at),
      rotation: turned(component.rotation, 90),
    })),
    wires: fragment.wires.map((wire) => ({ ...wire, from: turn(wire.from), to: turn(wire.to) })),
  };
}

export function mirrorFragment(fragment: Fragment): Fragment {
  const { left, right } = gridBox(fragment);
  const flip = ({ x, y }: GridPoint) => ({ x: left + right - x, y });
  return {
    components: fragment.components.map((component) => ({
      ...component,
      at: flip(component.at),
      mirrored: !component.mirrored,
      rotation: ((360 - component.rotation) % 360) as SchematicComponent["rotation"],
    })),
    wires: fragment.wires.map((wire) => ({ ...wire, from: flip(wire.from), to: flip(wire.to) })),
  };
}

/** Changes the selected parts where they are. Wires at them stay. */
export function change(
  document: SchematicDocument,
  ids: Ids,
  by: (fragment: Fragment) => Fragment,
): SchematicDocument {
  const chosen = pick(document, ids);
  if (chosen.components.length + chosen.wires.length === 0) return document;
  const { components, wires } = by(chosen);
  const changed = new Map(components.map((component) => [component.id, component]));
  const rest = document.wires.filter(({ id }) => !ids.has(id));
  return {
    ...document,
    components: document.components.map((component) => changed.get(component.id) ?? component),
    wires: tidyWires([...rest, ...wires]),
  };
}

export function update(
  document: SchematicDocument,
  id: string,
  by: Partial<Pick<SchematicComponent, "name" | "values">>,
): SchematicDocument {
  const components = document.components.map((component) =>
    component.id === id
      ? { ...component, ...by, values: { ...component.values, ...by.values } }
      : component,
  );
  return { ...document, components };
}

/** Sets a value. Blocks that read the same file of Verilog share its text. */
export function withValue(document: SchematicDocument, id: string, key: string, value: string): SchematicDocument {
  const changed = update(document, id, { values: { [key]: value } });
  const own = changed.components.find((component) => component.id === id);
  if (own?.kind !== "module" || (key !== "source" && key !== "file")) return changed;
  const { file, text } = sourceOf(own);
  const others = changed.components.filter((one) => one.kind === "module" && one !== own && sourceOf(one).file === file);
  const [first] = others;
  // A part that takes the file of another one also gets what is in it.
  const source = key === "file" && first ? sourceOf(first).text : text;
  return [own, ...others].reduce(
    (so, { id: each, values }) =>
      update(so, each, { values: { source, module: moduleFor(source, values["module"] ?? "") } }),
    changed,
  );
}

export function boxOf({ components, wires }: Fragment): Box {
  return joinBoxes([
    ...components.map(bodyOf),
    ...wires.map(({ from, to }) => boxAround([from, to])),
  ]);
}

/** Everything that lies completely within a box. */
export function within({ components, wires }: Fragment, box: Box): Set<string> {
  const isInside = ({ left, top, right, bottom }: Box) =>
    contains(box, { x: left, y: top }) && contains(box, { x: right, y: bottom });
  return new Set([
    ...components.filter((component) => isInside(bodyOf(component))).map(({ id }) => id),
    ...wires.filter(({ from, to }) => isInside(boxAround([from, to]))).map(({ id }) => id),
  ]);
}
