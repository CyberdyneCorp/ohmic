/**
 * Finds places for parts that are connected. Parts are added one by one along
 * the signal, each at the best of many places in line with the pins that it is
 * connected to. Then each is taken away and put back a few times, and rows and
 * columns move together or apart. The cost counts the length and the bends of
 * the wires, what they would cross, overlaps, and how unusual a part is turned.
 */

import { type Box, overlap } from "../model/geometry";
import { Board, COST, type Path, type Room } from "./board";
import { Heap } from "./heap";
import type { Item, PlacedPin, Pose } from "./items";

export interface Spot {
  pose: Pose;
  x: number;
  y: number;
}

/** Small numbers that look random, the same every time. */
export function randomNumbers(seed: number): () => number {
  let state = (seed + 1) * 2_654_435_761;
  return () => {
    state = (Math.imul(state ^ (state >>> 15), 2_246_822_519) + 0x9e37_79b9) >>> 0;
    return state / 2 ** 32;
  };
}

interface Candidate extends Spot {
  /** By how much its cost counts more. */
  noise: number;
}

interface PinAt {
  /** The level of the item that it belongs to. */
  level: number;
  pin: PlacedPin;
  x: number;
  y: number;
}

/** Places around a pin: in line with it, and aside. */
function offsets(steps: number[], aside: number[]): [number, number][] {
  return [
    [0, 0],
    ...steps.flatMap((by): [number, number][] => [[by, 0], [-by, 0], [0, by], [0, -by]]),
    ...aside.flatMap((x) => aside.map((y): [number, number] => [x, y])),
  ];
}

const MANY = offsets([1, 2, 3, 4, 5, 6, 7, 8, 10, 12], [-7, -4, -2, 2, 4, 7]);
const FEW = offsets([2, 3, 4, 5, 6, 8, 11], [-4, 4]);
const NEAR = [-2, -1, 0, 1, 2].flatMap((x) => [-2, -1, 0, 1, 2].map((y): [number, number] => [x, y]));
/** Pins of a net that are tried as neighbours. */
const MOST_NEIGHBOURS = 4;
/** The most that it costs to lie at the wrong side of a part that the signal reaches earlier or later. */
const BACKWARDS = 5;

export interface Style {
  /** Whether there is so much to draw that fewer places are tried. */
  isLarge: boolean;
  /** Whether words need their room as much as symbols, and all have some more. */
  isRoomy: boolean;
}

const MORE = 0.8;

/** Every other drawing may climb, for circuits that find no room in line. The better one is kept. */
function climbFor(seed: number, isLarge: boolean): number {
  if (isLarge) return COST.climbOfLarge;
  return seed % 2 === 0 ? COST.climb : COST.aside;
}

function roomy({ hard, soft, points }: Pose): Room {
  const all = [...hard, ...soft];
  return { hard: all, soft: all.map(wider), points };
}

/** Mostly the grid points in the boxes, which all are looked at. */
const sizeOf = ({ hard, soft, points }: Room): number =>
  [...hard, ...soft].reduce(
    (sum, { left, right, top, bottom }) => sum + (right - left + 1) * (bottom - top + 1),
    points.length * points.length,
  );

const wider = ({ left, top, right, bottom }: Box): Box => ({
  ...{ left: left - MORE, right: right + MORE },
  ...{ top: top - MORE, bottom: bottom + MORE },
});

export class Placement {
  readonly #items: Item[];
  readonly #board: Board;
  readonly #spots: (Spot | null)[];
  /** The items at each net. */
  readonly #members: number[][];
  readonly #paths: Path[][];
  readonly #random: () => number;
  /** How far a cost may be off, so that other drawings are tried as well. */
  #noise = 0;
  readonly #rooms = new Map<Pose, Room>();
  /** What a look at a place costs, by the room that it needs. */
  readonly #sizes = new Map<Pose, number>();
  #work = 0;
  /** Then fewer places are tried, and rows and columns stay. */
  readonly #isLarge: boolean;

