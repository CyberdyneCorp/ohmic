/**
 * Blocks: elements without a symbol of their own. A block carries its statement,
 * in which `$1` stands for the node at its first pin, and has the pins that
 * `pins` names: those at the left, right, top and bottom, with `|` between them.
 * `$$` is a dollar sign. Two pins at opposite sides make a small box in line
 * with its wires, as other parts with two pins.
 */

import type { PinDefinition, SchematicComponent } from "../../contracts";
import { type Definition, definitionOf } from "./catalogue";
import type { Box } from "./geometry";
import { logicPins } from "./logic";

export interface Shape {
  /** In the order in which statements count them. */
  pins: PinDefinition[];
  /** What the symbol covers, before it is mirrored and turned. */
  body: Box;
}

const MOST_PINS = 200;
/** From one pin to the next. */
const PITCH = 2;
/** The width of a letter of a pin name, in grid steps. */
const LETTER = 0.48;

export type Sides = [left: string[], right: string[], top: string[], bottom: string[]];

export function sidesOf(text: string): Sides {
  const [left = [], right = [], top = [], bottom = []] = text
    .split("|")
    .map((side) => side.split(/\s+/).filter((name) => name !== ""));
  return [left, right, top, bottom];
}

export function mistakeInPins(text: string): string | null {
  const names = sidesOf(text).flat();
  if (text.split("|").length > 4) return "have only four sides: left | right | top | bottom";
  if (names.length > MOST_PINS) return `cannot be more than ${MOST_PINS}`;
  const twice = names.find((name, index) => names.indexOf(name) !== index);
  return twice === undefined ? null : `need different names: ${twice} is there twice`;
}

const valueOf = ({ values }: Pick<SchematicComponent, "values">, key: string): string =>
  values[key] ??
  definitionOf("block").parameters.find((parameter) => parameter.key === key)?.initial ??
  "";

/** The pins of a block at each side, or those of a module: inputs left, outputs right. */
export function sidesOfPart(component: Pick<SchematicComponent, "kind" | "values">): Sides {
  if (component.kind !== "module") return sidesOf(valueOf(component, "pins"));
  const { pins } = logicPins(component);
  const side = (isOutput: boolean) => pins.filter((pin) => pin.isOutput === isOutput).map(({ name }) => name);
  return [side(false), side(true), [], []];
}

/** Whether a block is a small box in line with its wires. A module shows the names of its pins. */
export const isSmall = (component: SchematicComponent): boolean =>
  component.kind === "block" && isInline(sidesOfPart(component));

/** Whether a part is a box with the names of its pins. */
export const isBox = (kind: SchematicComponent["kind"]): boolean => kind === "block" || kind === "module";

/** A pin as the drawing names it, such as `q[3:0]` for a bus. */
export const pinTitle = ({ name, width = 1 }: Pick<PinDefinition, "name" | "width">): string =>
  width > 1 ? `${name}[${width - 1}:0]` : name;

/** Shapes by the text of their pins: they are asked for again and again. */
const known = new Map<string, Shape>();

/** The pins and the size of a component, which its kind alone does not tell for a block. */
export function shapeOf(component: SchematicComponent): Shape {
  if (component.kind === "module") return moduleShape(component);
  if (component.kind !== "block") return definitionOf(component.kind);
  const text = valueOf(component, "pins");
  const found = known.get(text);
  if (found) return found;
  if (known.size > 500) known.clear();
  const shape = blockShape(sidesOf(text));
  known.set(text, shape);
  return shape;
}

/** The values of a part never change, a part gets others instead. */
const modules = new WeakMap<Record<string, string>, Shape>();

function moduleShape(component: SchematicComponent): Shape {
  const found = modules.get(component.values);
  if (found) return found;
  const { pins } = logicPins(component);
  const widths = new Map(pins.filter(({ width }) => width > 1).map(({ name, width }) => [name, width]));
  const shape = blockShape(sidesOfPart(component), widths);
  // A statement has them in the order of the module.
  const order = pins.map(({ name }) => shape.pins.find((pin) => pin.name === name));
  const ordered = { ...shape, pins: order.filter((pin) => pin !== undefined) };
  modules.set(component.values, ordered);
  return ordered;
}

