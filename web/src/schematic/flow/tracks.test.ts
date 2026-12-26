import { describe, expect, test } from "vitest";
import type { SchematicDocument } from "../../contracts";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { DOWN, ground, label, part, UP, voltage } from "../examples/draw";
import { CATALOGUE } from "../model/catalogue";
import { newComponent } from "../model/edit";
import { keyOf, pinsOf } from "../model/geometry";
import { readCircuit } from "../model/netlist";
import { drawing } from "../model/testing";
import { skeletonOf } from "./skeleton";
import { type Edge, solveCurrents } from "./solve";
import { livePins, type Piece, readPieces, tracksOf } from "./tracks";

/** The current in each piece, with the current into pins such as `r1 0`. */
function flows(document: SchematicDocument, currents: Record<string, number>) {
  const circuit = readCircuit(document);
  const pieces = readPieces(circuit);
  const into = livePins(circuit).map(({ terminals }) =>
    terminals.reduce((sum, [element, index]) => sum + (currents[`${element} ${index}`] ?? 0), 0),
  );
  const at = (piece: Piece) =>
    [...pieces.get(piece)!].reduce((sum, [pin, weight]) => sum + weight * into[pin]!, 0);
  return [...pieces.keys()].map((piece) => ({ piece, current: at(piece) }));
}

/** The current from one point to another one beside it. */
function between(found: ReturnType<typeof flows>, from: string, to: string): number {
  const one = found.find(({ piece }) => piece.from === from && piece.to === to);
  if (one) return one.current;
  const back = found.find(({ piece }) => piece.from === to && piece.to === from);
  return back ? -back.current : 0;
}

const loop = drawing(
  [
    part("voltage-source", "V1", 0, 0, {}),
    part("resistor", "R1", 6, 0),
    part("resistor", "R2", 16, 0, {}, DOWN),
    ground(0, 4),
  ],
  [
    [0, 0, 6, 0],
    [10, 0, 16, 0],
    [0, 4, 16, 4],
  ],
);

