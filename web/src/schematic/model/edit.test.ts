import { describe, expect, test } from "vitest";
import type { SchematicDocument } from "../../contracts";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { current, DOWN, ground, label, part } from "../examples/draw";
import {
  addWire,
  change,
  insert,
  mirrorFragment,
  newComponent,
  pick,
  remove,
  turnFragment,
  within,
} from "./edit";
import { pinsOf } from "./geometry";
import { haveSameNets } from "./connectivity";
import { hitTest, pinToClamp, pointToTouch } from "./hit";
import { moveItems } from "./move";
import { drawing, netsOf } from "./testing";
import { route, tidyWires } from "./wires";

const wires = ({ wires }: SchematicDocument) =>
  wires.map(({ from, to }) => [from.x, from.y, to.x, to.y].join(" ")).sort();
const idOf = ({ components }: SchematicDocument, name: string) =>
  components.find((one) => one.name === name)?.id ?? "";
const places = (document: SchematicDocument) =>
  Object.fromEntries(
    document.components
      .flatMap(pinsOf)
      .map(({ component, pin, at }) => [`${component.name}.${pin}`, at]),
  );

describe("wires", () => {
  test("that overlap or touch in one line become one", () => {
    expect(
      wires(
        drawing(
          [],
          [
            [0, 0, 5, 0],
            [3, 0, 9, 0],
            [9, 0, 12, 0],
          ],
        ),
      ),
    ).toEqual(["0 0 12 0"]);
  });

  test("are cut where another one ends, and joined when it goes", () => {
    const document = drawing(
      [],
      [
        [0, 0, 10, 0],
        [5, 0, 5, 5],
      ],
    );
    expect(wires(document)).toEqual(["0 0 5 0", "5 0 10 0", "5 0 5 5"]);
    const branch = document.wires.find(({ to }) => to.y === 5);
    expect(wires(remove(document, new Set([branch?.id ?? ""])))).toEqual(["0 0 10 0"]);
  });

  test("keep crossings apart and joints together", () => {
    expect(
      wires(
        drawing(
          [],
          [
            [0, 0, 10, 0],
            [5, -5, 5, 5],
          ],
        ),
      ),
    ).toHaveLength(2);
    expect(
      wires(
        drawing(
          [],
          [
            [0, 0, 5, 0, 10, 0],
            [5, -5, 5, 0],
            [5, 0, 5, 5],
          ],
        ),
      ),
    ).toHaveLength(4);
  });

  test("have different ids, and keep them", () => {
    const document = drawing([], [[0, 0, 10, 0]]);
    const more = addWire(document, [{ from: { x: 5, y: 0 }, to: { x: 5, y: 9 } }]);
    expect(new Set(more.wires.map(({ id }) => id)).size).toBe(3);
    expect(more.wires.map(({ id }) => id)).toContain(document.wires[0]?.id);
    expect(new Set(tidyWires(more.wires))).toEqual(new Set(more.wires));
  });

  test("go around pins when they can", () => {
    const [from, to] = [
      { x: 0, y: 0 },
      { x: 5, y: 5 },
    ];
    expect(route(from, to, "x", { points: [], wires: [] })[0]?.to).toEqual({ x: 5, y: 0 });
    expect(route(from, to, "x", { points: [{ x: 3, y: 0 }], wires: [] })[0]?.to).toEqual({
      x: 0,
      y: 5,
    });
  });
});

