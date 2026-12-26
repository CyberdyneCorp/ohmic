/** From a drawing to the tracks on which charges move, and what each one carries. */

import type { GridPoint } from "../../contracts";
import { type PlacedPin, keyOf, onWire, pinsOf, toDrawing } from "../model/geometry";
import { nameKeyOf } from "../model/connectivity";
import type { Circuit } from "../model/netlist";
import { type Terminal, terminalsOf } from "./pins";
import { skeletonOf } from "./skeleton";
import { type Edge, type Inflow, solveCurrents, type Weights } from "./solve";

/** Units of a symbol for a grid step. */
const UNIT = 10;

/** A line without branches. The same current flows everywhere on it. */
export interface Track {
  /** In grid steps. A closed one ends where it starts. */
  path: GridPoint[];
  length: number;
  isClosed: boolean;
  /** From and to where nothing is drawn, as distances from the start. */
  gaps: [number, number][];
  /** By index in `Plan.pins`. Positive currents flow along the path. */
  weights: Weights;
}

export interface Plan {
  /** The terminals of each pin that carries current. */
  pins: Terminal[][];
  tracks: Track[];
}

export interface Piece extends Edge {
  path: GridPoint[];
  gap?: readonly [number, number];
}

const distance = (a: GridPoint, b: GridPoint): number => Math.hypot(a.x - b.x, a.y - b.y);

export function lengthOf(path: readonly GridPoint[]): number {
  let sum = 0;
  for (let at = 1; at < path.length; at++) sum += distance(path[at - 1]!, path[at]!);
  return sum;
}

const piece = (from: string, to: string, path: GridPoint[], gap?: Piece["gap"]): Piece => ({
  ...{ from, to, path, length: lengthOf(path) },
  ...(gap ? { gap } : {}),
});

/** Every wire, cut where something touches it. */
function wirePieces({ document: { wires } }: Circuit, pins: readonly PlacedPin[]): Piece[] {
  const points = new Map<string, GridPoint>();
  for (const { at } of pins) points.set(keyOf(at), at);
  for (const { from, to } of wires) points.set(keyOf(from), from).set(keyOf(to), to);
  return wires.flatMap((wire) => {
    const on = [...points.values()]
      .filter((point) => onWire(wire, point))
      .sort((a, b) => distance(wire.from, a) - distance(wire.from, b));
    return on.slice(1).map((to, at) => piece(keyOf(on[at]!), keyOf(to), [on[at]!, to]));
  });
}

/** Grounds, and labels of one name, are one point where current leaves the sheet and comes back. */
function namePieces(pins: readonly PlacedPin[]): Piece[] {
  return pins.flatMap((pin) => {
    const name = nameKeyOf(pin);
    if (!name) return [];
    const { component, at } = pin;
    const inside = component.kind === "ground" ? { x: 0, y: 0.7 } : { x: 0.6, y: 0 };
    return [piece(keyOf(at), name, [at, toDrawing(inside, component)])];
  });
}

/** The pieces inside the symbols, by component. */
function partPieces({ document: { components } }: Circuit): Piece[][] {
  return components.map((component) => {
    const places = new Map(pinsOf(component).map(({ pin, at }) => [pin, keyOf(at)]));
    const end = (name: string) => places.get(name) ?? `${component.id} ${name}`;
    return skeletonOf(component.kind).map(({ from, to, path, gap }) => {
      const placed = path.map(({ x, y }) => toDrawing({ x: x / UNIT, y: y / UNIT }, component));
      return piece(end(from), end(to), placed, gap);
    });
  });
}

const GROUND = "name:0";
/** Where the pieces of an op-amp end, inside of it. */
const isInside = (point: string): boolean => point.includes(" *");

