/** Draws a block: a box with the names of its pins. */

import type { GridPoint, SchematicComponent } from "../../contracts";
import { svg } from "../../dom";
import { isInline, pinsText, type Shape, shapeOf, sidesOf } from "../model/block";
import { toDrawing } from "../model/geometry";
import { UNIT } from "./symbols";

/** From a pin to the edge of the box, and from there to its name. */
const LEAD = 1;
const GAP = 0.35;

type Way = "left" | "right" | "up" | "down";

const STEPS: Record<Way, GridPoint> = {
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
};

/** The way out of the box at each pin, before the block is mirrored and turned. */
function waysOf(component: SchematicComponent): Way[] {
  const sides = sidesOf(pinsText(component));
  const ways: Way[] = ["left", "right", "up", "down"];
  return sides.flatMap((names, side) => names.map(() => ways[side] ?? "left"));
}

export function drawBlock(component: SchematicComponent): SVGGElement {
  const shape = shapeOf(component);
  const at = (x: number, y: number): string => {
    const place = toDrawing({ x, y }, component);
    return `${place.x * UNIT} ${place.y * UNIT}`;
  };
  const small = isInline(sidesOf(pinsText(component)));
  const { left, top, right, bottom } = boxOf(shape, small);
  const outline = `M${at(left, top)}L${at(right, top)}L${at(right, bottom)}L${at(left, bottom)}Z`;
  const ways = waysOf(component);
  const leads = shape.pins.map(({ at: { x, y } }, index) => {
    const step = STEPS[ways[index] ?? "left"];
    return `M${at(x, y)}L${at(x - step.x * LEAD, y - step.y * LEAD)}`;
  });
  return svg(
    "g",
    {},
    svg("path", { class: "sch-body", d: outline }),
    svg("path", { class: "sch-lines", d: outline + leads.join("") }),
    ...(small ? plusAt(component, shape) : namesOf(component, shape, ways)),
  );
}

/** The box without its leads. */
function boxOf({ pins, body }: Shape, small: boolean): Shape["body"] {
  if (small) return { left: 1, top: -0.6, right: 3, bottom: 0.6 };
  if (pins.length === 0) return { ...body, left: body.left + LEAD, right: body.right - LEAD };
  const has = (y: number) => pins.some(({ at }) => at.y === y);
  return {
    left: body.left + LEAD,
    right: body.right - LEAD,
    top: has(body.top) ? body.top + LEAD : body.top,
    bottom: has(body.bottom) ? body.bottom - LEAD : body.bottom,
  };
}

/** Which end of a small box is the positive one. */
function plusAt(component: SchematicComponent, { pins }: Shape): SVGElement[] {
  if (pins[0]?.name !== "+") return [];
  const { x, y } = toDrawing({ x: 1.5, y: 0 }, component);
  const [middleX, middleY] = [x * UNIT, y * UNIT];
  const d = `M${middleX - 2.5} ${middleY}h5M${middleX} ${middleY - 2.5}v5`;
  return [svg("path", { class: "sch-lines", d })];
}

function namesOf(component: SchematicComponent, { pins }: Shape, ways: Way[]): SVGElement[] {
  return pins.map(({ name, at: { x, y } }, index) => {
    const step = STEPS[ways[index] ?? "left"];
    const depth = LEAD + GAP;
    const place = toDrawing({ x: x - step.x * depth, y: y - step.y * depth }, component);
    const pin = toDrawing({ x, y }, component);
    const [awayX, awayY] = [place.x - pin.x, place.y - pin.y];
    const isUpright = Math.abs(awayY) > Math.abs(awayX);
    const anchor = isUpright ? "middle" : awayX > 0 ? "start" : "end";
    return svg(
      "text",
      {
        class: "sch-pin",
        x: place.x * UNIT,
        y: (place.y + (isUpright ? Math.sign(awayY) * 0.4 : 0)) * UNIT,
        "text-anchor": anchor,
        "dominant-baseline": "central",
      },
      name,
    );
  });
}
