/**
 * What lies where while parts look for their places: symbols and words by unit
 * squares, and by grid points what a wire would run into. It also estimates the
 * wire between two pins, with one or two bends and what is in its way.
 */

import type { Box } from "../model/geometry";
import type { PlacedPin, Pose } from "./items";

/** What a wire costs, in units of its length. */
export const COST = {
  bend: 3,
  /** Leaving a pin sideways, or back through its part. */
  aside: 1.5,
  /** Leaving a flat pin up or down. More than `aside`, it keeps a chain in line instead of on a staircase. */
  climb: 3,
  /** The same where parts need more room, so that it takes more to keep them in line. */
  climbOfLarge: 4,
  back: 9,
  /** For every grid point on a symbol, and on a wire of another net. */
  symbol: 7,
  wire: 1.5,
  /** For every square that symbols or words share. */
  hard: 60,
  mixed: 5,
  soft: 2.5,
  /** For a pin at the edge of another symbol, which looks as if they touched. */
  edge: 25,
  /** For pins of different nodes at one place, which would connect them. */
  short: 400,
};

/** What a part needs at its place. */
export type Room = Pick<Pose, "hard" | "soft" | "points">;

export interface Path {
  cost: number;
  /** Corners as x, y, x, y and so on. */
  corners: number[];
}

const EPSILON = 1e-6;
/** Stands for a node at a place that nothing else may share. */
const ALONE = -1;

export class Board {
  readonly #size: number;
  readonly #middle: number;
  readonly #hard: Int16Array;
  readonly #soft: Int16Array;
  /** By grid points: symbols, and estimated wires. */
  readonly #solid: Int16Array;
  readonly #wires: Int16Array;
  /** By grid points: the node there, and how many times. */
  readonly #nodes: Int32Array;
  readonly #uses: Int16Array;
  /** By grid points: symbols, with their edges. */
  readonly #edges: Int16Array;

  readonly #climb: number;

  /** `climb` is the cost of leaving a flat pin up or down. */
  constructor(parts: number, climb: number) {
    this.#climb = climb;
    this.#size = 256 + 32 * Math.ceil(Math.sqrt(parts) * 2);
    this.#middle = this.#size >> 1;
    const cells = this.#size * this.#size;
    this.#hard = new Int16Array(cells);
    this.#soft = new Int16Array(cells);
    this.#solid = new Int16Array(cells);
    this.#wires = new Int16Array(cells);
    this.#nodes = new Int32Array(cells);
    this.#uses = new Int16Array(cells);
    this.#edges = new Int16Array(cells);
  }

  /** Whether everything near this place lies on the board. */
  holds(x: number, y: number): boolean {
    const most = this.#middle - 40;
    return Math.abs(x) < most && Math.abs(y) < most;
  }

