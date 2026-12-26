/** Moving parts while the wires that lead to them follow. */

import type { GridPoint, SchematicDocument, SchematicWire } from "../../contracts";
import { add, endsAt, isHorizontal, keyOf, onWire, passes, pinsOf, samePoint } from "./geometry";
import { addPieces, type Obstacles, type Piece, route } from "./wires";

const STAY: GridPoint = { x: 0, y: 0 };
const FOLLOWERS = ["label", "voltage-probe", "current-probe"];

/** The selection with the labels and probes that sit on pins of its parts. */
export function withFollowers(
  { components }: SchematicDocument,
  ids: ReadonlySet<string>,
): Set<string> {
  const moving = components.filter(({ id }) => ids.has(id));
  const places = new Set(moving.flatMap(pinsOf).map(({ at }) => keyOf(at)));
  const followers = components.filter(
    ({ kind, at }) => FOLLOWERS.includes(kind) && places.has(keyOf(at)),
  );
  return new Set([...ids, ...followers.map(({ id }) => id)]);
}

/** The state of one move: what moves, and how ends of other wires follow. */
class Move {
  readonly #by: GridPoint;
  readonly #movingWires: SchematicWire[];
  readonly #movingPins: Set<string>;
  readonly #still: SchematicWire[];
  readonly #stillPins: Set<string>;

  constructor({ components, wires }: SchematicDocument, ids: ReadonlySet<string>, by: GridPoint) {
    const keys = (chosen: boolean) =>
      components
        .filter(({ id }) => ids.has(id) === chosen)
        .flatMap(pinsOf)
        .map(({ at }) => keyOf(at));
    this.#by = by;
    this.#movingWires = wires.filter(({ id }) => ids.has(id));
    this.#still = wires.filter(({ id }) => !ids.has(id));
    this.#movingPins = new Set(keys(true));
    this.#stillPins = new Set(keys(false));
  }