  constructor(items: Item[], nets: number, seed: number, { isLarge, isRoomy }: Style) {
    this.#items = items;
    this.#board = new Board(items.length, climbFor(seed, isLarge));
    this.#spots = items.map(() => null);
    this.#random = randomNumbers(seed);
    this.#isLarge = isLarge;
    for (const pose of items.flatMap(({ poses }) => poses)) {
      const room = isRoomy ? roomy(pose) : pose;
      this.#rooms.set(pose, room);
      this.#sizes.set(pose, sizeOf(room));
    }
    this.#members = Array.from({ length: nets }, () => []);
    this.#paths = Array.from({ length: nets }, () => []);
    items.forEach(({ poses }, index) => {
      for (const net of new Set(poses[0]?.pins.map((pin) => pin.net))) {
        if (net >= 0) this.#members[net]?.push(index);
      }
    });
  }

  /** Places everything. `order` lists the items as the signal reaches them. */
  run(order: number[], passes: number, noise: number): Spot[] {
    this.#noise = noise;
    this.#grow(order);
    for (let pass = 0; pass < passes; pass++) {
      this.#noise = noise * (1 - (pass + 1) / passes);
      for (const index of this.#shuffled(order)) this.#improve(index);
      if (pass >= passes - 2 && !this.#isLarge) this.#shiftAll();
    }
    return this.spots;
  }

  /** Looks for other places for the items near these boxes. */
  repair(boxes: Box[]): Spot[] {
    this.#noise = 0.3;
    const near = this.#spots.flatMap((spot, index) => {
      const own = spot ? boxesAt(spot, [...spot.pose.hard, ...spot.pose.soft]) : [];
      return own.some((box) => boxes.some((other) => overlap(box, wider(other)) > 0)) ? [index] : [];
    });
    for (const index of this.#shuffled(near)) this.#improve(index);
    return this.spots;
  }

  get spots(): Spot[] {
    return this.#spots.map((spot, index) => {
      const [pose] = this.#items[index]?.poses ?? [];
      if (!pose) throw new Error("a part has no pose");
      return spot ?? { pose, x: 0, y: 0 };
    });
  }

  /** The grid points looked at since the last time that somebody asked. */
  takeWork(): number {
    const work = this.#work;
    this.#work = 0;
    return work;
  }

  get cost(): number {
    let cost = 0;
    this.#spots.forEach((spot, index) => {
      if (!spot) return;
      const { pose, x, y } = spot;
      this.#stamp(index, -1);
      cost += pose.cost + this.#board.overlap(this.#roomOf(pose), x, y, Number.POSITIVE_INFINITY) / 2;
      this.#stamp(index, 1);
    });
    for (const paths of this.#paths) for (const path of paths) cost += path.cost;
    return cost;
  }

  #roomOf(pose: Pose): Room {
    return this.#rooms.get(pose) ?? pose;
  }

  #shuffled(order: number[]): number[] {
    const keyed = order.map((index) => ({ index, key: this.#random() }));
    return keyed.sort((a, b) => a.key - b.key).map(({ index }) => index);
  }

  /** The next item is the one with the most wires to those that have a place. */
  #grow(order: number[]): void {
    const left = [...order];
    while (left.length > 0) {
      let next = 0;
      let most = -1;
      left.forEach((index, position) => {
        const count = this.#netsOf(index).filter((net) => this.#isStarted(net)).length;
        const score = count - position * 0.02;
        if (count > 0 && score > most) [next, most] = [position, score];
      });
      const [index = 0] = left.splice(next, 1);
      this.#put(index, this.#best(index, null));
    }
  }

  #isStarted(net: number): boolean {
    return this.#members[net]?.some((index) => this.#spots[index]) ?? false;
  }

  #netsOf(index: number): number[] {
    const pins = this.#items[index]?.poses[0]?.pins ?? [];
    return [...new Set(pins.map(({ net }) => net))].filter((net) => net >= 0);
  }

  #stamp(index: number, by: 1 | -1): void {
    const spot = this.#spots[index];
    if (spot) this.#board.stamp(this.#roomOf(spot.pose), spot.x, spot.y, by);
  }

  #put(index: number, spot: Spot): void {
    this.#spots[index] = spot;
    this.#stamp(index, 1);
    for (const net of this.#netsOf(index)) this.#connect(net);
  }

  #lift(index: number): Spot | null {
    const spot = this.#spots[index] ?? null;
    this.#stamp(index, -1);
    this.#spots[index] = null;
    for (const net of this.#netsOf(index)) this.#connect(net);
    return spot;
  }

  #improve(index: number): void {
    const spot = this.#lift(index);
    this.#put(index, this.#best(index, spot));
  }

  /** The pins of a net that have a place. */
  #pinsAt(net: number): PinAt[] {
    return (this.#members[net] ?? []).flatMap((index) => {
      const spot = this.#spots[index];
      if (!spot) return [];
      const pins = spot.pose.pins.filter((pin) => pin.net === net);
      const level = this.#items[index]?.level ?? 0;
      return pins.map((pin) => ({ pin, level, x: spot.x + pin.x, y: spot.y + pin.y }));
    });
  }

  /** Estimates the wires of a net again: a shortest tree over its pins. */
  #connect(net: number): void {
    const old = this.#paths[net] ?? [];
    for (const path of old) this.#board.stampPath(path, -1);
    const [first, ...others] = this.#pinsAt(net);
    const paths: Path[] = [];
    if (first) {
      const best = others.map((to) => this.#between(first, to));
      while (others.length > 0) {
        let nearest = 0;
        best.forEach(({ cost }, index) => {
          if (cost < (best[nearest]?.cost ?? 0)) nearest = index;
        });
        const [joined] = others.splice(nearest, 1);
        const [path] = best.splice(nearest, 1);
        if (!joined || !path) break;
        paths.push(path);
        others.forEach((to, index) => {
          const least = best[index]?.cost ?? 0;
          const way = this.#between(joined, to, least);
          if (way.cost < least) best[index] = way;
        });
      }
    }
    for (const path of paths) this.#board.stampPath(path, 1);
    this.#paths[net] = paths;
  }

  #between(a: PinAt, b: PinAt, limit?: number): Path {
    return this.#board.connect(a.pin, a.x, a.y, b.pin, b.x, b.y, limit);
  }

  /**
   * The best place for an item that has none. `old` is where it was. Places are
   * tried in the order of the least that they can cost, until no better one can
   * follow.
   */
  #best(index: number, old: Spot | null): Spot {
    const { poses, level } = this.#items[index] as Item;
    const others = new Map(this.#netsOf(index).map((net) => [net, this.#pinsAt(net)]));
    const [heap, places] = [new Heap(), [] as Candidate[]];
    for (const pose of poses) {
      const seen = new Set<number>();
      const aims = aimsOf(pose, others);
      const attempt = (x: number, y: number) => {
        const key = x * 8192 + y;
        if (seen.has(key) || !this.#board.holds(x, y)) return;
        seen.add(key);
        const noise = 1 + this.#noise * this.#random();
        heap.push((pose.cost + leastLength(aims, x, y)) * noise, places.length);
        places.push({ pose, x, y, noise });
      };
      if (old) for (const [x, y] of NEAR) attempt(old.x + x, old.y + y);
      this.#places(pose, others, attempt);
    }
    // Places that are looked at closely.
    const most = this.#isLarge ? 40 : 150;
    let best: Spot | null = null;
    let least = Number.POSITIVE_INFINITY;
    for (let count = 0; count < most && heap.size > 0 && heap.least < least; count++) {
      const { pose, x, y, noise } = places[heap.pop()] as Candidate;
      const cost = this.#costAt(pose, x, y, level, others, least / noise) * noise;
      if (cost < least) [best, least] = [{ pose, x, y }, cost];
    }
    if (best) return best;
    const [pose] = [...poses].sort((a, b) => a.cost - b.cost);
    return { pose: pose ?? (poses[0] as Pose), x: 0, y: 0 };
  }

  #places(pose: Pose, others: Map<number, PinAt[]>, attempt: (x: number, y: number) => void): void {
    const [offsets, most] = this.#isLarge ? [FEW, 2] : [MANY, MOST_NEIGHBOURS];
    for (const pin of pose.pins) {
      const neighbours = others.get(pin.net) ?? [];
      const start = neighbours.length > most ? Math.floor(this.#random() * neighbours.length) : 0;
      for (let count = 0; count < Math.min(most, neighbours.length); count++) {
        const near = neighbours[(start + count) % neighbours.length] as PinAt;
        for (const [x, y] of offsets) attempt(near.x + x - pin.x, near.y + y - pin.y);
      }
    }
  }

  #costAt(
    pose: Pose,
    x: number,
    y: number,
    level: number,
    others: Map<number, PinAt[]>,
    limit: number,
  ): number {
    let cost = pose.cost;
    this.#work += this.#sizes.get(pose) ?? 1;
    cost += this.#board.overlap(this.#roomOf(pose), x, y, limit - cost);
    const { pins } = pose;
    for (let index = 0; index < pins.length && cost < limit; index++) {
      const pin = pins[index] as PlacedPin;
      if (pin.net < 0) continue;
      const here: PinAt = { pin, level, x: x + pin.x, y: y + pin.y };
      let least = Number.POSITIVE_INFINITY;
      for (const other of others.get(pin.net) ?? []) {
        const ahead = Math.sign(other.level - level) * (here.x - other.x);
        if (ahead > 1) cost += Math.min(BACKWARDS, ahead);
        // The bare length is the least that it can cost.
        if (Math.abs(other.x - here.x) + Math.abs(other.y - here.y) >= least) continue;
        least = Math.min(least, this.#between(here, other, least).cost);
      }
      for (let before = 0; before < index; before++) {
        const own = pins[before] as PlacedPin;
        if (own.net !== pin.net) continue;
        least = Math.min(least, this.#between(here, { pin: own, level, x: x + own.x, y: y + own.y }).cost);
      }
      if (least < Number.POSITIVE_INFINITY) cost += least;
    }
    return cost;
  }

  /** Moves everything beyond a line, where that makes the drawing better. */
  #shiftAll(): void {
    for (const axis of ["x", "y"] as const) {
      const places = new Set(this.#spots.flatMap((spot) => (spot ? [middleOf(spot, axis)] : [])));
      for (const line of [...places].sort((a, b) => a - b).slice(1)) {
        let cost = this.cost;
        for (const by of [-3, -2, -1, 1, 2]) {
          this.#shift(axis, line, by);
          const next = this.cost;
          if (next < cost - 0.01) cost = next;
          else this.#shift(axis, line + by, -by, line);
        }
      }
    }
  }

  /** `from` keeps apart what was moved from what only lies beyond the line now. */
  #shift(axis: "x" | "y", line: number, by: number, from?: number): void {
    const moved = from === undefined ? this.#beyond(axis, line) : this.#moved;
    this.#moved = moved;
    const nets = new Set<number>();
    for (const index of moved) {
      const spot = this.#spots[index];
      if (!spot) continue;
      this.#stamp(index, -1);
      this.#spots[index] = { ...spot, [axis]: spot[axis] + by };
      this.#stamp(index, 1);
      for (const net of this.#netsOf(index)) nets.add(net);
    }
    for (const net of nets) this.#connect(net);
  }

  #moved: number[] = [];

  #beyond(axis: "x" | "y", line: number): number[] {
    return this.#spots.flatMap((spot, index) => (spot && middleOf(spot, axis) >= line ? [index] : []));
  }
}

