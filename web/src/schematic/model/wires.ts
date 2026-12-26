/** Straight pieces of wire: joining, cutting and routing them. */

import type { GridPoint, SchematicWire } from "../../contracts";
import { isHorizontal, keyOf, onWire, samePoint } from "./geometry";

export type Piece = Pick<SchematicWire, "from" | "to">;

/** `count` ids with a letter in front that are not in use. */
export function freshIds(letter: string, count: number, used: Iterable<{ id: string }>): string[] {
  const taken = new Set([...used].map(({ id }) => id));
  const ids: string[] = [];
  for (let number = 1; ids.length < count; number++) {
    if (!taken.has(`${letter}${number}`)) ids.push(`${letter}${number}`);
  }
  return ids;
}

/** One or two pieces from a point to another, at first along one direction. */
export function elbow(from: GridPoint, to: GridPoint, first: "x" | "y"): Piece[] {
  const corner = first === "x" ? { x: to.x, y: from.y } : { x: from.x, y: to.y };
  return [
    { from, to: corner },
    { from: corner, to },
  ].filter((piece) => !samePoint(piece.from, piece.to));
}

/** What a new wire should not touch, because touching connects. */
export interface Obstacles {
  /** Pins and ends of wires. */
  points: GridPoint[];
  wires: SchematicWire[];
}

/** How far a wire goes aside when the straight ways are taken. */
const DETOURS = [2, -2, 3, -3, 5, -5];

/** Each corner in turn, without pieces of no length. */
function through(points: GridPoint[]): Piece[] {
  return points
    .slice(1)
    .map((to, index) => ({ from: points[index] ?? to, to }))
    .filter(({ from, to }) => !samePoint(from, to));
}

function detours(from: GridPoint, to: GridPoint): Piece[][] {
  const sides = [from.x + to.x, from.y + to.y].map((sum) => Math.round(sum / 2));
  const [middleX = 0, middleY = 0] = sides;
  return DETOURS.flatMap((aside) => [
    through([from, { x: from.x + aside, y: from.y }, { x: from.x + aside, y: to.y }, to]),
    through([from, { x: from.x, y: from.y + aside }, { x: to.x, y: from.y + aside }, to]),
    through([
      from,
      { x: from.x + aside, y: from.y },
      { x: from.x + aside, y: middleY + aside },
      { x: to.x, y: middleY + aside },
      to,
    ]),
    through([
      from,
      { x: from.x, y: from.y + aside },
      { x: middleX + aside, y: from.y + aside },
      { x: middleX + aside, y: to.y },
      to,
    ]),
  ]);
}

/** A way from a point to another that touches as little else as it can. */
export function route(
  from: GridPoint,
  to: GridPoint,
  first: "x" | "y",
  { points, wires }: Obstacles,
): Piece[] {
  const isEnd = (point: GridPoint) => samePoint(point, from) || samePoint(point, to);
  const foreign = points.filter((point) => !isEnd(point));
  const cost = (pieces: Piece[]) => {
    const touched = foreign.filter((point) =>
      pieces.some((piece) => onWire({ id: "", ...piece }, point)),
    );
    const corners = pieces.map((piece) => piece.to).filter((point) => !isEnd(point));
    const joined = corners.filter((corner) => wires.some((wire) => onWire(wire, corner)));
    return touched.length + joined.length;
  };
  const ways = [elbow(from, to, first), elbow(from, to, first === "x" ? "y" : "x")];
  let best = ways[0] ?? [];
  let least = cost(best);
  for (const way of least === 0 ? [] : [...ways, ...detours(from, to)]) {
    const price = cost(way);
    if (price >= least) continue;
    [best, least] = [way, price];
  }
  return best;
}

interface Span {
  start: number;
  end: number;
  ids: string[];
}

const spanOf = (wire: SchematicWire): Span => {
  const [a, b] = isHorizontal(wire) ? [wire.from.x, wire.to.x] : [wire.from.y, wire.to.y];
  return { start: Math.min(a, b), end: Math.max(a, b), ids: [wire.id] };
};