  stamp({ hard, soft, points }: Room, x: number, y: number, by: 1 | -1): void {
    for (const point of points) {
      const at = this.#index(x + point.x, y + point.y);
      const uses = (this.#uses[at] ?? 0) + by;
      this.#uses[at] = uses;
      if (uses === 0) this.#nodes[at] = 0;
      else if (by > 0) this.#nodes[at] = point.isAlone ? ALONE : point.node;
    }
    for (const box of hard) {
      this.#squares(box, x, y, (at) => {
        this.#hard[at] = (this.#hard[at] ?? 0) + by;
      });
      this.#inside(box, x, y, (at) => {
        this.#solid[at] = (this.#solid[at] ?? 0) + by;
      });
      this.#within(box, x, y, (at) => {
        this.#edges[at] = (this.#edges[at] ?? 0) + by;
      });
    }
    for (const box of soft) {
      this.#squares(box, x, y, (at) => {
        this.#soft[at] = (this.#soft[at] ?? 0) + by;
      });
    }
  }

  /** What it costs to put something here, but not more than about `limit`. */
  overlap({ hard, soft, points }: Room, x: number, y: number, limit: number): number {
    let cost = 0;
    for (const point of points) {
      const at = this.#index(x + point.x, y + point.y);
      if (this.#uses[at] === 0) cost += (this.#edges[at] ?? 0) * COST.edge;
      else if (this.#nodes[at] !== point.node || point.isAlone) cost += COST.short;
      cost += (this.#solid[at] ?? 0) * COST.hard;
    }
    if (cost > limit) return cost;
    for (const box of hard) {
      this.#squares(box, x, y, (at) => {
        cost += (this.#hard[at] ?? 0) * COST.hard + (this.#soft[at] ?? 0) * COST.mixed;
      });
      if (cost > limit) return cost;
      this.#within(box, x, y, (at) => {
        const isOwn = points.some((point) => this.#index(x + point.x, y + point.y) === at);
        if (this.#uses[at] !== 0 && !isOwn) cost += COST.edge;
      });
      this.#inside(box, x, y, (at) => {
        cost += (this.#wires[at] ?? 0) * COST.symbol;
      });
    }
    for (const box of soft) {
      this.#squares(box, x, y, (at) => {
        cost += (this.#hard[at] ?? 0) * COST.mixed + (this.#soft[at] ?? 0) * COST.soft;
      });
      this.#inside(box, x, y, (at) => {
        cost += (this.#wires[at] ?? 0) * COST.wire;
      });
    }
    return cost;
  }

  /** Adds an estimated wire to the board, or takes it away. */
  stampPath({ corners }: Path, by: 1 | -1): void {
    for (let index = 0; index + 3 < corners.length; index += 2) {
      const [x = 0, y = 0, x2 = 0, y2 = 0] = corners.slice(index, index + 4);
      const [stepX, stepY] = [Math.sign(x2 - x), Math.sign(y2 - y)];
      const length = Math.abs(x2 - x) + Math.abs(y2 - y);
      for (let step = 0; step < length; step++) {
        const at = this.#index(x + step * stepX, y + step * stepY);
        this.#wires[at] = (this.#wires[at] ?? 0) + by;
      }
    }
  }

  /**
   * The cheapest simple wire between two pins at their places. If none costs less
   * than `limit`, the cost is only known not to be less.
   */
  connect(
    a: PlacedPin,
    ax: number,
    ay: number,
    b: PlacedPin,
    bx: number,
    by: number,
    limit = Number.POSITIVE_INFINITY,
  ): Path {
    const [dx, dy] = [bx - ax, by - ay];
    // Pins that touch are connected, but a little wire shows it better.
    if (dx === 0 && dy === 0) return { cost: 2.5, corners: [] };
    let best: Path = { cost: limit, corners: [] };
    const attempt = (corners: number[]) => {
      const cost = this.#costOf(a, b, corners, best.cost);
      if (cost < best.cost) best = { cost, corners };
    };
    if (dy === 0 || dx === 0) {
      attempt([ax, ay, bx, by]);
      if (best.cost > Math.abs(dx + dy) + COST.bend) {
        for (const aside of [-3, 3]) {
          attempt(
            dy === 0
              ? [ax, ay, ax, ay + aside, bx, by + aside, bx, by]
              : [ax, ay, ax + aside, ay, bx + aside, by, bx, by],
          );
        }
      }
      return best;
    }
    attempt([ax, ay, bx, ay, bx, by]);
    attempt([ax, ay, ax, by, bx, by]);
    if (Math.abs(dx) > 1) {
      const middle = ax + Math.round(dx / 2);
      attempt([ax, ay, middle, ay, middle, by, bx, by]);
    }
    if (Math.abs(dy) > 1) {
      const middle = ay + Math.round(dy / 2);
      attempt([ax, ay, ax, middle, bx, middle, bx, by]);
    }
    return best;
  }

  #costOf(a: PlacedPin, b: PlacedPin, corners: number[], limit: number): number {
    const last = corners.length - 2;
    const at = (index: number) => corners[index] ?? 0;
    let cost = COST.bend * (last / 2 - 1);
    cost += this.#exitCost(a, at(2) - at(0), at(3) - at(1));
    cost += this.#exitCost(b, at(last - 2) - at(last), at(last - 1) - at(last + 1));
    for (let index = 0; index < last; index += 2) {
      cost += Math.abs(at(index + 2) - at(index)) + Math.abs(at(index + 3) - at(index + 1));
    }
    if (cost >= limit) return cost;
    for (let index = 0; index < last; index += 2) {
      const [x, y] = [at(index), at(index + 1)];
      const [lengthX, lengthY] = [at(index + 2) - x, at(index + 3) - y];
      const [stepX, stepY] = [Math.sign(lengthX), Math.sign(lengthY)];
      const length = Math.abs(lengthX) + Math.abs(lengthY);
      const isLast = index + 2 === last;
      let place = this.#index(x, y);
      const step = stepX + stepY * this.#size;
      for (let count = 1; count <= length; count++) {
        place += step;
        if (isLast && count === length) break;
        cost += (this.#solid[place] ?? 0) * COST.symbol + (this.#wires[place] ?? 0) * COST.wire;
        if (this.#uses[place] !== 0 && this.#nodes[place] !== a.node) cost += COST.symbol;
      }
    }
    return cost;
  }

  #exitCost({ outX, outY }: PlacedPin, dx: number, dy: number): number {
    const along = Math.sign(dx) * outX + Math.sign(dy) * outY;
    if (along !== 0) return along > 0 ? 0 : COST.back;
    return outX === 0 ? COST.aside : this.#climb;
  }

  #index(x: number, y: number): number {
    return (y + this.#middle) * this.#size + x + this.#middle;
  }

  #squares({ left, top, right, bottom }: Box, x: number, y: number, visit: (at: number) => void): void {
    const toX = Math.ceil(right - EPSILON);
    const toY = Math.ceil(bottom - EPSILON);
    for (let row = Math.floor(top + EPSILON); row < toY; row++) {
      let at = this.#index(x + Math.floor(left + EPSILON), y + row);
      for (let column = Math.floor(left + EPSILON); column < toX; column++) visit(at++);
    }
  }

  /** The grid points within a box and on its edge. */
  #within({ left, top, right, bottom }: Box, x: number, y: number, visit: (at: number) => void): void {
    const [fromX, toX] = [Math.ceil(left - EPSILON), Math.floor(right + EPSILON)];
    for (let row = Math.ceil(top - EPSILON); row <= bottom + EPSILON; row++) {
      let at = this.#index(x + fromX, y + row);
      for (let column = fromX; column <= toX; column++) visit(at++);
    }
  }

  /** The grid points within a box, but not those on its edge. */
  #inside({ left, top, right, bottom }: Box, x: number, y: number, visit: (at: number) => void): void {
    const fromX = Math.floor(left + EPSILON) + 1;
    const toX = Math.ceil(right - EPSILON);
    const toY = Math.ceil(bottom - EPSILON);
    for (let row = Math.floor(top + EPSILON) + 1; row < toY; row++) {
      let at = this.#index(x + fromX, y + row);
      for (let column = fromX; column < toX; column++) visit(at++);
    }
  }
}
