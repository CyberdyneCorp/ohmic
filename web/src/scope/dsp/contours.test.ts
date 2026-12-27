import { expect, test } from "vitest";
import { contoursAt, levelsFor, type Line, samplesOf } from "./contours";
import { emptyPlaces, latticeOf } from "./lattice";
import { fromPolar, impedanceOf, type Point, reflectionOf, rereferenced } from "./smith";
import { surfaceOf, valueOn } from "./surface";

const steps = (count: number, first: number, last: number) =>
  Array.from({ length: count }, (_, i) => (count === 1 ? first : first + ((last - first) * i) / (count - 1)));

/** As the simulator does it: the center once, and a full turn without its end. */
const polarGrid = (magnitudes: number[], angles: number[]) =>
  magnitudes.flatMap((size) => (size === 0 ? [{ re: 0, im: 0 }] : angles.map((angle) => fromPolar(size, angle))));

const squareGrid = (across: number[], down: number[]) =>
  across.flatMap((re) => down.map((im) => ({ re, im }))).filter(({ re, im }) => Math.hypot(re, im) <= 1 + 1e-9);

/** The share of the available power of a source that a load takes. */
const SOURCE = { re: 0.4, im: -0.3 };
const TOP = SOURCE.re ** 2 + SOURCE.im ** 2;
function match({ re, im }: Point): number {
  const [a, b] = [1 - (SOURCE.re * re - SOURCE.im * im), -(SOURCE.re * im + SOURCE.im * re)];
  return ((1 - TOP) * (1 - re ** 2 - im ** 2)) / (a * a + b * b);
}
/** Where that share is `level`: D. M. Pozar, Microwave Engineering, circles of constant gain. */
function circle(level: number) {
  const below = 1 - TOP * (1 - level);
  return {
    re: (level * SOURCE.re) / below,
    im: (-level * SOURCE.im) / below,
    radius: (Math.sqrt(1 - level) * (1 - TOP)) / below,
  };
}

const samplesAt = (places: Point[], of: (place: Point) => number) =>
  samplesOf(surfaceOf(latticeOf(places)!, Float64Array.from(places, of)));

/** The center and the radius, from all points of a line, and how far one is off. */
function fitted({ x, y }: Line) {
  const middle = (values: Float64Array) => (Math.min(...values) + Math.max(...values)) / 2;
  const [re, im] = [middle(x), middle(y)];
  const radii = [...x].map((at, i) => Math.hypot(at - re, y[i]! - im));
  const radius = radii.reduce((sum, value) => sum + value, 0) / radii.length;
  return { re, im, radius, off: Math.max(...radii.map((value) => Math.abs(value - radius))) };
}

const isClosed = ({ x, y }: Line) => x[0] === x[x.length - 1] && y[0] === y[y.length - 1];

// A rectangular grid has no cells close to the rim, so its circles are smaller ones.
const GRIDS: [name: string, places: Point[], tolerance: number, levels: number[]][] = [
  ["polar", polarGrid(steps(11, 0, 1), steps(24, 0, 345)), 4e-3, [0.95, 0.8, 0.5, 0.2]],
  ["fine polar", polarGrid(steps(21, 0, 1), steps(48, 0, 352.5)), 6e-4, [0.95, 0.8, 0.5, 0.2]],
  ["rectangular", squareGrid(steps(21, -1, 1), steps(21, -1, 1)), 1e-3, [0.95, 0.8, 0.7]],
];

test.each(GRIDS)("lines of constant mismatch are circles on a %s grid", (_, places, tolerance, levels) => {
  const samples = samplesAt(places, match);
  for (const level of levels) {
    const lines = contoursAt(samples, level);
    expect(lines).toHaveLength(1);
    expect(isClosed(lines[0]!)).toBe(true);
    const [found, wanted] = [fitted(lines[0]!), circle(level)];
    for (const key of ["re", "im", "radius"] as const) {
      expect(Math.abs(found[key] - wanted[key])).toBeLessThan(tolerance);
    }
    expect(found.off).toBeLessThan(2 * tolerance);
  }
});

test("every point of a line has its value", () => {
  const places = squareGrid(steps(21, -1, 1), steps(21, -1, 1));
  for (const { x, y } of contoursAt(samplesAt(places, match), 0.7)) {
    x.forEach((re, i) => expect(match({ re, im: y[i]! })).toBeCloseTo(0.7, 2));
  }
});

