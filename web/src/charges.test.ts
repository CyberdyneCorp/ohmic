import { describe, expect, test } from "vitest";
import { type Line, Row, speedOf } from "./charges";

/** A square of 4 by 4 steps. */
const square: Line = {
  path: [
    { x: 0, y: 0 },
    { x: 4, y: 0 },
    { x: 4, y: 4 },
    { x: 0, y: 4 },
    { x: 0, y: 0 },
  ],
  length: 16,
  isClosed: true,
  gaps: [],
};
const open: Line = { ...square, isClosed: false };

type Dot = [x: number, y: number, size: number];
const dots = (row: Row): Dot[] => {
  const found: Dot[] = [];
  row.place((x, y, size) => found.push([x, y, size]));
  return found;
};
/** How far along the square a place is. */
const along = ([x, y]: Dot): number => (y === 0 ? x : x === 4 ? 4 + y : y === 4 ? 12 - x : 16 - y);

describe("charges", () => {
  test("keep the same distance along the track, also round corners", () => {
    const row = new Row(square);
    for (let frame = 0; frame < 100; frame++) {
      row.move(0.137);
      const places = dots(row).map(along).sort((a, b) => a - b);
      expect(places).toHaveLength(row.count);
      const gaps = places.map((place, at) => (places[(at + 1) % places.length]! - place + 16) % 16);
      for (const gap of gaps) expect(gap).toBeCloseTo(row.spacing, 6);
    }
  });

  test("never jump, whatever the speed does", () => {
    const row = new Row(square);
    let before = dots(row).map(along);
    for (const by of [0.3, -0.5, 0, 0.9, -0.9, 0.01, 0.6]) {
      row.move(by);
      const now = dots(row).map(along);
      for (const place of now) {
        const nearest = Math.min(...before.map((one) => Math.abs(((place - one + 24) % 16) - 8)));
        expect(nearest).toBeLessThanOrEqual(Math.abs(by) + 1e-9);
      }
      before = now;
    }
  });

  test("grow from nothing and shrink to nothing at ends and gaps", () => {
    const row = new Row({ ...open, gaps: [[5, 5.5]] });
    let last = new Map<number, number>();
    for (let frame = 0; frame < 400; frame++) {
      row.move(0.02);
      const now = new Map(dots(row).map((dot) => [along(dot), dot[2]]));
      for (const [place, size] of now) {
        expect(place > 5 && place < 5.5).toBe(false);
        const [near] = [...last].filter(([one]) => Math.abs(place - one - 0.02) < 1e-6);
        if (frame === 0) continue;
        // In one frame the size changes a little only.
        expect(Math.abs(size - (near?.[1] ?? 0))).toBeLessThan(0.05);
      }
      last = now;
    }
  });
});

describe("speed", () => {
  test("a base current still creeps beside the current of a supply", () => {
    const [base, supply] = [speedOf(1e-6, 1, 0.2), speedOf(1, 1, 0.2)];
    expect(base).toBeGreaterThan(0.2);
    expect(supply / base).toBeGreaterThan(10);
    expect(speedOf(-1, 1, 0.2)).toBe(-supply);
  });

  test("grows with the current and stays below what an eye can follow", () => {
    for (const power of [0.2, 0.5, 1]) {
      const speeds = [0, 1e-9, 1e-7, 1e-5, 1e-3, 0.1, 1].map((share) => speedOf(share, 1, power));
      expect([...speeds].sort((a, b) => a - b)).toEqual(speeds);
      // Less than half of a spacing in a frame, or they would seem to go back.
      expect(speedOf(1e9, 1, power) / 60).toBeLessThan(0.5);
    }
    expect(speedOf(0.25, 1, 1)).toBeCloseTo(speedOf(1, 1, 1) / 4);
    expect(speedOf(1, 0, 0.2)).toBe(0);
  });
});