const widest = (names: string[]): number =>
  Math.max(0, ...names.map(({ length }) => length)) * LETTER;

const isInline = ([left, right, top, bottom]: Sides): boolean =>
  left.length === 1 && right.length === 1 && top.length + bottom.length === 0;

function blockShape(sides: Sides, widths: ReadonlyMap<string, number> | null = null): Shape {
  const [left, right, top, bottom] = sides;
  const pin = (name: string, x: number, y: number): PinDefinition => {
    const width = widths?.get(name);
    return { name, at: { x, y }, ...(width ? { width } : {}) };
  };
  const lengthOf = (names: string[]) => widest(names.map((name) => pinTitle(pin(name, 0, 0))));
  if (!widths && isInline(sides)) {
    const pins = [pin(left[0] ?? "", 0, 0), pin(right[0] ?? "", 4, 0)];
    return { pins, body: { left: 0, top: -0.8, right: 4, bottom: 0.8 } };
  }
  const pitch = Math.max(PITCH, Math.ceil(widest([...top, ...bottom]) + 0.6));
  const columns = Math.max(top.length, bottom.length);
  const inner = Math.max(lengthOf(left) + lengthOf(right) + 1.4, pitch * columns, 3);
  // Even, so that a pin above the middle lies on the grid.
  const width = 2 * Math.ceil((inner + 2) / 2);
  const rows = Math.max(left.length, right.length, 1);
  const [up, down] = [top.length > 0 ? -3 : -1, 2 * rows - 1 + (bottom.length > 0 ? 1 : 0)];
  const column = (names: string[], x: number) =>
    names.map((name, index) => pin(name, x, rows - names.length + PITCH * index));
  const row = (names: string[], y: number) => {
    const start = Math.round((width - pitch * (names.length - 1)) / 2);
    return names.map((name, index) => pin(name, start + pitch * index, y));
  };
  return {
    pins: [...column(left, 0), ...column(right, width), ...row(top, up), ...row(bottom, down + 1)],
    body: { left: 0, top: up, right: width, bottom: bottom.length > 0 ? down + 1 : down },
  };
}

/** The first letter of the name, which tells the simulator what a block is. */
export function prefixOf(component: SchematicComponent): string {
  const { prefix } = definitionOf(component.kind) as Definition;
  if (component.kind !== "block") return prefix;
  return /^[a-z]/i.exec(component.name.trim())?.[0].toUpperCase() ?? prefix;
}

const PLACE = /\$(\$|\d+)/g;

/** The statement after the name, with the nodes in their places. */
export function statementOf(component: SchematicComponent, node: (pin: string) => string): string {
  const { pins } = shapeOf(component);
  const text = valueOf(component, "statement").replace(/\s*\n\s*/g, " ").trim();
  return text.replace(PLACE, (written, place: string) => {
    if (place === "$") return "$";
    const pin = pins[Number(place) - 1];
    return pin ? node(pin.name) : written;
  });
}

/** Where a pin is among the nodes of the statement, from 0. A node can be there more than once. */
export function placesOf(component: SchematicComponent, pin: string): number[] {
  const { pins } = shapeOf(component);
  const nodes = [...valueOf(component, "statement").matchAll(PLACE)].filter(([, place]) => place !== "$");
  return nodes.flatMap(([, place], index) => (pins[Number(place) - 1]?.name === pin ? [index] : []));
}

/** What the statement says besides its nodes. */
export const summaryOfBlock = (component: SchematicComponent): string =>
  valueOf(component, "statement")
    .replace(/(%\w+\s*)?[[(~]*\$\d+[\]),]*/g, " ")
    .replaceAll("$$", "$")
    .replace(/\s+/g, " ")
    .trim();