/** The pins that each pin of a pose has wires to, as x, y, x, y from the pin. */
type Aims = number[][];

function aimsOf({ pins }: Pose, others: Map<number, PinAt[]>): Aims {
  return pins.flatMap((pin) => {
    const near = others.get(pin.net) ?? [];
    return near.length > 0 ? [near.flatMap(({ x, y }) => [x - pin.x, y - pin.y])] : [];
  });
}

/** The wires of an item at a place are at least as long as this. It runs very often. */
function leastLength(aims: Aims, x: number, y: number): number {
  let sum = 0;
  for (const aim of aims) {
    let least = Number.POSITIVE_INFINITY;
    for (let index = 0; index < aim.length; index += 2) {
      const dx = Math.abs((aim[index] as number) - x);
      const dy = Math.abs((aim[index + 1] as number) - y);
      const length = dx > 0 && dy > 0 ? dx + dy + COST.bend : dx + dy;
      if (length < least) least = length;
    }
    sum += least;
  }
  return sum;
}

function middleOf({ pose, x, y }: Spot, axis: "x" | "y"): number {
  const [body] = pose.hard;
  if (!body) return axis === "x" ? x : y;
  return axis === "x" ? x + (body.left + body.right) / 2 : y + (body.top + body.bottom) / 2;
}

/** The boxes of an item at its place. */
export const boxesAt = ({ x, y }: Spot, boxes: Box[]): Box[] =>
  boxes.map(({ left, top, right, bottom }) => ({
    ...{ left: left + x, top: top + y },
    ...{ right: right + x, bottom: bottom + y },
  }));
