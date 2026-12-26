/**
 * Draws the wires of placed parts: for each net, the cheapest way from the wire
 * it has so far to the nearest pin that it still misses, found with A* on the
 * grid. The state is a place and a direction, so that bends have a price. Wires
 * of other nets may be crossed straight, but never touched. Afterwards each net
 * is taken away and drawn once more, as the first ones did not know the others.
 */

import type { GridPoint } from "../../contracts";
import { type Box, boxAround } from "../model/geometry";
import type { Piece } from "../model/wires";
import type { NodePoint } from "./items";
import { Heap } from "./heap";

const PRICE = { step: 10, bend: 32, crossing: 45, edge: 45, word: 28, exit: 18, beside: 6, label: 60 };
const MARGIN = 10;
/**
 * Places that a search looks at before it gives up, and labels stand for the wire. Nearly all ways are
 * found after a hundredth of this. Without an end, a pin that is walled in costs a look at the whole sheet.
 */
const MOST_LOOKS = 20_000;
const EPSILON = 1e-6;

const [FLAT, UPRIGHT] = [0, 1];
/** Right, down, left, up. */
const DX = [1, 0, -1, 0];
const DY = [0, 1, 0, -1];

export interface Terminal extends NodePoint {
  outX: number;
  outY: number;
}

export interface Sheet {
  /** What wires must not go through. */
  hard: Box[];
  /** Words, which they should not go through. */
  soft: Box[];
  /** Places that belong to a node. */
  points: NodePoint[];
}

export interface Drawn {
  pieces: Piece[];
  /** If not everything could be joined: the numbers of the groups, by the piece of net that they are in. */
  parted: number[][];
}

/** Groups of a net that wires connect. */
interface Island {
  members: number[];
  pieces: Piece[];
}

/** Adds the groups that a tree of wires touches to it, and those that these touch in turn. */
function takeTouched(tree: Set<number>, groups: number[], cells: number[][]): number[] {
  const taken: number[] = [];
  const isTouched = (index: number) =>
    !taken.includes(index) && cells[index]?.some((cell) => tree.has(cell));
  for (;;) {
    const next = groups.find(isTouched);
    if (next === undefined) return taken;
    taken.push(next);
    for (const cell of cells[next] ?? []) tree.add(cell);
  }
}

export class Router {
  readonly #left: number;
  readonly #top: number;
  readonly #width: number;
  readonly #height: number;
  readonly #blocked: Uint8Array;
  readonly #extra: Uint8Array;
  /** The node whose pin, corner or wire end lies here. */
  readonly #point: Int32Array;
  readonly #fixed: Int32Array;
  /** The nodes whose wires pass here, flat and upright. */
  readonly #wires: [Int32Array, Int32Array];
  /** The node whose pin a wire would leave here. */
  readonly #exits: Int32Array;
  readonly #cost: Float64Array;
  readonly #from: Int32Array;
  readonly #stamp: Int32Array;
  #round = 0;
  /** The places looked at so far, for `WORK` in `layout.ts`. */
  work = 0;

