/** What is taken on a sheet, found again quickly by squares. */

import { type Box, overlap } from "../model/geometry";

const CELL = 6;
const ROW = 1 << 15;

interface Taken {
  box: Box;
  /** How bad it is to cover a unit of this. */
  weight: number;
  /** What it is, for a report. */
  name: string;
}

export class Crowd {
  readonly #cells = new Map<number, Taken[]>();

  take(box: Box, weight: number, name = ""): void {
    const taken = { box, weight, name };
    for (const key of cellsOf(box)) {
      const cell = this.#cells.get(key);
      if (cell) cell.push(taken);
      else this.#cells.set(key, [taken]);
    }
  }

  /** What it costs to cover this box. */
  cost(box: Box): number {
    let cost = 0;
    this.visit(box, (area, { weight }) => {
      cost += area * weight;
    });
    return cost;
  }

  /** Everything that shares an area with this box. */
  visit(box: Box, found: (area: number, taken: Taken) => void): void {
    const seen = new Set<Taken>();
    for (const key of cellsOf(box)) {
      for (const taken of this.#cells.get(key) ?? []) {
        if (seen.has(taken)) continue;
        seen.add(taken);
        const area = overlap(box, taken.box);
        if (area > 0) found(area, taken);
      }
    }
  }
}

function cellsOf({ left, right, top, bottom }: Box): number[] {
  const keys: number[] = [];
  for (let x = Math.floor(left / CELL); x <= Math.floor(right / CELL); x++) {
    for (let y = Math.floor(top / CELL); y <= Math.floor(bottom / CELL); y++) keys.push(x * ROW + y);
  }
  return keys;
}
