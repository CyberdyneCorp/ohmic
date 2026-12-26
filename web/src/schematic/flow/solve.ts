/**
 * The current in every piece of wire, from the currents into the pins.
 *
 * In a tree there is one answer: a piece carries what the pins behind it take.
 * In a loop the drawing leaves it open, so every piece gets the same resistance
 * for its length, as real wires have. The answer is linear in the pin currents,
 * so it is found once as weights and holds for all times.
 */

export interface Edge {
  /** The names of its ends. Positive currents flow from `from` to `to`. */
  from: string;
  to: string;
  length: number;
}

/** How much of the current of each pin an edge carries. */
export type Weights = Map<number, number>;

/** A current that enters the wires at a point. */
export interface Inflow {
  at: string;
  pin: number;
  sign: 1 | -1;
}

/** Below this a weight is a rounding error. */
const NOTHING = 1e-9;

function add(to: Weights, from: Weights, factor: number): void {
  for (const [pin, weight] of from) {
    const sum = (to.get(pin) ?? 0) + factor * weight;
    if (Math.abs(sum) < NOTHING) to.delete(pin);
    else to.set(pin, sum);
  }
}

class Network<E extends Edge> {
  readonly weights = new Map<E, Weights>();
  readonly inflows = new Map<string, Weights>();
  /** The edges at each point that have no weights yet. */
  readonly open = new Map<string, Set<E>>();

  constructor(edges: readonly E[], inflows: readonly Inflow[]) {
    for (const edge of edges) {
      this.weights.set(edge, new Map());
      // A piece from a point to itself carries nothing.
      if (edge.from === edge.to) continue;
      for (const end of [edge.from, edge.to]) this.#openAt(end).add(edge);
    }
    for (const { at, pin, sign } of inflows) {
      const known = this.inflows.get(at) ?? new Map<number, number>();
      add(known, new Map([[pin, sign]]), 1);
      this.inflows.set(at, known);
    }
  }

  #openAt(point: string): Set<E> {
    const known = this.open.get(point) ?? new Set();
    this.open.set(point, known);
    return known;
  }

  /** The points in groups that are connected. */
  islands(): string[][] {
    const seen = new Set<string>();
    const found: string[][] = [];
    for (const start of this.open.keys()) {
      if (!seen.has(start)) found.push(this.#islandFrom(start, seen));
    }
    return found;
  }

  #islandFrom(start: string, seen: Set<string>): string[] {
    const island = [start];
    seen.add(start);
    // It grows while it is read.
    for (const point of island) {
      const ends = [...(this.open.get(point) ?? [])].flatMap(({ from, to }) => [from, to]);
      for (const end of ends) {
        if (seen.has(end)) continue;
        seen.add(end);
        island.push(end);
      }
    }
    return island;
  }

  /** Takes ends away that hang on one edge, until only loops are left. */
  trim(island: readonly string[], root: string): void {
    const ends = island.filter((point) => this.#isEnd(point, root));
    for (const end of ends) {
      const [edge] = this.open.get(end) ?? [];
      if (!edge) continue;
      const other = edge.from === end ? edge.to : edge.from;
      const inflow = this.inflows.get(end) ?? new Map<number, number>();
      add(this.weights.get(edge)!, inflow, edge.from === end ? 1 : -1);
      const beyond = this.inflows.get(other) ?? new Map<number, number>();
      add(beyond, inflow, 1);
      this.inflows.set(other, beyond);
      this.open.get(end)?.delete(edge);
      this.open.get(other)?.delete(edge);
      if (this.#isEnd(other, root)) ends.push(other);
    }
  }

  #isEnd(point: string, root: string): boolean {
    return point !== root && this.open.get(point)?.size === 1;
  }

  /** Kirchhoff's laws for the loops that are left. */
  balance(island: readonly string[], root: string): void {
    const points = island.filter((point) => point !== root && (this.open.get(point)?.size ?? 0) > 0);
    if (points.length === 0) return;
    const edges = new Set(points.flatMap((point) => [...(this.open.get(point) ?? [])]));
    const rows = new Map(points.map((point, row) => [point, row]));
    const fed = points.filter((point) => (this.inflows.get(point)?.size ?? 0) > 0);
    const potentials = solveDense(conductances(edges, rows), fed.map((point) => rows.get(point)!));
    const at = (point: string, column: number) => {
      const row = rows.get(point);
      return row === undefined ? 0 : (potentials[row]?.[column] ?? 0);
    };
    for (const edge of edges) {
      const weights = this.weights.get(edge)!;
      fed.forEach((point, column) => {
        const share = (at(edge.from, column) - at(edge.to, column)) / edge.length;
        add(weights, this.inflows.get(point)!, share);
      });
    }
  }
}

function conductances(edges: Iterable<Edge>, rows: ReadonlyMap<string, number>): number[][] {
  const matrix = Array.from(rows, () => new Array<number>(rows.size).fill(0));
  for (const { from, to, length } of edges) {
    const [a, b] = [rows.get(from), rows.get(to)];
    if (a !== undefined) matrix[a]![a]! += 1 / length;
    if (b !== undefined) matrix[b]![b]! += 1 / length;
    if (a !== undefined && b !== undefined) {
      matrix[a]![b]! -= 1 / length;
      matrix[b]![a]! -= 1 / length;
    }
  }
  return matrix;
}

/**
 * Solves a symmetric, positive definite system, which needs no pivoting. Each
 * column of the answer belongs to an inflow of 1 at one of the `fed` rows.
 */
function solveDense(matrix: number[][], fed: readonly number[]): number[][] {
  const size = matrix.length;
  const right = matrix.map((_, row) => fed.map((one) => Number(one === row)));
  const subtract = (row: number[], from: number[], factor: number, start: number) => {
    for (let column = start; column < row.length; column++) row[column]! -= factor * from[column]!;
  };
  for (let pivot = 0; pivot < size; pivot++) {
    for (let row = pivot + 1; row < size; row++) {
      const factor = matrix[row]![pivot]! / matrix[pivot]![pivot]!;
      if (factor === 0) continue;
      subtract(matrix[row]!, matrix[pivot]!, factor, pivot);
      subtract(right[row]!, right[pivot]!, factor, 0);
    }
  }
  for (let row = size - 1; row >= 0; row--) {
    for (let other = row + 1; other < size; other++) {
      subtract(right[row]!, right[other]!, matrix[row]![other]!, 0);
    }
    right[row] = right[row]!.map((value) => value / matrix[row]![row]!);
  }
  return right;
}

/**
 * The weights of every edge. What does not cancel in an island, such as the
 * supply current of an op-amp, leaves at a point that `isSink` names.
 */
export function solveCurrents<E extends Edge>(
  edges: readonly E[],
  inflows: readonly Inflow[],
  isSink: (point: string) => boolean = () => false,
): Map<E, Weights> {
  const network = new Network(edges, inflows);
  for (const island of network.islands()) {
    const hasPin = (point: string) => (network.inflows.get(point)?.size ?? 0) > 0;
    const root = island.find(isSink) ?? island.find(hasPin) ?? island[0] ?? "";
    network.trim(island, root);
    network.balance(island, root);
  }
  return network.weights;
}
