/** Lines of equal value, by marching squares. */

import { placeAt } from "./lattice";
import type { Surface } from "./surface";
import { roundUp } from "./ticks";

/** A line on the chart. A closed one ends where it begins. */
export interface Line {
  x: Float64Array;
  y: Float64Array;
}

/** A surface taken at so many places that straight lines between them look smooth. */
export interface Samples {
  surface: Surface;
  /** Samples for each step of the grid. */
  fine: number;
  width: number;
  height: number;
  values: Float64Array;
}

const FINEST = 8;
/** Squares for a whole grid, so that a large one does not make the page wait. */
const MOST = 200_000;

export function samplesOf(surface: Surface): Samples {
  const { u, v, closed } = surface.lattice;
  const cells = [u.count - 1, closed ? v.count : v.count - 1] as const;
  const fine = Math.max(1, Math.min(FINEST, Math.floor(Math.sqrt(MOST / Math.max(1, cells[0] * cells[1])))));
  const [height, width] = [cells[0] * fine + 1, cells[1] * fine + 1];
  const values = new Float64Array(width * height);
  for (let i = 0; i < height; i++) {
    for (let j = 0; j < width; j++) values[i * width + j] = surface.at(i / fine, j / fine);
  }
  return { surface, fine, width, height, values };
}

/** Which of the four sides of a square a line joins, by the corners that lie above. */
const JOINED: Record<number, [number, number][]> = {
  1: [[3, 0]],
  2: [[0, 1]],
  3: [[3, 1]],
  4: [[1, 2]],
  6: [[0, 2]],
  7: [[3, 2]],
  8: [[2, 3]],
  9: [[0, 2]],
  11: [[1, 2]],
  12: [[1, 3]],
  13: [[0, 1]],
  14: [[0, 3]],
};
/** Two opposite corners: the middle tells whether they are connected. */
const saddle = (first: boolean, middle: boolean): [number, number][] =>
  first === middle ? [[0, 1], [2, 3]] : [[3, 0], [1, 2]];

/** The pieces of the line at `level`, as pairs of the sides that they join. */
function piecesAt({ surface, width, height, values }: Samples, level: number): Map<number, number[]> {
  const { closed } = surface.lattice;
  const joined = new Map<number, number[]>();
  const add = (from: number, to: number) => joined.set(from, [...(joined.get(from) ?? []), to]);
  // Two sides for each sample: to the right, and down. A full turn ends on its first column.
  const down = (i: number, j: number) => 2 * (i * width + (closed && j === width - 1 ? 0 : j)) + 1;
  const right = (i: number, j: number) => 2 * (i * width + j);
  for (let i = 0; i < height - 1; i++) {
    for (let j = 0; j < width - 1; j++) {
      const at = i * width + j;
      const [a, b, c, d] = [values[at]!, values[at + 1]!, values[at + width + 1]!, values[at + width]!];
      if (Number.isNaN(a + b + c + d)) continue;
      const above = Number(a >= level) + 2 * Number(b >= level) + 4 * Number(c >= level) + 8 * Number(d >= level);
      if (above === 0 || above === 15) continue;
      const sides = [right(i, j), down(i, j + 1), right(i + 1, j), down(i, j)];
      const isSaddle = above === 5 || above === 10;
      const pairs = isSaddle ? saddle(above === 5, (a + b + c + d) / 4 >= level) : JOINED[above]!;
      for (const [from, to] of pairs) {
        add(sides[from]!, sides[to]!);
        add(sides[to]!, sides[from]!);
      }
    }
  }
  return joined;
}

/** Puts pieces behind each other: first the open lines from their ends, then the loops. */
function chains(joined: Map<number, number[]>): number[][] {
  const used = new Set<number>();
  const follow = (start: number): number[] => {
    const chain = [start];
    used.add(start);
    for (let side: number | undefined = start; side !== undefined; ) {
      const next: number | undefined = joined.get(side)!.find((other) => !used.has(other));
      if (next !== undefined) {
        used.add(next);
        chain.push(next);
      }
      side = next;
    }
    const isLoop = chain.length > 2 && joined.get(start)!.length > 1;
    return isLoop ? [...chain, start] : chain;
  };
  const ends = [...joined].filter(([, others]) => others.length === 1).map(([side]) => side);
  return [...ends, ...joined.keys()].flatMap((side) => (used.has(side) ? [] : [follow(side)]));
}

export function contoursAt(samples: Samples, level: number): Line[] {
  const { surface, fine, width, values } = samples;
  const pointOn = (side: number) => {
    const at = side >> 1;
    const isDown = side % 2 === 1;
    const [a, b] = [values[at]!, values[at + (isDown ? width : 1)]!];
    const share = (level - a) / (b - a);
    const [i, j] = [Math.floor(at / width), at % width];
    return placeAt(surface.lattice, (i + (isDown ? share : 0)) / fine, (j + (isDown ? 0 : share)) / fine);
  };
  return chains(piecesAt(samples, level)).map((chain) => {
    const points = chain.map(pointOn);
    return { x: Float64Array.from(points, ({ re }) => re), y: Float64Array.from(points, ({ im }) => im) };
  });
}

/** Levels around a hill. Further down they would only fill the chart. */
const MOST_LEVELS = 12;
const USUAL_LEVELS = 8;

/** Round levels from the highest value down, in steps of `chosen` or of a size that suits the values. */
export function levelsFor(values: Iterable<number>, chosen: number | null): { step: number; levels: number[] } {
  const finite = Float64Array.from(values).filter(Number.isFinite).sort();
  const [lowest = 0, highest = 0] = [finite[0], finite[finite.length - 1]];
  if (!(highest - lowest > 1e-9 * Math.max(Math.abs(lowest), Math.abs(highest)))) {
    return { step: chosen ?? 0, levels: [] };
  }
  // A few points beside the rim are far below all others.
  const usual = finite[Math.floor(finite.length / 10)]!;
  const step = chosen ?? roundUp((highest - (usual < highest ? usual : lowest)) / USUAL_LEVELS);
  const first = Math.ceil(highest / step - 1e-9) - 1;
  const count = Math.min(MOST_LEVELS, first - Math.floor(lowest / step + 1e-9));
  const levels = Array.from({ length: Math.max(0, count) }, (_, k) => Number(((first - k) * step).toPrecision(12)));
  return { step, levels };
}