test("parabolas are exact, also beside the ends of the grid", () => {
  const bowl = ({ re, im }: Point) => 1 - 2 * re * re + re * im - im * im + 0.3 * re;
  const places = squareGrid(steps(5, -0.4, 0.4), steps(4, -0.3, 0.3));
  const surface = surfaceOf(latticeOf(places)!, Float64Array.from(places, bowl));
  for (const place of [{ re: 0.33, im: 0.29 }, { re: -0.39, im: 0.01 }, { re: 0.05, im: -0.14 }]) {
    expect(valueOn(surface, place)).toBeCloseTo(bowl(place), 12);
  }
  expect(valueOn(surface, { re: 0.41, im: 0 })).toBeNaN();
});

test("a missing point is a hole in all cells around it", () => {
  const all = polarGrid(steps(11, 0, 1), steps(24, 0, 345));
  const gone = fromPolar(0.5, 90);
  const places = all.filter(({ re, im }) => Math.hypot(re - gone.re, im - gone.im) > 1e-6);
  const lattice = latticeOf(places)!;
  expect(emptyPlaces(lattice)).toHaveLength(1);
  expect(emptyPlaces(lattice)[0]!.im).toBeCloseTo(0.5, 9);
  const surface = surfaceOf(lattice, Float64Array.from(places, match));
  for (const near of [fromPolar(0.45, 85), fromPolar(0.55, 95), gone]) expect(valueOn(surface, near)).toBeNaN();
  expect(valueOn(surface, fromPolar(0.65, 90))).toBeCloseTo(match(fromPolar(0.65, 90)), 3);
  // The line through the hole ends at both sides of it.
  const lines = contoursAt(samplesOf(surface), match(gone));
  expect(lines.length).toBeGreaterThan(0);
  expect(lines.some(isClosed)).toBe(false);
  for (const { x, y } of lines) {
    const inside = [...x].filter((re, i) => {
      const [size, angle] = [Math.hypot(re, y[i]!), (Math.atan2(y[i]!, re) * 180) / Math.PI];
      return size > 0.4 + 1e-6 && size < 0.6 - 1e-6 && angle > 75 + 1e-6 && angle < 105 - 1e-6;
    });
    expect(inside).toEqual([]);
  }
});

test("a whole line of missing points is a hole and not a wider cell", () => {
  const places = squareGrid(steps(9, -0.4, 0.4), steps(9, -0.4, 0.4)).filter(({ re }) => Math.abs(re - 0.1) > 1e-6);
  const surface = surfaceOf(latticeOf(places)!, Float64Array.from(places, match));
  expect(valueOn(surface, { re: 0.08, im: 0.02 })).toBeNaN();
  expect(valueOn(surface, { re: -0.08, im: 0.02 })).toBeCloseTo(match({ re: -0.08, im: 0.02 }), 3);
});

/** Leaves out some points of a grid, and says what the simulator tells of them. */
function solved(all: Point[], isSolved: (place: Point) => boolean) {
  const numbers = all.flatMap((place, i) => (isSolved(place) ? [i + 1] : []));
  const places = numbers.map((number) => all[number - 1]!);
  return { places, lattice: latticeOf(places, numbers, all.length - places.length)! };
}
const sizeIn = (step: number) => (place: Point) => Math.round(Math.hypot(place.re, place.im) / step);

test("lines without any solution leave holes also where every second one is missing", () => {
  const all = polarGrid(steps(5, 0, 1), steps(12, 0, 330));
  const rings = solved(all, (place) => sizeIn(0.25)(place) % 2 === 0);
  expect(rings.lattice).toMatchObject({ u: { count: 5 }, v: { count: 12 } });
  expect(emptyPlaces(rings.lattice)).toHaveLength(24);
  expect(contoursAt(samplesOf(surfaceOf(rings.lattice, Float64Array.from(rings.places, match))), 0.5)).toEqual([]);

  const angle = ({ re, im }: Point) => Math.round(Math.atan2(im, re) / (Math.PI / 6) + 12) % 12;
  const spokes = solved(all, (place) => sizeIn(0.25)(place) === 0 || angle(place) % 2 === 0);
  expect(spokes.lattice).toMatchObject({ closed: true, u: { count: 5 }, v: { count: 12 } });
  expect(emptyPlaces(spokes.lattice)).toHaveLength(24);

  const square = squareGrid(steps(7, -0.6, 0.6), steps(5, -0.4, 0.4));
  const columns = solved(square, ({ re }) => Math.round(re / 0.2 + 3) % 3 === 0);
  expect(columns.lattice).toMatchObject({ polar: false, u: { count: 7 }, v: { count: 5 } });
  expect(emptyPlaces(columns.lattice)).toHaveLength(20);
});

