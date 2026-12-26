import { expect, test } from "vitest";
import { Extremes, thin } from "./decimate";
import { noise } from "./testing";
import { linearTicks, logTicks, nextStep, roundUp } from "./ticks";

const COUNT = 1_000_000;
const time = Float64Array.from({ length: COUNT }, (_, i) => i / COUNT);
const edges = (from: number, to: number, columns = 800) =>
  Float64Array.from({ length: columns + 1 }, (_, i) => from + ((to - from) * i) / columns);
const values = (path: Float64Array) => path.filter((_, i) => i % 2 === 1);

test("the tree finds the extremes of any range", () => {
  const data = noise(1000, 1);
  data[500] = NaN;
  const tree = new Extremes(data);
  for (const [from, to] of [[0, 1000], [3, 4], [7, 9], [15, 700], [499, 502], [8, 512], [5, 5]]) {
    const range = [...data.slice(from, to)].filter((v) => !Number.isNaN(v));
    expect(tree.of(from!, to!)).toEqual([Math.min(...range), Math.max(...range)]);
  }
});

test("a spike of one point in a million is never lost", () => {
  for (const at of [0, 1, 1249, 1250, 1251, 777_777, COUNT - 2, COUNT - 1]) {
    const y = new Float64Array(COUNT);
    y[at] = 5;
    y[(at + 5000) % COUNT] = -3;
    const path = thin(time, y, edges(0, 1));
    expect(path.length).toBeLessThanOrEqual(8 * 802);
    expect(Math.max(...values(path))).toBe(5);
    expect(Math.min(...values(path))).toBe(-3);
  }
});

test("a part of the points keeps its own extremes and the neighbours outside", () => {
  const y = noise(COUNT, 1);
  const path = thin(time, y, edges(0.25, 0.5));
  const inside = y.slice(COUNT / 4 - 1, COUNT / 2 + 1);
  const most = inside.reduce((high, v) => Math.max(high, v), -Infinity);
  expect(Math.max(...values(path))).toBe(most);
  expect(path[0]).toBeLessThan(0.25);
  expect(path[path.length - 2]).toBeGreaterThanOrEqual(0.5);
});

test("few points stay as they are, also when none is on the screen", () => {
  const [x, y] = [Float64Array.of(0, 1, 2), Float64Array.of(5, 6, 7)];
  expect([...thin(x, y, edges(0, 2))]).toEqual([0, 5, 1, 6, 2, 7]);
  expect([...thin(x, y, edges(1.2, 1.8))]).toEqual([1, 6, 2, 7]);
  expect([...thin(x, y, edges(0, 2), 1, 1)]).toEqual([]);
});

test("round numbers", () => {
  expect([0.03, 1, 1.01, 7, 1e-9].map(roundUp)).toEqual([0.05, 1, 2, 10, 1e-9]);
  expect([1, 2, 5].map((v) => nextStep(v, 1))).toEqual([2, 5, 10]);
  expect([1, 2, 5, 0.3].map((v) => nextStep(v, -1))).toEqual([0.5, 1, 2, 0.2]);
  expect(linearTicks(-1, 1, 4)).toEqual([-1, -0.5, 0, 0.5, 1]);
  expect(linearTicks(1, 1, 4)).toEqual([]);
  const ticks = logTicks(10, 1e5, 6);
  expect(ticks.filter(({ major }) => major).map(({ value }) => value)).toEqual([10, 100, 1e3, 1e4, 1e5]);
  expect(ticks).toHaveLength(37);
  const near = logTicks(100, 300, 6).filter(({ major }) => major);
  expect(near.map(({ value }) => value)).toEqual([100, 200]);
});