/** Every piece that carries current, with its weights. */
export function readPieces(circuit: Circuit): { pins: Terminal[][]; pieces: Map<Piece, Weights> } {
  const { components } = circuit.document;
  const placed = components.flatMap(pinsOf);
  const live = placed
    .map((pin) => ({ at: keyOf(pin.at), pin, terminals: terminalsOf(pin.component, pin.pin) }))
    .filter(({ terminals }) => terminals.length > 0);
  // What enters a part leaves the wires.
  const leaving = live.map(({ at }, pin): Inflow => ({ at, pin, sign: -1 }));
  // Only the op-amp has connections with ground that are not drawn.
  const hasHidden = components.some(({ kind }) => kind === "opamp");
  const wires = [...wirePieces(circuit, placed), ...namePieces(placed)];
  const solved = solveCurrents<Piece>(wires, leaving, (point) => hasHidden && point === GROUND);
  const entering = new Map<string, Inflow[]>(components.map(({ id }) => [id, []]));
  live.forEach(({ at, pin }, index) => {
    entering.get(pin.component.id)?.push({ at, pin: index, sign: 1 });
  });
  partPieces(circuit).forEach((pieces, index) => {
    const { id = "", kind } = components[index] ?? {};
    const isSink = kind === "opamp" ? isInside : undefined;
    const inside = solveCurrents(pieces, entering.get(id) ?? [], isSink);
    for (const [one, weights] of inside) solved.set(one, weights);
  });
  for (const [one, weights] of solved) if (weights.size === 0) solved.delete(one);
  return { pins: live.map(({ terminals }) => terminals), pieces: solved };
}

export function planOf(circuit: Circuit): Plan {
  const { pins, pieces } = readPieces(circuit);
  return { pins, tracks: joinPieces(pieces) };
}

/** One piece of a track, and whether the track runs against it. */
interface Step {
  piece: Piece;
  isBack: boolean;
}

/** Puts pieces behind each other wherever exactly two meet. */
function joinPieces(pieces: ReadonlyMap<Piece, Weights>): Track[] {
  const at = new Map<string, Piece[]>();
  for (const one of pieces.keys()) {
    for (const end of [one.from, one.to]) at.set(end, [...(at.get(end) ?? []), one]);
  }
  const passes = (point: string) => !point.startsWith("name:") && at.get(point)?.length === 2;
  const used = new Set<Piece>();
  const walk = (first: Piece, isBack: boolean): Step[] => {
    const steps: Step[] = [];
    for (let next: Step | null = { piece: first, isBack }; next; ) {
      steps.push(next);
      used.add(next.piece);
      const end: string = next.isBack ? next.piece.from : next.piece.to;
      const other: Piece | undefined = passes(end)
        ? at.get(end)?.find((one) => !used.has(one))
        : undefined;
      next = other ? { piece: other, isBack: other.to === end } : null;
    }
    return steps;
  };
  const tracks: Track[] = [];
  const start = (one: Piece, isBack: boolean) =>
    used.has(one) || tracks.push(trackOf(walk(one, isBack), pieces));
  for (const one of pieces.keys()) if (!passes(one.from)) start(one, false);
  for (const one of pieces.keys()) if (!passes(one.to)) start(one, true);
  // Only closed loops are left.
  for (const one of pieces.keys()) start(one, false);
  return tracks;
}

function trackOf(steps: readonly Step[], pieces: ReadonlyMap<Piece, Weights>): Track {
  const path: GridPoint[] = [];
  const gaps: [number, number][] = [];
  let length = 0;
  for (const { piece: one, isBack } of steps) {
    const points = isBack ? [...one.path].reverse() : one.path;
    if (one.gap) {
      const [from, to] = one.gap;
      const sides = [from, to].map((index) => lengthOf(one.path.slice(0, index + 1)));
      const [near = 0, far = 0] = isBack ? sides.map((side) => one.length - side).reverse() : sides;
      gaps.push([length + near, length + far]);
    }
    path.push(...(path.length > 0 ? points.slice(1) : points));
    length += one.length;
  }
  const [first] = steps;
  const sign = first?.isBack ? -1 : 1;
  const weights = new Map([...pieces.get(first!.piece)!].map(([pin, weight]) => [pin, sign * weight]));
  return { path, length, isClosed: isLoop(steps), gaps, weights };
}

function isLoop(steps: readonly Step[]): boolean {
  const [first, last] = [steps[0]!, steps.at(-1)!];
  const start = first.isBack ? first.piece.to : first.piece.from;
  const end = last.isBack ? last.piece.from : last.piece.to;
  return start === end;
}