describe("placing", () => {
  test("gives free names and ids", () => {
    const document = drawing([part("resistor", "R1", 0, 0), part("resistor", "R3", 0, 9)]);
    const fragment = {
      components: [newComponent("resistor"), newComponent("resistor")],
      wires: [],
    };
    const next = insert(document, fragment, { x: 0, y: 20 }).document;
    expect(next.components.map(({ name }) => name)).toEqual(["R1", "R3", "R2", "R4"]);
    expect(new Set(next.components.map(({ id }) => id)).size).toBe(4);
  });

  test("on a wire opens it", () => {
    const document = drawing([], [[0, 0, 20, 0]]);
    const fragment = { components: [newComponent("resistor")], wires: [] };
    expect(wires(insert(document, fragment, { x: 8, y: 0 }).document)).toEqual([
      "0 0 8 0",
      "12 0 20 0",
    ]);
  });

  test("copies keep their connections and labels", () => {
    const document = drawing(
      [part("resistor", "R1", 0, 0), part("resistor", "R2", 8, 0), label("x", 0, 0)],
      [[4, 0, 8, 0]],
    );
    const all = new Set([...document.components, ...document.wires].map(({ id }) => id));
    const copy = insert(document, pick(document, all), { x: 0, y: 10 }).document;
    expect(netsOf(copy)).toContain("R3.b R4.a");
    expect(netsOf(copy)).toContain("R1.a R3.a x.net x.net");
  });
});

describe("turning", () => {
  test("four quarters give the same drawing", () => {
    for (const { document } of SCHEMATIC_EXAMPLES) {
      const everything = { components: document.components, wires: document.wires };
      const once = turnFragment(everything);
      expect(once).not.toEqual(everything);
      let result = once;
      for (let turns = 0; turns < 3; turns++) result = turnFragment(result);
      expect(netsOf({ ...document, ...result })).toEqual(netsOf(document));
      expect(netsOf({ ...document, ...once })).toEqual(netsOf(document));
      expect(mirrorFragment(mirrorFragment(everything))).toEqual(everything);
      expect(netsOf({ ...document, ...mirrorFragment(everything) })).toEqual(netsOf(document));
    }
  });

  test("a part turns about its middle, so half a turn exchanges its pins", () => {
    const document = drawing([part("voltage-source", "V1", 0, 0)]);
    const ids = new Set(["c1"]);
    const turned = change(change(document, ids, turnFragment), ids, turnFragment);
    expect(places(turned)).toEqual({ "V1.plus": { x: 0, y: 4 }, "V1.minus": { x: 0, y: 0 } });
  });

  test("mirroring changes left and right on the sheet, however the part lies", () => {
    for (const rotation of [0, 90, 180, 270] as const) {
      const document = drawing([part("npn", "Q1", 0, 0, {}, { rotation })]);
      const before = places(document);
      const after = places(change(document, new Set(["c1"]), mirrorFragment));
      const sum = (before["Q1.b"]?.x ?? 0) + (after["Q1.b"]?.x ?? 0);
      for (const pin of ["Q1.c", "Q1.b", "Q1.e"]) {
        expect((before[pin]?.x ?? 0) + (after[pin]?.x ?? 0)).toBe(sum);
        expect(after[pin]?.y).toBe(before[pin]?.y);
      }
    }
  });
});