describe("wires", () => {
  test("a loop without branches is one closed track", () => {
    const tracks = tracksOf(readCircuit(loop));
    expect(tracks).toHaveLength(1);
    expect(tracks[0]?.isClosed).toBe(true);
    // Four wires and three parts of four steps; the zigzags are longer.
    expect(tracks[0]?.length).toBeGreaterThan(6 + 6 + 16 + 12);
    expect(tracks[0]?.path[0]).toEqual(tracks[0]?.path.at(-1));
  });

  test("a tree has the sum of what is behind each piece", () => {
    const comb = drawing(
      [1, 2, 3].map((n) => part("resistor", `R${n}`, 4 * n, 0, {}, DOWN)),
      [
        [0, 0, 12, 0],
        [4, 4, 12, 4],
        // Nothing hangs on this end.
        [4, 0, 4, -3],
      ],
    );
    const currents = { "r1 0": 1, "r2 0": 2, "r3 0": -3, "r1 1": -1, "r2 1": -2, "r3 1": 3 };
    const found = flows(comb, currents);
    expect(between(found, "4,0", "8,0")).toBeCloseTo(-1);
    expect(between(found, "8,0", "12,0")).toBeCloseTo(-3);
    expect(between(found, "4,4", "8,4")).toBeCloseTo(1);
    expect(between(found, "0,0", "4,0")).toBe(0);
    expect(between(found, "4,-3", "4,0")).toBe(0);
  });

  test("a loop of wire shares the current by length", () => {
    const ring = drawing(
      [part("resistor", "R1", 0, 0, {}, { rotation: 180 }), part("resistor", "R2", 6, 0)],
      [
        [0, 0, 6, 0],
        [0, 0, 0, 3, 6, 3, 6, 0],
      ],
    );
    const found = flows(ring, { "r1 0": -1, "r2 0": 1 });
    // 6 steps beside 12: two thirds take the short way.
    expect(between(found, "0,0", "6,0")).toBeCloseTo(2 / 3);
    expect(between(found, "0,0", "0,3")).toBeCloseTo(1 / 3);
    expect(between(found, "0,3", "6,3")).toBeCloseTo(1 / 3);
  });

  test("labels of one name and grounds carry the current from place to place", () => {
    const apart = drawing([
      part("voltage-source", "V1", 0, 0, {}, DOWN),
      label("a", 0, 0),
      ground(0, 4),
      part("resistor", "R1", 10, 0, {}, DOWN),
      label("A", 10, 0),
      ground(10, 4),
    ]);
    const found = flows(apart, { "v1 0": -2, "v1 1": 2, "r1 0": 2, "r1 1": -2 });
    expect(between(found, "0,0", "name:a")).toBeCloseTo(2);
    expect(between(found, "10,0", "name:a")).toBeCloseTo(-2);
    expect(between(found, "10,4", "name:0")).toBeCloseTo(2);
    const tracks = tracksOf(readCircuit(apart));
    expect(tracks.map(({ isClosed }) => isClosed)).toEqual([false, false]);
  });

  test("wires on top of each other are one wire", () => {
    const twice = { ...loop, wires: loop.wires.flatMap((wire) => [wire, { ...wire, id: `${wire.id} again` }]) };
    expect(tracksOf(readCircuit(twice))).toEqual(tracksOf(readCircuit(loop)));
  });

  test("what the drawing does not show is connected at a name, or nobody knows where", () => {
    const parts = [
      part("voltage-source", "V1", 0, 0, {}, DOWN),
      part("resistor", "R1", 6, 0),
      part("resistor", "R2", 16, 0, {}, DOWN),
      ground(0, 4),
    ];
    const wires = [
      [0, 0, 6, 0],
      [10, 0, 16, 0],
      [0, 4, 16, 4],
    ];
    const pieces = (document: SchematicDocument, at: string) => {
      const circuit = readCircuit(document);
      const open = new Set(circuit.nets.filter(({ wires: [wire] }) => keyOf(wire!.from) === at));
      expect(open.size).toBe(1);
      const live = livePins(circuit);
      const currents: Record<string, number> = { "R1 b": -5, "R2 a": 1 };
      const into = live.map(({ pin }) => currents[`${pin.component.name} ${pin.pin}`] ?? 0);
      const found = readPieces(circuit, open);
      return (from: string, to: string) => {
        const one = [...found].find(([piece]) => piece.from === from && piece.to === to);
        return one && [...one[1]].reduce((sum, [pin, weight]) => sum + weight * into[pin]!, 0);
      };
    };
    const named = pieces(drawing([...parts, label("out", 13, 0)], wires), "10,0");
    expect(named("10,0", "13,0")).toBeCloseTo(5);
    expect(named("13,0", "16,0")).toBeCloseTo(1);
    expect(named("13,0", "name:out")).toBeCloseTo(4);
    expect(pieces(drawing(parts, wires), "10,0")("10,0", "16,0")).toBeUndefined();
  });

  test("a label alone and a probe carry nothing", () => {
    const named = { ...loop, components: [...loop.components, ...drawing([label("x", 3, 0), voltage(12, 0)]).components.map((one) => ({ ...one, id: `more ${one.id}` }))] };
    expect(tracksOf(readCircuit(named))).toHaveLength(1);
  });

  test("wires that only cross stay apart", () => {
    const cross = drawing(
      [
        part("resistor", "R1", 0, 4),
        part("resistor", "R2", 12, 4),
        part("resistor", "R3", 8, 0, {}, UP),
        part("resistor", "R4", 8, 8, {}, DOWN),
      ],
      [
        [4, 4, 12, 4],
        [8, 0, 8, 8],
      ],
    );
    const found = flows(cross, { "r1 1": -1, "r2 0": 1, "r3 0": -5, "r4 0": 5 });
    expect(between(found, "4,4", "12,4")).toBeCloseTo(1);
    expect(between(found, "8,0", "8,8")).toBeCloseTo(5);
  });
});

