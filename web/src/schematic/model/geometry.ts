/** Places on the grid, and where the pins of a turned component are. */

import type { GridPoint, Rotation, SchematicComponent, SchematicWire } from "../../contracts";
import { shapeOf } from "./block";

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** A pin of a component at its place in the drawing. */
export interface PlacedPin {
  component: SchematicComponent;
  pin: string;
  at: GridPoint;
  /** How many bits it stands for. */
  width: number;
}

export const keyOf = ({ x, y }: GridPoint): string => `${x},${y}`;
export const samePoint = (a: GridPoint, b: GridPoint): boolean => a.x === b.x && a.y === b.y;
export const add = (a: GridPoint, b: GridPoint): GridPoint => ({ x: a.x + b.x, y: a.y + b.y });
export const subtract = (a: GridPoint, b: GridPoint): GridPoint => ({ x: a.x - b.x, y: a.y - b.y });
export const snap = ({ x, y }: GridPoint): GridPoint => ({ x: tidy(x), y: tidy(y) });

/** Rounds, and turns -0 into 0 so that saved files and tests stay simple. */
const tidy = (value: number): number => Math.round(value) + 0;

export function rotate({ x, y }: GridPoint, rotation: Rotation): GridPoint {
  switch (rotation) {
    case 0:
      return { x, y };
    case 90:
      return { x: 0 - y, y: x };
    case 180:
      return { x: 0 - x, y: 0 - y };
    case 270:
      return { x: y, y: 0 - x };
  }
}

export const turned = (rotation: Rotation, by: 90 | -90): Rotation =>
  ((rotation + by + 360) % 360) as Rotation;

type Orientation = Pick<SchematicComponent, "at" | "rotation" | "mirrored">;

/** From the coordinates of the symbol to those of the drawing. */
export function toDrawing(point: GridPoint, { at, rotation, mirrored }: Orientation): GridPoint {
  return add(at, rotate({ x: mirrored ? 0 - point.x : point.x, y: point.y }, rotation));
}

export function pinsOf(component: SchematicComponent): PlacedPin[] {
  return shapeOf(component).pins.map(({ name, at, width = 1 }) => ({
    component,
    pin: name,
    at: toDrawing(at, component),
    width,
  }));
}

/** The middle of the pins, about which a component turns. */
export function centreOf(component: SchematicComponent): GridPoint {
  const { pins, body } = shapeOf(component);
  const box = pins.length > 0 ? boxAround(pins.map(({ at }) => at)) : body;
  const middle = { x: (box.left + box.right) / 2, y: (box.top + box.bottom) / 2 };
  return toDrawing(snap(middle), component);
}

export function boxAround(points: GridPoint[]): Box {
  const xs = points.map(({ x }) => x);
  const ys = points.map(({ y }) => y);
  return {
    left: Math.min(...xs),
    top: Math.min(...ys),
    right: Math.max(...xs),
    bottom: Math.max(...ys),
  };
}

export function joinBoxes(boxes: Box[]): Box {
  return boxAround(
    boxes.flatMap(({ left, top, right, bottom }) => [
      { x: left, y: top },
      { x: right, y: bottom },
    ]),
  );
}

/** The part of the drawing that the symbol covers. */
export function bodyOf(component: SchematicComponent): Box {
  const { left, top, right, bottom } = shapeOf(component).body;
  return boxAround([
    toDrawing({ x: left, y: top }, component),
    toDrawing({ x: right, y: bottom }, component),
  ]);
}

export const contains = (box: Box, { x, y }: GridPoint, margin = 0): boolean =>
  x >= box.left - margin &&
  x <= box.right + margin &&
  y >= box.top - margin &&
  y <= box.bottom + margin;

export const isHorizontal = ({ from, to }: Pick<SchematicWire, "from" | "to">): boolean =>
  from.y === to.y;

export const onWire = ({ from, to }: SchematicWire, point: GridPoint): boolean =>
  contains(boxAround([from, to]), point);

export const endsAt = ({ from, to }: SchematicWire, point: GridPoint): boolean =>
  samePoint(from, point) || samePoint(to, point);

export const passes = (wire: SchematicWire, point: GridPoint): boolean =>
  onWire(wire, point) && !endsAt(wire, point);

/** The area that two boxes share. */
export function overlap(a: Box, b: Box): number {
  const width = Math.min(a.right, b.right) - Math.max(a.left, b.left);
  const height = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
  return width > 0 && height > 0 ? width * height : 0;
}
