import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { PATIENCE, Slides } from "./slides";

let value: number;
let ran: number[];
let note: string;
let slides: Slides;
let isLoaded: boolean;

const now = () => performance.now();
const move = (to: number) => {
  value = to;
  slides.moved(now());
};
const pass = (time: number) => vi.advanceTimersByTime(time);
const end = () => slides.ended(now());

beforeEach(() => {
  vi.useFakeTimers();
  [value, ran, note, isLoaded] = [0, [0], "", true];
  slides = new Slides({
    start: () => {
      ran.push(value);
      slides.started();
      if (isLoaded) slides.began(now());
    },
    isCurrent: () => ran.at(-1) === value,
    note: (text) => (note = text),
  });
});

afterEach(() => void vi.useRealTimers());

test("while one value runs, only the latest of the others waits", () => {
  for (const next of [1, 2, 3]) move(next);
  expect(ran).toEqual([0, 1]);
  pass(50);
  end();
  expect(ran).toEqual([0, 1, 3]);
  end();
  slides.letGo(now());
  expect(ran).toEqual([0, 1, 3]);
  expect(slides.isBusy).toBe(false);
});

test("a slow circuit runs when the slider is let go, and says so", () => {
  move(1);
  pass(PATIENCE + 1);
  move(2);
  expect(note).toContain("let the slider go");
  end();
  move(3);
  expect(ran).toEqual([0, 1]);
  slides.letGo(now());
  expect(ran).toEqual([0, 1, 3]);
  // Another circuit starts afresh.
  slides.forget();
  expect(note).toBe("");
});

test("letting go does not wait long for an old value", () => {
  move(1);
  pass(10);
  move(2);
  slides.letGo(now());
  expect(slides.isBusy).toBe(true);
  pass(PATIENCE);
  expect(ran).toEqual([0, 1, 2]);
  pass(10 * PATIENCE);
  expect(ran).toHaveLength(3);
});

test("a circuit that became quick follows again", () => {
  move(1);
  pass(PATIENCE + 1);
  end();
  slides.letGo(now());
  move(2);
  slides.letGo(now());
  pass(20);
  end();
  expect(note).toBe("");
  move(3);
  expect(ran).toEqual([0, 1, 2, 3]);
});

test("a run that somebody else began is no measure", () => {
  slides.started();
  slides.began(now());
  pass(10 * PATIENCE);
  end();
  move(1);
  expect(ran).toEqual([0, 1]);
});

test("loading the simulator does not make a circuit slow", () => {
  isLoaded = false;
  move(1);
  pass(10 * PATIENCE);
  move(2);
  expect(note).toBe("");
  slides.began(now());
  pass(20);
  end();
  expect(ran).toEqual([0, 1, 2]);
});