test("lines without a solution at the end of the grid make it smaller, not finer", () => {
  const all = polarGrid(steps(3, 0, 1), steps(12, 0, 330));
  const { places, lattice } = solved(all, (place) => sizeIn(0.5)(place) < 2);
  expect(lattice).toMatchObject({ u: { count: 2, step: 0.5 }, v: { count: 12 } });
  const surface = surfaceOf(lattice, Float64Array.from(places, () => 1));
  expect(valueOn(surface, fromPolar(0.3, 50))).toBe(1);
});

test("a hole takes nothing from the cells beyond its neighbours", () => {
  // Above and below the hole, both edges of the next cells belong to them.
  const all = squareGrid(steps(7, -0.3, 0.3), steps(7, -0.3, 0.3));
  const { places, lattice } = solved(all, ({ re, im }) => Math.hypot(re, im) > 0.01);
  const surface = surfaceOf(lattice, Float64Array.from(places, ({ im }) => im));
  for (const i of [2, 4]) expect(surface.at(i, 3.5)).toBeCloseTo(0.05, 12);
  const [line] = contoursAt(samplesOf(surface), 0.05).filter(({ x }) => Math.min(...x) < -0.2);
  expect(Math.max(...line!.x)).toBeCloseTo(-0.1, 9);
});

test("parts of a circle and of the plane stay parts", () => {
  const sector = polarGrid(steps(4, 0.2, 0.8), steps(7, -60, 60));
  const lattice = latticeOf(sector)!;
  expect(lattice).toMatchObject({ polar: true, closed: false, u: { count: 4 }, v: { count: 7 } });
  const surface = surfaceOf(lattice, Float64Array.from(sector, match));
  expect(valueOn(surface, fromPolar(0.5, 59))).toBeCloseTo(match(fromPolar(0.5, 59)), 2);
  expect(valueOn(surface, fromPolar(0.5, -59))).toBeCloseTo(match(fromPolar(0.5, -59)), 2);
  expect(valueOn(surface, fromPolar(0.5, 65))).toBeNaN();
  expect(valueOn(surface, fromPolar(0.1, 0))).toBeNaN();
  for (const line of contoursAt(samplesOf(surface), 0.7)) expect(isClosed(line)).toBe(false);
  // Beyond the rim there is nothing, although a rectangle has corners there.
  const square = squareGrid(steps(11, -1, 1), steps(11, -1, 1));
  expect(valueOn(surfaceOf(latticeOf(square)!, Float64Array.from(square, match)), { re: 0.75, im: 0.75 })).toBeNaN();
});

test("a sector is no circle, and a circle without two angles is one with a gap", () => {
  const angles = steps(12, 0, 330);
  const without = (gone: number[]) =>
    latticeOf(polarGrid(steps(3, 0, 1), angles.filter((angle) => !gone.includes(angle))))!;
  expect(without([0, 330])).toMatchObject({ closed: true, v: { count: 12 } });
  expect(emptyPlaces(without([0, 330]))).toHaveLength(4);
  expect(without([0, 30, 330])).toMatchObject({ closed: false, v: { first: 60, count: 9 } });
});

test("a last step of another size leaves a gap", () => {
  const places = polarGrid(steps(3, 0, 1), steps(4, 0, 300));
  const lattice = latticeOf(places)!;
  expect(lattice).toMatchObject({ polar: true, closed: false, v: { count: 4 } });
  const surface = surfaceOf(lattice, Float64Array.from(places, () => 1));
  expect([valueOn(surface, fromPolar(0.5, 200)), valueOn(surface, fromPolar(0.5, 330))]).toEqual([1, NaN]);
});

test("one ring, one line, one point and scattered points have no contours", () => {
  const ring = polarGrid([0.5], steps(12, 0, 330));
  expect(contoursAt(samplesAt(ring, match), 0.7)).toEqual([]);
  expect(contoursAt(samplesAt(polarGrid(steps(5, 0, 0.8), [40]), match), 0.7)).toEqual([]);
  expect(contoursAt(samplesAt([{ re: 0.1, im: 0 }], match), 0.7)).toEqual([]);
  expect(latticeOf([{ re: 0, im: 0 }, { re: 0.1, im: 0.03 }, { re: 0.27, im: 0.4 }])).toBeNull();
  expect(latticeOf([])).toBeNull();
});

