import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { svg } from "../../dom";
import { resultOf, seconds, wave } from "../../scope/testing";
import { Loop } from "./loop";

let frames: FrameRequestCallback[];
let see: (isVisible: boolean) => void;
let drawing: SVGSVGElement;
let loop: Loop;
let now = 0;

const current = [0, 1, -1, 0];
const result = resultOf("tran", seconds([0, 1e-3, 1.5e-3, 2e-3]), [
  wave("i(l1)", current, { quantity: "current", unit: "A" }),
]);
const pass = () => {
  now += 100;
  const due = frames;
  frames = [];
  for (const one of due) one(now);
};
const places = () => [...drawing.querySelectorAll("circle")].map((dot) => dot.getAttribute("cx"));

beforeEach(() => {
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (frame: FrameRequestCallback) => frames.push(frame));
  vi.stubGlobal("cancelAnimationFrame", () => (frames = []));
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(tell: (entries: { isIntersecting: boolean }[]) => void) {
        see = (isIntersecting) => tell([{ isIntersecting }]);
      }
      observe() {}
      disconnect() {}
    },
  );
  drawing = svg("svg");
  loop = new Loop(drawing);
});

afterEach(() => {
  loop.destroy();
  vi.unstubAllGlobals();
});

test("charges move only while they can be seen, and until somebody stops them", () => {
  see(true);
  // A recorded result has no currents.
  loop.show(resultOf("tran", seconds([0, 1]), [wave("v(out)", [0, 1])]));
  expect(frames).toHaveLength(0);
  expect(loop.button.hidden).toBe(true);
  loop.show(result);
  for (let frame = 0; frame < 5; frame++) pass();
  const before = places();
  pass();
  expect(places()).not.toEqual(before);
  see(false);
  expect(frames).toHaveLength(0);
  see(true);
  expect(frames).toHaveLength(1);
  loop.button.click();
  expect(frames).toHaveLength(0);
  expect(loop.button.textContent).toBe("Move the charges");
  // It goes through the end of the simulation and starts again.
  loop.button.click();
  for (let frame = 0; frame < 300; frame++) pass();
  expect(places().every((place) => Number.isFinite(Number(place)))).toBe(true);
});
