/** Parts as the placement sees them: every way to turn them, with the room that each needs. */

import type { GridPoint, Rotation, SchematicComponent } from "../../contracts";
import { shapeOf } from "../model/block";
import { type Box, boxAround, overlap, toDrawing } from "../model/geometry";
import { directionOf, labelBox, wordBoxes } from "../view/labels";
import type { Nets } from "./nets";
import type { Part } from "./plan";

export interface PlacedPin extends GridPoint {
  /** The number of its net, or -1 for a rail or an open pin. */
  net: number;
  /** Different for every node, rails included. Never 0. */
  node: number;
  /** The way in which a wire leaves it. */
  outX: number;
  outY: number;
}

export interface NodePoint extends GridPoint {
  node: number;
  /** Whether a current probe is there, which has to show whose pin it is on. */
  isAlone?: boolean;
}

/** A way to draw a part, with its first point at 0,0. */
export interface Pose {
  rotation: Rotation;
  mirrored: boolean;
  pins: PlacedPin[];
  /** Ground symbols and labels at the pins on rails. */
  marks: Mark[];
  /** Every place that would connect to something else there. */
  points: NodePoint[];
  /** Symbols: of the part itself, and of ground and supplies at its pins. */
  hard: Box[];
  /** Words, which can also go elsewhere. */
  soft: Box[];
  /** How far this is from what a person would draw. */
  cost: number;
}

export interface Item {
  part: Part;
  poses: Pose[];
  /** How far the signal has come, on average over its nodes. */
  level: number;
}

/** What stands at a pin on a rail instead of a wire, and where. */
export interface Mark {
  kind: "ground" | "label";
  name: string;
  at: GridPoint;
  rotation: Rotation;
  /** The wire from the pin to the mark, if it does not stand at the pin. */
  stub: GridPoint[];
}

/** Clockwise from the right. A label points right before it is turned. */
const TURNS: [x: number, y: number, rotation: Rotation][] = [
  [1, 0, 0],
  [0, 1, 90],
  [-1, 0, 180],
  [0, -1, 270],
];

export function wayOut({ body }: { body: Box }, { x, y }: GridPoint): GridPoint {
  if (x === body.left) return { x: -1, y: 0 };
  if (x === body.right) return { x: 1, y: 0 };
  return { x: 0, y: y === body.top ? -1 : 1 };
}

/** The mark for a pin at `at` that a wire leaves along `out`, `reach` steps away if it is ground. */
function markOf(name: string, isGround: boolean, at: GridPoint, out: GridPoint, reach = 1): Mark {
  if (!isGround) {
    const [, , rotation] = TURNS.find(([x, y]) => x === out.x && y === out.y) ?? [0, 0, 0];
    return { kind: "label", name, at, rotation, stub: [] };
  }
  const mark = (stub: GridPoint[]): Mark => ({
    ...{ kind: "ground", name: "0", rotation: 0, stub },
    at: stub.at(-1) ?? at,
  });
  if (out.y > 0) return mark([]);
  if (out.y === 0) return mark([at, { x: at.x + reach * out.x, y: at.y }]);
  return mark([at, { x: at.x, y: at.y - 1 }, { x: at.x + 1 + reach, y: at.y - 1 }]);
}

function boxesOfMark({ kind, name, at, rotation, stub }: Mark): Box[] {
  if (kind === "label") return [labelBox(name, at, directionOf({ rotation, mirrored: false }))];
  const wires = stub.slice(1).map((to, index) => {
    const { left, right, top, bottom } = boxAround([stub[index] ?? to, to]);
    return { left: left - WIRE, right: right + WIRE, top: top - WIRE, bottom: bottom + WIRE };
  });
  return [{ left: at.x - 0.8, top: at.y, right: at.x + 0.8, bottom: at.y + 1.6 }, ...wires];
}

const WIRE = 0.05;

interface Rail {
  node: string;
  isGround: boolean;
  at: GridPoint;
  out: GridPoint;
}

const FURTHEST = 14;
const TOUCH = 0.1;

/** Marks for all pins on rails. A ground symbol goes further away where a label is beside it. */
function marksOf(rails: Rail[], body: Box): Mark[] {
  const isLabel = ({ isGround }: Rail) => !isGround;
  const boxes = [body];
  const marks: Mark[] = [];
  for (const { node, isGround, at, out } of [...rails.filter(isLabel), ...rails]) {
    if (marks.some((mark) => mark.stub[0] === at || mark.at === at)) continue;
    let mark = markOf(node, isGround, at, out);
    for (let reach = 2; reach <= FURTHEST && isGround; reach++) {
      const own = boxesOfMark(mark);
      if (!boxes.some((other) => own.some((box) => overlap(box, other) > TOUCH))) break;
      mark = markOf(node, isGround, at, out, reach);
    }
    marks.push(mark);
    boxes.push(...boxesOfMark(mark));
  }
  return marks;
}

const TRANSISTORS = new Set(["npn", "pnp", "nmos", "pmos", "nmos-body", "pmos-body", "njf", "pjf"]);

type Turn = [rotation: Rotation, mirrored: boolean, cost: number];

/** Upside down, but not mirrored from left to right. */
const FLIPPED = [180, true] as const;