  #moves(point: GridPoint): boolean {
    return (
      this.#movingPins.has(keyOf(point)) || this.#movingWires.some((wire) => onWire(wire, point))
    );
  }

  /** Whether the only wire that ends here can simply be stretched. */
  #isFree(point: GridPoint): boolean {
    const [wire, ...others] = this.#still.filter((one) => endsAt(one, point));
    if (!wire || others.length > 0 || this.#stillPins.has(keyOf(point))) return false;
    return !this.#still.some((one) => passes(one, point)) && this.#holds(wire, point, this.#by);
  }

  /** Whether everything along a wire is still on it when one end is moved. */
  #holds(wire: SchematicWire, end: GridPoint, by: GridPoint): boolean {
    const along = [
      ...[...this.#stillPins].map(pointOf),
      ...this.#still.flatMap(({ from, to }) => [from, to]),
    ].filter((point) => passes(wire, point));
    if (along.length === 0) return true;
    const isStraight = isHorizontal(wire) ? by.y === 0 : by.x === 0;
    const start = samePoint(wire.from, end) ? wire.to : wire.from;
    const next = { ...wire, from: start, to: add(end, by) };
    return isStraight && along.every((point) => onWire(next, point));
  }

  /**
   * How far the end of a wire that stays goes. A corner slides with the part,
   * so that the wires at it stay straight.
   */
  #shift(point: GridPoint): GridPoint {
    if (this.#moves(point)) return this.#isFree(point) ? this.#by : STAY;
    const here = this.#still.filter((wire) => endsAt(wire, point));
    if (!this.#isCorner(point, here)) return STAY;
    const pulled = (horizontal: boolean) =>
      here.some((wire) => {
        const end = samePoint(wire.from, point) ? wire.to : wire.from;
        return isHorizontal(wire) === horizontal && this.#moves(end) && this.#isFree(end);
      });
    const by = { x: pulled(false) ? this.#by.x : 0, y: pulled(true) ? this.#by.y : 0 };
    const other = here.find((wire) => isHorizontal(wire) !== pulled(true));
    return other && !this.#holds(other, point, by) ? STAY : by;
  }

  #isCorner(point: GridPoint, wires: SchematicWire[]): boolean {
    const [a, b, ...others] = wires;
    if (!a || !b || others.length > 0 || isHorizontal(a) === isHorizontal(b)) return false;
    if (this.#stillPins.has(keyOf(point))) return false;
    return !this.#still.some((wire) => passes(wire, point));
  }

  /** The wires that stay, with their ends where they belong now. */
  stretched(avoid: Obstacles): SchematicWire[] {
    return this.#still.flatMap((wire) => {
      const [fromShift, toShift] = [this.#shift(wire.from), this.#shift(wire.to)];
      const [from, to] = [add(wire.from, fromShift), add(wire.to, toShift)];
      if (from.x === to.x || from.y === to.y) return [{ ...wire, from, to }];
      const along = isHorizontal(wire) ? "x" : "y";
      // It leaves the end that stayed as before, and turns near the part.
      const pieces: Piece[] = this.#moves(wire.from)
        ? lead(to, from, along, avoid)
        : lead(from, to, along, avoid);
      return pieces.map((piece, index) => ({ ...piece, id: `${wire.id}${"_".repeat(index)}` }));
    });
  }

  /** New wires where parts touched something that stays. */
  bridges(avoid: Obstacles): Piece[] {
    const points = new Map<string, GridPoint>();
    const note = (point: GridPoint) => points.set(keyOf(point), point);
    for (const key of this.#movingPins) note(pointOf(key));
    for (const { from, to } of this.#movingWires) (note(from), note(to));
    for (const key of this.#stillPins) note(pointOf(key));
    for (const { from, to } of this.#still) (note(from), note(to));
    return [...points.values()]
      .filter((point) => this.#moves(point) && this.#touchesStill(point) && !this.#isFree(point))
      .flatMap((point) => {
        const to = add(point, this.#by);
        return lead(point, to, Math.abs(this.#by.x) >= Math.abs(this.#by.y) ? "x" : "y", avoid);
      });
  }

  #touchesStill(point: GridPoint): boolean {
    return this.#stillPins.has(keyOf(point)) || this.#still.some((wire) => onWire(wire, point));
  }

  moved(): SchematicWire[] {
    return this.#movingWires.map(({ id, from, to }) => ({
      id,
      from: add(from, this.#by),
      to: add(to, this.#by),
    }));
  }
}

/** Finds a way and keeps the next ones off it. */
function lead(from: GridPoint, to: GridPoint, first: "x" | "y", avoid: Obstacles): Piece[] {
  const pieces = route(from, to, first, avoid);
  avoid.points.push(...pieces.flatMap((piece) => [piece.from, piece.to]));
  avoid.wires.push(...pieces.map((piece) => ({ ...piece, id: "" })));
  return pieces;
}

function pointOf(key: string): GridPoint {
  const [x = 0, y = 0] = key.split(",").map(Number);
  return { x, y };
}

/** Moves components and wires, and keeps what they were connected to. */
export function moveItems(
  document: SchematicDocument,
  ids: ReadonlySet<string>,
  by: GridPoint,
): SchematicDocument {
  if (by.x === 0 && by.y === 0) return document;
  const chosen = withFollowers(document, ids);
  const components = document.components.map((component) =>
    chosen.has(component.id) ? { ...component, at: add(component.at, by) } : component,
  );
  const move = new Move(document, chosen, by);
  const others = [...document.wires.filter(({ id }) => !chosen.has(id)), ...move.moved()];
  const avoid: Obstacles = {
    points: [
      ...components.flatMap(pinsOf).map(({ at }) => at),
      ...others.flatMap(({ from, to }) => [from, to]),
    ],
    wires: others,
  };
  const kept = [...move.stretched(avoid), ...move.moved()];
  return { ...document, components, wires: addPieces(kept, move.bridges(avoid)) };
}