test("the supply current of an op-amp comes from ground", () => {
  const follower = drawing(
    [part("opamp", "X1", 0, 0), part("resistor", "R1", 10, 1, {}, DOWN), ground(10, 5)],
    [
      [5, 1, 10, 1],
      [0, 0, 0, -3, 5, -3, 5, 1],
    ],
  );
  const found = flows(follower, { "x1 2": -1e-3, "r1 0": 1e-3, "r1 1": -1e-3 });
  expect(between(found, "10,5", "name:0")).toBeCloseTo(1e-3, 9);
  const tracks = tracksOf(readCircuit(follower));
  expect(tracks.some(({ path }) => path.some(({ x, y }) => x === 2.8 && y === 1))).toBe(true);
});

describe("symbols", () => {
  test.each(CATALOGUE.map(({ kind }) => kind))("the lines of a %s join its pins", (kind) => {
    const component = { ...newComponent(kind), name: "R1", at: { x: 0, y: 0 }, rotation: 0 as const, mirrored: false };
    const places = new Map(pinsOf(component).map(({ pin, at }) => [pin, at]));
    const points = new Map<string, { x: number; y: number }>();
    for (const { from, to, path } of skeletonOf(kind)) {
      for (const [name, point] of [
        [from, path[0]!],
        [to, path.at(-1)!],
      ] as const) {
        const pin = places.get(name);
        if (!name.startsWith("*")) expect(pin, name).toBeDefined();
        const expected = pin ? { x: pin.x * 10, y: pin.y * 10 } : (points.get(name) ?? point);
        points.set(name, expected);
        expect([point.x, point.y]).toEqual([expected.x + 0, expected.y + 0]);
      }
    }
  });

  test("a transistor carries the base current to the emitter", () => {
    const alone = drawing([part("npn", "Q1", 0, 0)]);
    const found = flows(alone, { "q1 0": 100, "q1 1": 1, "q1 2": -101 });
    const [collector, emitter, base] = found.map(({ current }) => current);
    expect([collector, emitter, base]).toEqual([
      expect.closeTo(100),
      expect.closeTo(101),
      expect.closeTo(1),
    ]);
  });
});

test("the current at every point cancels, in any network", () => {
  // The same pseudo-random networks every time.
  let seed = 7;
  const random = (below: number) => (seed = (seed * 48271) % 2147483647) % below;
  for (let round = 0; round < 50; round++) {
    const size = 2 + random(12);
    const edges: Edge[] = Array.from({ length: size - 1 + random(8) }, (_, index) => ({
      from: `${index < size - 1 ? index + 1 : random(size)}`,
      to: `${index < size - 1 ? random(index + 1) : random(size)}`,
      length: 1 + random(9),
    }));
    const inflows = Array.from({ length: 1 + random(5) }, (_, pin) => ({ at: `${random(size)}`, pin, sign: 1 as const }));
    const solved = solveCurrents(edges, inflows);
    // Any currents that add up to nothing.
    const currents = inflows.map(() => random(100) - 50);
    currents[0]! -= currents.reduce((a, b) => a + b, 0);
    const sums = new Map<string, number>();
    const add = (at: string, by: number) => sums.set(at, (sums.get(at) ?? 0) + by);
    inflows.forEach(({ at }, pin) => add(at, currents[pin]!));
    for (const [{ from, to }, weights] of solved) {
      const current = [...weights].reduce((sum, [pin, weight]) => sum + weight * currents[pin]!, 0);
      add(from, -current);
      add(to, current);
    }
    for (const sum of sums.values()) expect(Math.abs(sum)).toBeLessThan(1e-9);
  }
});

test("every example has tracks", () => {
  for (const { document } of SCHEMATIC_EXAMPLES) {
    const circuit = readCircuit(document);
    const [pins, tracks] = [livePins(circuit), tracksOf(circuit)];
    expect(tracks.length).toBeGreaterThan(0);
    for (const { weights } of tracks) for (const pin of weights.keys()) expect(pins[pin]).toBeDefined();
  }
});