function turnsOf(part: Part, pins: number): Turn[] {
  if (part.kind === "potentiometer") {
    return ([0, 90, 180, 270] as const).flatMap((rotation): Turn[] => [
      [rotation, false, 0],
      [rotation, true, 0],
    ]);
  }
  if (TRANSISTORS.has(part.kind)) {
    return [
      [0, false, 0],
      [0, true, 1.5],
      [...FLIPPED, 14],
      [180, false, 16],
    ];
  }
  if (part.kind === "opamp") {
    return [
      [0, false, 0],
      [...FLIPPED, 1],
      [0, true, 12],
      [180, false, 13],
    ];
  }
  if (part.kind === "transformer") {
    return [
      [0, false, 0],
      [0, true, 1],
    ];
  }
  if (part.kind === "switch") {
    return ([0, 90, 180, 270] as const).flatMap((rotation): Turn[] => [
      [rotation, false, rotation === 180 ? 6 : 0],
      [rotation, true, rotation === 180 ? 6 : 0],
    ]);
  }
  if (pins === 2) return ([0, 90, 180, 270] as const).map((rotation): Turn => [rotation, false, 0]);
  return [
    [0, false, 0],
    [0, true, 10],
  ];
}

/** How much worse a mark looks that does not point down to ground or up to a supply. */
function costOfMark(nets: Nets, node: string, out: GridPoint): number {
  if (!nets.isGround(node) && !nets.isSupply(node)) return 0;
  const isLow = nets.isGround(node) || nets.isNegative(node);
  const down = isLow ? out.y : -out.y;
  if (down > 0) return 0;
  return down < 0 ? 30 : 7;
}

/** The source of a supply stands upright with its label above, a negative one as well. */
const costInSource = (nets: Nets, node: string, { y }: GridPoint): number =>
  y === (nets.isGround(node) ? 1 : -1) ? 0 : 10;

const DIFFERENCE = 0.04;

/** Whether the ends of a part with two pins lie as the current and the signal go. */
function costOfDirection(part: Part, nets: Nets, pins: PlacedPin[], names: string[]): number {
  const [a, b] = pins;
  if (!a || !b || pins.length !== 2) return 0;
  const [first = "", second = ""] = names.map((name) => part.nodes[name] ?? "");
  const fall = nets.heightOf(first) - nets.heightOf(second);
  if (a.x === b.x) {
    const isRight = fall === 0 || fall > 0 === a.y < b.y;
    const flat = Math.abs(fall) < DIFFERENCE && !nets.isRail(first) && !nets.isRail(second) ? 6 : 0;
    return flat + (isRight ? 0 : 10);
  }
  if (nets.isRail(first) || nets.isRail(second)) return 0;
  const step = nets.levelOf(second) - nets.levelOf(first);
  const isRight = step === 0 || step > 0 === a.x < b.x;
  return (Math.abs(fall) < DIFFERENCE ? 0 : Math.min(6, 12 * Math.abs(fall))) + (isRight ? 0 : 5);
}

/** `probed` are the pins that have a current probe. */
export function itemOf(part: Part, nets: Nets, probed: string[]): Item {
  const component: SchematicComponent = {
    ...{ id: "", kind: part.kind, name: part.name, values: part.values },
    ...{ at: { x: 0, y: 0 }, rotation: 0, mirrored: false },
  };
  const { pins } = shapeOf(component);
  const levels = pins
    .map(({ name }) => part.nodes[name] ?? "")
    .filter((node) => !nets.isRail(node))
    .map((node) => nets.levelOf(node));
  const level = levels.length > 0 ? levels.reduce((sum, one) => sum + one, 0) / levels.length : 0;
  const poses = turnsOf(part, pins.length).map(([rotation, mirrored, cost]) =>
    poseOf(part, nets, { ...component, rotation, mirrored }, cost, probed),
  );
  return { part, poses, level };
}

function poseOf(
  part: Part,
  nets: Nets,
  component: SchematicComponent,
  turn: number,
  probed: string[],
): Pose {
  const shape = shapeOf(component);
  const zero = { ...component, at: { x: 0, y: 0 } };
  const { left, top, right, bottom } = shape.body;
  const corners = [
    { x: left, y: top },
    { x: right, y: bottom },
  ];
  const body = boxAround(corners.map((corner) => toDrawing(corner, zero)));
  const pins: PlacedPin[] = [];
  const rails: Rail[] = [];
  let cost = turn;
  for (const { name, at } of shape.pins) {
    const node = part.nodes[name] ?? "";
    const place = toDrawing(at, zero);
    const out = toDrawing(wayOut(shape, at), zero);
    if (nets.isRail(node)) {
      rails.push({ node, isGround: nets.isGround(node), at: place, out });
      cost += nets.supplies.has(part) ? costInSource(nets, node, out) : costOfMark(nets, node, out);
    }
    const [net, id] = [nets.numberOf(node), nets.idOf(node)];
    pins.push({ ...place, net, node: id, outX: out.x, outY: out.y });
  }
  const marks = marksOf(rails, body);
  const joined = marks.flatMap(({ name, at, stub }) =>
    [...stub, at].map((point) => ({ ...point, node: nets.idOf(name) })),
  );
  const names = shape.pins.map(({ name }) => name);
  cost += costOfDirection(part, nets, pins, names);
  const places = pins.map((pin, index) => ({ ...pin, isAlone: probed.includes(names[index] ?? "") }));
  return {
    ...{ rotation: component.rotation, mirrored: component.mirrored, pins, marks, cost },
    points: [...places, ...joined],
    hard: [body, ...marks.flatMap(boxesOfMark)],
    soft: wordBoxes(component),
  };
}