/** A circle, or a pair of lines, has no share in the values at the points, so lines between them would be guesses. */
test.each([
  ["one ring of four angles, which is a square too", polarGrid([0.5], [45, 135, 225, 315]), false],
  ["one ring of eight angles", polarGrid([0.5], steps(8, 0, 315)), false],
  ["four angles with a center", polarGrid([0, 0.5], [45, 135, 225, 315]), false],
  ["four angles at many magnitudes", polarGrid(steps(6, 0, 1), steps(4, 0, 270)), false],
  ["two rows of a rectangle", squareGrid([0, 0.1], steps(9, -0.4, 0.4)), false],
  ["five angles with a center", polarGrid([0, 0.5], steps(5, 0, 288)), true],
  ["two rings of five angles", polarGrid([0.3, 0.6], steps(5, 0, 288)), true],
  ["a square of three by three", squareGrid(steps(3, -0.5, 0.5), steps(3, -0.5, 0.5)), true],
  ["a small part of a large grid", squareGrid(steps(3, 0.5, 0.502), steps(3, 0.3, 0.301)), true],
  ["a narrow sector", polarGrid(steps(3, 0.5, 0.6), steps(3, 40, 44)), true],
])("contours of %s", (_, places, isHonest) => {
  const surface = surfaceOf(latticeOf(places)!, Float64Array.from(places, match));
  expect(surface.isDetermined).toBe(isHonest);
  const values = places.map(match);
  const middle = (Math.min(...values) + Math.max(...values)) / 2;
  expect(contoursAt(samplesOf(surface), middle).length > 0).toBe(isHonest);
  // The points themselves keep their values.
  expect(valueOn(surface, places.at(-1)!)).toBeCloseTo(values.at(-1)!, 9);
});

test("a saddle keeps its two lines apart", () => {
  const places = squareGrid(steps(8, -0.35, 0.35), steps(8, -0.35, 0.35));
  const samples = samplesAt(places, ({ re, im }) => re * im);
  expect(contoursAt(samples, 0.02)).toHaveLength(2);
  expect(contoursAt(samples, -0.02)).toHaveLength(2);
});

test("values stay between those of the points", () => {
  const places = squareGrid(steps(9, -0.4, 0.4), steps(9, -0.4, 0.4));
  const surface = surfaceOf(latticeOf(places)!, Float64Array.from(places, ({ re }) => (re > 0.01 ? 1 : 0)));
  const values = steps(81, -0.4, 0.4).map((re) => valueOn(surface, { re, im: 0.03 }));
  expect(Math.min(...values)).toBe(0);
  expect(Math.max(...values)).toBe(1);
});

test("levels are round, and few", () => {
  expect(levelsFor([10, 12, 14, 18.4], null)).toEqual({ step: 2, levels: [18, 16, 14, 12] });
  expect(levelsFor([25.9, 15.7, -Infinity, NaN], 1).levels).toEqual([25, 24, 23, 22, 21, 20, 19, 18, 17, 16]);
  expect(levelsFor([0, 50], 0.5).levels).toHaveLength(12);
  // The highest value itself would be a point and not a line.
  expect(levelsFor([0, 3], 1).levels).toEqual([2, 1]);
  expect(levelsFor([5, 5], null).levels).toEqual([]);
  expect(levelsFor([], null).levels).toEqual([]);
});

test("reflections and impedances", () => {
  expect(impedanceOf({ re: 0, im: 0 }, 50)).toEqual({ r: 50, x: 0 });
  expect(impedanceOf({ re: 1, im: 0 }, 50)).toEqual({ r: Infinity, x: 0 });
  expect(impedanceOf({ re: 0, im: 1 }, 50)).toEqual({ r: 0, x: 50 });
  const place = reflectionOf(25, -40, 50);
  const { r, x } = impedanceOf(place, 50);
  expect([r, x]).toEqual([expect.closeTo(25, 9), expect.closeTo(-40, 9)]);
  const moved = rereferenced(place, 50, 10);
  const wanted = reflectionOf(25, -40, 10);
  expect([moved.re, moved.im]).toEqual([expect.closeTo(wanted.re, 12), expect.closeTo(wanted.im, 12)]);
  expect(rereferenced({ re: 1, im: 0 }, 50, 10)).toEqual({ re: 1, im: 0 });
});