describe("moving", () => {
  const divider = drawing(
    [
      part("voltage-source", "V1", 0, 0),
      part("resistor", "R1", 5, 0),
      part("resistor", "R2", 15, 0, {}, DOWN),
      ground(0, 4),
      current(5, 0),
      label("out", 15, 0),
    ],
    [
      [0, 0, 5, 0],
      [9, 0, 15, 0],
      [0, 4, 15, 4],
    ],
  );
  const move = (document: SchematicDocument, name: string, x: number, y: number) =>
    moveItems(document, new Set([idOf(document, name)]), { x, y });

  test("nowhere changes nothing", () => {
    expect(move(divider, "R1", 0, 0)).toBe(divider);
  });

  test.each([
    [2, 0],
    [-3, 0],
    [0, -6],
    [0, 7],
    [3, -5],
  ])("by %i, %i keeps every connection", (x, y) => {
    for (const { name } of divider.components) {
      expect(netsOf(move(divider, name, x, y)), name).toEqual(netsOf(divider));
    }
  });

  test("labels and probes at the pins go along", () => {
    const moved = move(divider, "R2", 4, 0);
    expect(moved.components.find(({ name }) => name === "out")?.at).toEqual({ x: 19, y: 0 });
    const probe = move(divider, "R1", 0, -3).components.find(
      ({ kind }) => kind === "current-probe",
    );
    expect(probe?.at).toEqual({ x: 5, y: -3 });
  });

  test("a corner slides, so that no new bend appears", () => {
    const parts = [part("resistor", "R1", 0, 0), part("resistor", "R2", 10, 5)];
    const document = drawing(parts, [[4, 0, 7, 0, 7, 5, 10, 5]]);
    expect(wires(move(document, "R1", 0, -3))).toEqual(["4 -3 7 -3", "7 -3 7 5", "7 5 10 5"]);
  });

  test("parts that touch get a wire", () => {
    const document = drawing([part("resistor", "R1", 0, 0), part("resistor", "R2", 4, 0)]);
    const moved = move(document, "R2", 0, 3);
    expect(wires(moved)).toEqual(["4 0 4 3"]);
    expect(netsOf(moved)).toEqual(netsOf(document));
  });

  test("everything together moves as it is", () => {
    for (const { document } of SCHEMATIC_EXAMPLES) {
      const all = new Set([...document.components, ...document.wires].map(({ id }) => id));
      const moved = moveItems(document, all, { x: 3, y: -2 });
      expect(moved.wires).toHaveLength(document.wires.length);
      expect(netsOf(moved)).toEqual(netsOf(document));
    }
  });

  test.each([
    [1, 0],
    [-1, 0],
    [0, 1],
    [0, -1],
  ])("any part of an example by %i, %i keeps every connection", (x, y) => {
    for (const { id, document } of SCHEMATIC_EXAMPLES) {
      const nets = netsOf(document);
      for (const component of document.components) {
        const moved = moveItems(document, new Set([component.id]), { x, y });
        expect(netsOf(moved), `${id} ${component.name}`).toEqual(nets);
        expect(haveSameNets(document, moved)).toBe(true);
      }
    }
  });

  test("onto other parts can connect, and that is noticed", () => {
    const moved = move(divider, "V1", 15, 0);
    expect(haveSameNets(divider, moved)).toBe(false);
  });

  test("a wire that is moved pulls its neighbours", () => {
    const document = drawing([], [[0, 0, 5, 0, 5, 5, 10, 5]]);
    const middle = document.wires.find(({ from, to }) => from.x === to.x);
    const moved = moveItems(document, new Set([middle?.id ?? ""]), { x: 2, y: 0 });
    expect(wires(moved)).toEqual(["0 0 7 0", "7 0 7 5", "7 5 10 5"]);
  });
});

describe("pointing", () => {
  const document = drawing(
    [part("resistor", "R1", 0, 0), part("npn", "Q1", 10, 0)],
    [[4, 0, 10, 0]],
  );

  test("finds pins before parts, and parts before wires", () => {
    expect(hitTest(document, { x: 0.3, y: 0.2 }, 0.5)).toEqual({ kind: "pin", at: { x: 0, y: 0 } });
    expect(hitTest(document, { x: 2, y: 0.5 }, 0.5)).toEqual({ kind: "component", id: "c1" });
    expect(hitTest(document, { x: 7, y: 0.3 }, 0.5)?.kind).toBe("wire");
    expect(hitTest(document, { x: 7, y: 3 }, 0.5)).toBeNull();
  });

  test("a current probe goes to a pin of one part, a voltage probe to a net", () => {
    expect(pinToClamp(document, { x: 2.5, y: 0.4 })?.at).toEqual({ x: 4, y: 0 });
    expect(pinToClamp(document, { x: 50, y: 50 })).toBeNull();
    expect(pointToTouch(document, { x: 7.2, y: 0.9 })).toEqual({ x: 7, y: 0 });
    expect(pointToTouch(document, { x: 50.2, y: 50 })).toEqual({ x: 50, y: 50 });
  });

  test("a box takes only what is completely inside", () => {
    expect(within(document, { left: -1, top: -2, right: 9, bottom: 2 })).toEqual(new Set(["c1"]));
  });
});
