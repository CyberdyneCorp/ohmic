import { expect, test } from "vitest";
import { Viewport } from "./viewport";

const isShown = (view: Viewport, x: number, y: number) => {
  const { x: left, y: top, scale } = view.transform;
  const [atX, atY] = [left + x * scale, top + y * scale];
  return atX >= 0 && atX <= 400 && atY >= 0 && atY <= 200;
};

test("all of a large drawing fits, and one can come closer from there", () => {
  const view = new Viewport();
  view.fit({ left: 0, top: 0, right: 190, bottom: 90 }, 400, 200);
  expect(isShown(view, 0, 0) && isShown(view, 190, 90)).toBe(true);
  const before = view.scale;
  view.zoom(1.25, 200, 100);
  expect(view.scale).toBeCloseTo(before * 1.25);
  view.zoom(0.5, 200, 100);
  expect(view.scale).toBeGreaterThan(0.5);
});

test("a small drawing is not blown up", () => {
  const view = new Viewport();
  view.fit({ left: 0, top: 0, right: 4, bottom: 2 }, 400, 200);
  expect(view.scale).toBeLessThan(20);
});