/** Joins spans on one line that overlap or touch. */
function union(spans: Span[]): Span[] {
  const joined: Span[] = [];
  for (const span of spans.sort((a, b) => a.start - b.start)) {
    const last = joined.at(-1);
    if (last && span.start <= last.end) {
      last.end = Math.max(last.end, span.end);
      last.ids.push(...span.ids);
    } else {
      joined.push({ ...span, ids: [...span.ids] });
    }
  }
  return joined;
}

/**
 * Wires without overlaps, each as long as possible. They are cut where another
 * wire ends on them, so that what was connected stays connected and wires that
 * only cross stay apart.
 */
export function tidyWires(wires: SchematicWire[]): SchematicWire[] {
  const real = wires.filter(({ from, to }) => !samePoint(from, to));
  const joints = findJoints(real);
  const used = new Set<string>();
  const result: SchematicWire[] = [];
  const unnamed: Piece[] = [];
  for (const line of linesOf(real)) {
    for (const { ids, piece } of cutLine(line, joints)) {
      // Pieces keep an id, so that a selection survives.
      const id = ids.find((one) => !used.has(one));
      if (id === undefined) {
        unnamed.push(piece);
      } else {
        used.add(id);
        result.push({ id, ...piece });
      }
    }
  }
  const fresh = freshIds("w", unnamed.length, [...real, ...result]);
  return [...result, ...unnamed.map((piece, index) => ({ id: fresh[index] ?? "", ...piece }))];
}

/** Wires by the straight line on which they lie. */
function linesOf(wires: SchematicWire[]): SchematicWire[][] {
  const lines = new Map<string, SchematicWire[]>();
  for (const wire of wires) {
    const line = isHorizontal(wire) ? `y${wire.from.y}` : `x${wire.from.x}`;
    lines.set(line, [...(lines.get(line) ?? []), wire]);
  }
  return [...lines.values()];
}

/** The pieces of one line between joints, with the ids of the wires they came from. */
function cutLine(line: SchematicWire[], joints: Set<string>): { ids: string[]; piece: Piece }[] {
  const [sample] = line;
  if (!sample) return [];
  const at = (place: number): GridPoint =>
    isHorizontal(sample) ? { x: place, y: sample.from.y } : { x: sample.from.x, y: place };
  return union(line.map(spanOf)).flatMap(({ start, end, ids }) => {
    const cuts = [start];
    for (let place = start + 1; place < end; place++) {
      if (joints.has(keyOf(at(place)))) cuts.push(place);
    }
    return cuts.map((cut, index) => ({
      ids,
      piece: { from: at(cut), to: at(cuts[index + 1] ?? end) },
    }));
  });
}

/** Ends of wires that lie on a wire of the other direction. */
function findJoints(wires: SchematicWire[]): Set<string> {
  const joints = new Set<string>();
  for (const wire of wires) {
    for (const end of [wire.from, wire.to]) {
      const flat = isHorizontal(wire);
      if (wires.some((other) => isHorizontal(other) !== flat && onWire(other, end))) {
        joints.add(keyOf(end));
      }
    }
  }
  return joints;
}

/** Takes the piece between two points out of every wire that has both. */
export function cutBetween(wires: SchematicWire[], a: GridPoint, b: GridPoint): SchematicWire[] {
  return wires.flatMap((wire) => {
    if (samePoint(a, b) || !onWire(wire, a) || !onWire(wire, b)) return [wire];
    const distance = ({ x, y }: GridPoint) => Math.abs(x - wire.from.x) + Math.abs(y - wire.from.y);
    const [near, far] = distance(a) < distance(b) ? [a, b] : [b, a];
    return [
      { ...wire, to: near },
      { ...wire, id: `${wire.id}_`, from: far },
    ].filter(({ from, to }) => !samePoint(from, to));
  });
}

/** Adds pieces to a drawing's wires and joins what overlaps. */
export function addPieces(wires: SchematicWire[], pieces: Piece[]): SchematicWire[] {
  const ids = freshIds("w", pieces.length, wires);
  return tidyWires([
    ...wires,
    ...pieces.map((piece, index) => ({ id: ids[index] ?? "", ...piece })),
  ]);
}
