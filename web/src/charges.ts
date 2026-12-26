/** Charges that move along lines: how fast they are, and where. For the drawing and the page. */

interface Point {
  x: number;
  y: number;
}

/** A line without branches, in grid steps. */
export interface Line {
  /** A closed one ends where it starts. */
  path: readonly Point[];
  length: number;
  isClosed: boolean;
  /** From and to where nothing is drawn, as distances from the start. */
  gaps: readonly (readonly [number, number])[];
}

/** How the speed on the screen follows the current. The true one is in proportion. */
export const SCALES = [
  { name: "even", title: "Even speeds", power: 0.2 },
  { name: "wide", title: "Wider speeds", power: 0.5 },
  { name: "true", title: "True speeds", power: 1 },
] as const;

export type ScaleName = (typeof SCALES)[number]["name"];

/** Grid steps in a second for the reference current. */
const PACE = 3.6;
/** Times the pace. Faster charges would seem to run backwards. */
const FASTEST = 2.5;
/** Below this share of the reference, a current is a rounding error or a leak. */
export const LEAST = 1e-7;

/**
 * Grid steps in a second, with the sign of the current. With the power 0.2,
 * ten times the current looks 1.6 times as fast, and a millionth of the largest
 * current still creeps.
 */
export function speedOf(current: number, reference: number, power: number): number {
  const share = reference > 0 ? Math.abs(current) / reference : 0;
  if (!(share > 0)) return 0;
  const fade = Math.min(share / LEAST, 1);
  return Math.sign(current) * PACE * fade * Math.min(share ** power, FASTEST);
}

/** Charges that hardly move are faint: from 0.25 to 1. */
export const strengthOf = (speed: number): number =>
  0.25 + 0.75 * Math.min(Math.abs(speed) / (0.2 * PACE), 1);

/** Grid steps between two charges, as nearly as the length of the track allows. */
const SPACING = 1.9;
/** Grid steps over which a charge grows at the start of a track and shrinks at its end. */
const EDGE = 0.45;

export type Visit = (x: number, y: number, size: number) => void;

/** The charges of one line. They move by what is added, so they never jump. */
export class Row {
  readonly line: Line;
  readonly spacing: number;
  readonly count: number;
  /** The distance of the first charge from the start, below `spacing`. */
  #offset: number;

  constructor(line: Line, share = 0) {
    this.line = line;
    this.count = Math.max(1, Math.round(line.length / SPACING));
    this.spacing = line.length / this.count;
    this.#offset = share * this.spacing;
  }

  /** The offset as a share of the spacing, to go on with after a change of the drawing. */
  get share(): number {
    return this.#offset / this.spacing;
  }

  move(by: number): void {
    const next = (this.#offset + by) % this.spacing;
    this.#offset = next < 0 ? next + this.spacing : next;
  }

  /** Calls `visit` with the place and the size, up to 1, of each charge. */
  place(visit: Visit): void {
    const { path, length } = this.line;
    let corner = 1;
    let passed = 0;
    for (let index = 0; index < this.count; index++) {
      const along = this.#offset + index * this.spacing;
      const size = this.#sizeAt(along, length);
      let step = distance(path[corner - 1]!, path[corner]!);
      while (passed + step < along && corner < path.length - 1) {
        passed += step;
        corner++;
        step = distance(path[corner - 1]!, path[corner]!);
      }
      if (size <= 0) continue;
      const [from, to] = [path[corner - 1]!, path[corner]!];
      const share = step > 0 ? Math.min((along - passed) / step, 1) : 0;
      visit(from.x + (to.x - from.x) * share, from.y + (to.y - from.y) * share, size);
    }
  }

  #sizeAt(along: number, length: number): number {
    const { isClosed, gaps } = this.line;
    // How far a charge is from where it must have vanished.
    let room = isClosed ? EDGE : Math.min(along, length - along);
    for (const [from, to] of gaps) room = Math.min(room, Math.max(from - along, along - to));
    return Math.min(Math.max(room / EDGE, 0), 1);
  }
}

const distance = (a: Point, b: Point): number => Math.hypot(a.x - b.x, a.y - b.y);

export function lengthOf(path: readonly Point[]): number {
  let sum = 0;
  for (let at = 1; at < path.length; at++) sum += distance(path[at - 1]!, path[at]!);
  return sum;
}