  constructor({ hard, soft, points }: Sheet, terminals: Terminal[]) {
    const edges = [...hard, ...points.map(({ x, y }) => ({ left: x, right: x, top: y, bottom: y }))];
    const least = (key: "left" | "top") =>
      Math.floor(edges.reduce((all, box) => Math.min(all, box[key]), 0)) - MARGIN;
    const most = (key: "right" | "bottom") =>
      Math.ceil(edges.reduce((all, box) => Math.max(all, box[key]), 0)) + MARGIN;
    [this.#left, this.#top] = [least("left"), least("top")];
    this.#width = most("right") - this.#left + 1;
    this.#height = most("bottom") - this.#top + 1;
    const cells = this.#width * this.#height;
    this.#blocked = new Uint8Array(cells);
    this.#extra = new Uint8Array(cells);
    this.#point = new Int32Array(cells);
    this.#exits = new Int32Array(cells);
    this.#wires = [new Int32Array(cells), new Int32Array(cells)];
    this.#cost = new Float64Array(cells * 4);
    this.#from = new Int32Array(cells * 4);
    this.#stamp = new Int32Array(cells * 4);
    for (const box of soft) this.#cover(box, PRICE.word);
    for (const box of hard) this.#cover(box, PRICE.edge);
    for (const box of hard) this.#block(box);
    for (const { x, y, node } of points) this.#point[this.#index(x, y)] = node;
    this.#fixed = this.#point.slice();
    for (const { x, y, outX, outY, node } of terminals) {
      this.#exits[this.#index(x + outX, y + outY)] = node;
    }
  }

  /** Draws the nets, the shortest first, and then `rounds` times each again. */
  run(nets: Terminal[][], rounds: number): Drawn[] {
    for (const [pin, other] of nets) {
      // A pin without a wire gets a label, which needs some room.
      if (pin && !other) this.#cover(roomBefore(pin), PRICE.label);
    }
    const spans = nets.map(spanOf);
    const order = nets.map((_, index) => index).sort((a, b) => (spans[a] ?? 0) - (spans[b] ?? 0));
    const results: Drawn[] = nets.map(() => ({ pieces: [], parted: [] }));
    const draw = (net: Terminal[]) => this.join(net[0]?.node ?? 0, net.map((pin) => [pin]));
    for (const index of order) results[index] = draw(nets[index] ?? []);
    for (let round = 0; round < rounds; round++) {
      // Those that found no way go first now.
      const late = (index: number) => Number(results[index]?.parted.length === 0);
      for (const index of [...order].sort((a, b) => late(a) - late(b))) {
        const net = nets[index] ?? [];
        this.#erase(results[index]?.pieces ?? []);
        results[index] = draw(net);
      }
    }
    return results;
  }

  /** Draws wires between groups of places of a node. The places of a group are connected already. */
  join(node: number, groups: GridPoint[][]): Drawn {
    const cells = groups.map((places) => places.map(({ x, y }) => this.#index(x, y)));
    const pieces: Piece[] = [];
    const islands: Island[] = [];
    let left = groups.map((_, index) => index);
    while (left.length > 0) {
      // Usually once: all groups but the first are reached from there.
      const island = this.#grow(left, cells, node);
      pieces.push(...island.pieces);
      islands.push(island);
      left = left.filter((index) => !island.members.includes(index));
    }
    return { pieces, parted: islands.length > 1 ? islands.map(({ members }) => members) : [] };
  }

  /** Draws wires from the first of these groups to every other one that it can reach. */
  #grow([start = 0, ...others]: number[], cells: number[][], node: number): Island {
    const tree = new Set(cells[start]);
    const members = [start];
    const pieces: Piece[] = [];
    let left = others;
    for (;;) {
      const touched = takeTouched(tree, left, cells);
      members.push(...touched);
      left = left.filter((index) => !touched.includes(index));
      const goals = left.flatMap((index) => cells[index] ?? []);
      const path = goals.length > 0 ? this.#search(tree, goals, node) : null;
      if (!path) return { members, pieces };
      pieces.push(...this.#lay(path, node, tree));
    }
  }

  /** Takes wires that are there already. */
  adopt(pieces: Piece[], node: number): void {
    for (const { from, to } of pieces) {
      const [a, b] = [this.#index(from.x, from.y), this.#index(to.x, to.y)];
      this.#lay([a, b], node, new Set());
    }
  }

  #index(x: number, y: number): number {
    return (y - this.#top) * this.#width + x - this.#left;
  }

  #placeOf(cell: number): GridPoint {
    return { x: (cell % this.#width) + this.#left, y: Math.floor(cell / this.#width) + this.#top };
  }

  /** Raises the price of every grid point in a box, its edge included. */
  #cover({ left, top, right, bottom }: Box, price: number): void {
    for (let y = Math.ceil(top - EPSILON); y <= bottom + EPSILON; y++) {
      for (let x = Math.ceil(left - EPSILON); x <= right + EPSILON; x++) {
        const cell = this.#index(x, y);
        this.#extra[cell] = Math.max(this.#extra[cell] ?? 0, price);
      }
    }
  }

  #block({ left, top, right, bottom }: Box): void {
    for (let y = Math.floor(top + EPSILON) + 1; y < bottom - EPSILON; y++) {
      for (let x = Math.floor(left + EPSILON) + 1; x < right - EPSILON; x++) {
        this.#blocked[this.#index(x, y)] = 1;
      }
    }
  }

  /** Whether a wire of `node` can be here at all, and pass or turn. */
  #isOpen(cell: number, node: number): boolean {
    if (this.#blocked[cell]) return false;
    const point = this.#point[cell];
    return point === 0 || point === node;
  }

  #isCrossing(cell: number, node: number): boolean {
    const [flat, upright] = [this.#wires[FLAT]?.[cell] ?? 0, this.#wires[UPRIGHT]?.[cell] ?? 0];
    return (flat !== 0 && flat !== node) || (upright !== 0 && upright !== node);
  }

  /** The cells from a wire of the net to the nearest pin, or `null`. */
  #search(tree: Set<number>, targets: number[], node: number): number[] | null {
    // Wires of others may cross a wire that is there already, where nothing can join it.
    const goals = new Set(targets.filter((cell) => !this.#isCrossing(cell, node)));
    const width = this.#width;
    const xs = targets.map((cell) => cell % width);
    const ys = targets.map((cell) => Math.floor(cell / width));
    const [minX, maxX] = [Math.min(...xs), Math.max(...xs)];
    const [minY, maxY] = [Math.min(...ys), Math.max(...ys)];
    /** The least that is still to pay from here: the steps, and the bends that no way can avoid. */
    const guess = (state: number) => {
      const cell = state >> 2;
      const x = cell % width;
      const y = Math.floor(cell / width);
      const dx = x < minX ? minX - x : x > maxX ? maxX - x : 0;
      const dy = y < minY ? minY - y : y > maxY ? maxY - y : 0;
      return PRICE.step * (Math.abs(dx) + Math.abs(dy)) + PRICE.bend * fewestBends(state & 3, dx, dy);
    };
    this.#round++;
    const heap = new Heap();
    const reach = (state: number, cost: number, from: number) => {
      if (this.#stamp[state] === this.#round && (this.#cost[state] ?? 0) <= cost) return;
      this.#stamp[state] = this.#round;
      this.#cost[state] = cost;
      this.#from[state] = from;
      heap.push(cost + guess(state), state);
    };
    for (const cell of tree) {
      if (this.#isCrossing(cell, node)) continue;
      for (let way = 0; way < 4; way++) reach(cell * 4 + way, 0, -1);
    }
    for (const end = this.work + MOST_LOOKS; heap.size > 0 && this.work < end; ) {
      const key = heap.least;
      const state = heap.pop();
      this.work++;
      const cell = state >> 2;
      const cost = this.#cost[state] ?? 0;
      if (key > cost + guess(state) + EPSILON) continue;
      if (goals.has(cell)) return this.#trace(state);
      this.#expand(state, cost, node, reach);
    }
    return null;
  }

  #expand(
    state: number,
    cost: number,
    node: number,
    reach: (state: number, cost: number, from: number) => void,
  ): void {
    const cell = state >> 2;
    const way = state & 3;
    const isStart = this.#from[state] === -1;
    const isStraight = this.#isCrossing(cell, node);
    for (let next = 0; next < 4; next++) {
      if (next !== way && (isStart || isStraight || (next + 2) % 4 === way)) continue;
      const to = cell + (DX[next] ?? 0) + (DY[next] ?? 0) * this.#width;
      const x = to % this.#width;
      const y = Math.floor(to / this.#width);
      if (x < 1 || y < 1 || x >= this.#width - 1 || y >= this.#height - 1) continue;
      const price = this.#priceOf(to, next, node);
      if (price < 0) continue;
      reach(to * 4 + next, cost + price + (next === way ? 0 : PRICE.bend), state);
    }
  }

  /** The price of a step to a cell, or -1 if a wire cannot go there. */
  #priceOf(cell: number, way: number, node: number): number {
    if (!this.#isOpen(cell, node)) return -1;
    const along = this.#wires[way % 2]?.[cell] ?? 0;
    const across = this.#wires[1 - (way % 2)]?.[cell] ?? 0;
    if (along !== 0 && along !== node) return -1;
    let price = PRICE.step + (this.#extra[cell] ?? 0);
    if (across !== 0 && across !== node) price += PRICE.crossing;
    const exit = this.#exits[cell];
    if (exit !== 0 && exit !== node) price += PRICE.exit;
    const side = way % 2 === 0 ? this.#width : 1;
    for (const beside of [cell - side, cell + side]) {
      const other = this.#wires[way % 2]?.[beside] ?? 0;
      if (other !== 0 && other !== node) price += PRICE.beside;
    }
    return price;
  }

  #trace(state: number): number[] {
    const cells: number[] = [];
    for (let at = state; at >= 0; at = this.#from[at] ?? -1) {
      const cell = at >> 2;
      if (cells.at(-1) !== cell) cells.push(cell);
    }
    return cells;
  }

  /** Puts a path on the grid and says which straight pieces it has. */
  #lay(cells: number[], node: number, tree: Set<number>): Piece[] {
    const corners = cells.filter((cell, index) => {
      const [before, after] = [cells[index - 1], cells[index + 1]];
      return before === undefined || after === undefined || cell - before !== after - cell;
    });
    for (const cell of cells) tree.add(cell);
    for (const cell of corners) this.#point[cell] = node;
    const pieces: Piece[] = [];
    corners.slice(1).forEach((to, index) => {
      const from = corners[index] ?? to;
      const [low, high] = [Math.min(from, to), Math.max(from, to)];
      const isFlat = high - low < this.#width;
      const wires = this.#wires[isFlat ? FLAT : UPRIGHT] as Int32Array;
      for (let cell = low; cell <= high; cell += isFlat ? 1 : this.#width) wires[cell] = node;
      pieces.push({ from: this.#placeOf(low), to: this.#placeOf(high) });
    });
    return pieces;
  }

  #erase(pieces: Piece[]): void {
    for (const { from, to } of pieces) {
      const isFlat = from.y === to.y;
      const wires = this.#wires[isFlat ? FLAT : UPRIGHT] as Int32Array;
      const [low, high] = [this.#index(from.x, from.y), this.#index(to.x, to.y)];
      for (let cell = low; cell <= high; cell += isFlat ? 1 : this.#width) wires[cell] = 0;
      for (const cell of [low, high]) this.#point[cell] = this.#fixed[cell] ?? 0;
    }
  }
}

/** Bends that a wire needs which goes in this direction and has to get `dx` and `dy` further. */
function fewestBends(way: number, dx: number, dy: number): number {
  const [along, aside] = way % 2 === FLAT ? [dx * (DX[way] ?? 0), dy] : [dy * (DY[way] ?? 0), dx];
  if (along < 0) return 2;
  return aside === 0 ? 0 : 1;
}

const roomBefore = ({ x, y, outX, outY }: Terminal): Box =>
  boxAround([
    { x: x + outX, y: y + outY },
    { x: x + 3 * outX, y: y + 3 * outY },
  ]);

function spanOf(pins: Terminal[]): number {
  const [xs, ys] = [pins.map(({ x }) => x), pins.map(({ y }) => y)];
  return Math.max(...xs) - Math.min(...xs) + Math.max(...ys) - Math.min(...ys);
}
