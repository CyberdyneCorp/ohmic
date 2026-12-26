import { describe, expect, test } from "vitest";
import { ground, label, part, voltage } from "../examples/draw";
import { findJunctions } from "./connectivity";
import { drawing, netsOf } from "./testing";

/** Two resistors far apart: pins at 0 and 4, and at 10 and 14. */
const pair = [part("resistor", "R1", 0, 0), part("resistor", "R2", 10, 0)];

describe("connections", () => {
  test("pins at one place are connected", () => {
    const touching = [part("resistor", "R1", 0, 0), part("resistor", "R2", 4, 0)];
    expect(netsOf(drawing(touching))).toEqual(["R1.a", "R1.b R2.a", "R2.b"]);
  });

  test("a wire connects both of its ends", () => {
    expect(netsOf(drawing(pair, [[4, 0, 10, 0]]))).toContain("R1.b R2.a");
    expect(netsOf(drawing(pair, [[4, 0, 9, 0]]))).toEqual(["R1.a", "R1.b", "R2.a", "R2.b"]);
  });

  test("wires may turn", () => {
    expect(netsOf(drawing(pair, [[4, 0, 4, 5, 10, 5, 10, 0]]))).toContain("R1.b R2.a");
  });

  test("an end on another wire connects", () => {
    const third = part("resistor", "R3", 7, 3);
    const lines = [
      [4, 0, 10, 0],
      [7, 0, 7, 3],
    ];
    expect(netsOf(drawing([...pair, third], lines))).toContain("R1.b R2.a R3.a");
  });

  test("a pin in the middle of a wire connects", () => {
    const third = part("resistor", "R3", 7, 0, {}, { rotation: 90 });
    expect(netsOf(drawing([...pair, third], [[4, 0, 10, 0]]))).toContain("R1.b R2.a R3.a");
  });

  test("wires that only cross stay apart", () => {
    const others = [
      part("resistor", "R3", 7, -8, {}, { rotation: 90 }),
      part("resistor", "R4", 7, 4, {}, { rotation: 90 }),
    ];
    const lines = [
      [4, 0, 10, 0],
      [7, -4, 7, 4],
    ];
    const nets = netsOf(drawing([...pair, ...others], lines));
    expect(nets).toContain("R1.b R2.a");
    expect(nets).toContain("R3.b R4.a");
  });

  test("labels of one name connect, whatever their case", () => {
    const labels = [label("Bus", 4, 0), label("bus", 10, 0), label("other", 14, 0)];
    const nets = netsOf(drawing([...pair, ...labels]));
    expect(nets).toContain("Bus.net R1.b R2.a bus.net");
    expect(nets).toContain("R2.b other.net");
  });

  test("grounds are one node, with labels called 0 or gnd", () => {
    const grounds = [ground(0, 0), ground(10, 0), label("GND", 14, 0)];
    expect(netsOf(drawing([...pair, ...grounds]))).toEqual([
      "0.ground 0.ground GND.net R1.a R2.a R2.b",
      "R1.b",
    ]);
  });
});

describe("junctions", () => {
  const dots = (...args: Parameters<typeof drawing>) => findJunctions(drawing(...args));

  test("mark where three meet, and not corners or crossings", () => {
    const tee = [
      [0, 0, 10, 0],
      [5, 0, 5, 5],
    ];
    expect(dots([], tee)).toEqual([{ x: 5, y: 0 }]);
    expect(dots([], [[0, 0, 5, 0, 5, 5]])).toEqual([]);
    const crossing = [
      [0, 0, 10, 0],
      [5, -5, 5, 5],
    ];
    expect(dots([], crossing)).toEqual([]);
  });

  test("count pins but not probes", () => {
    const wire = [[-5, 0, 5, 0]];
    expect(dots([part("resistor", "R1", 0, 0, {}, { rotation: 90 })], wire)).toHaveLength(1);
    expect(dots([voltage(0, 0)], wire)).toEqual([]);
  });
});
