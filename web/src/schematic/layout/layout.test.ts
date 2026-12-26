import { describe, expect, test } from "vitest";
import type { SchematicDocument } from "../../contracts";
import { isHorizontal } from "../model/geometry";
import { generateNetlist } from "../model/netlist";
import { changeDrawing } from "./change";
import { drawPlan, isFaithful } from "./layout";
import { findCollisions, measure } from "./measure";
import type { Part, Plan } from "./plan";
import { Router } from "./route";
import { planWith, randomParts } from "./testing";

const resistor = (name: string, a: string, b: string): Part => ({
  ...{ kind: "resistor", name, values: { value: "1k", more: "" }, nodes: { a, b } },
});
const source: Part = {
  ...{ kind: "voltage-source", name: "V1", values: { wave: "sine", amplitude: "1" } },
  nodes: { plus: "in", minus: "0" },
};
const find = ({ components }: SchematicDocument, name: string) => {
  const found = components.find((one) => one.name === name);
  if (!found) throw new Error(`no ${name}`);
  return found;
};

describe("a new drawing", () => {
  test("has the source at the left, the signal in line and ground below", () => {
    const parts = [source, resistor("R1", "in", "out"), resistor("R2", "out", "0")];
    const drawing = drawPlan(planWith(parts));
    const [v1, r1, r2] = parts.map(({ name }) => find(drawing, name));
    expect(v1?.rotation).toBe(90);
    expect(r1?.rotation).toBe(0);
    expect(r2?.rotation).toBe(90);
    expect((v1?.at.x ?? 0) <= (r1?.at.x ?? 0) && (r1?.at.x ?? 0) < (r2?.at.x ?? 0)).toBe(true);
    // Each has a ground symbol of its own.
    expect(drawing.components.filter(({ kind }) => kind === "ground")).toHaveLength(2);
    expect(measure(drawing)).toMatchObject({ crossings: 0, overlap: 0 });
  });

  test("keeps labels away from the head of a current probe", () => {
    const supply: Part = { ...source, nodes: { plus: "vdd", minus: "0" } };
    const parts = [supply, ...[1, 2, 3].map((n) => resistor(`R${n}`, "vdd", "0"))];
    const drawing = drawPlan({ ...planWith(parts), probes: [{ part: supply, pin: "plus" }] });
    expect(drawing.components.filter(({ kind }) => kind === "current-probe")).toHaveLength(1);
    expect(findCollisions(drawing)).toEqual([]);
  });

  test("keeps other pins away from one with a current probe", () => {
    const parts = [source, resistor("R1", "in", "a"), resistor("R2", "in", "b"), resistor("R3", "a", "b"), resistor("R4", "b", "0")];
    const probes = parts.slice(1, 3).map((part) => ({ part, pin: "a" }));
    const drawing = drawPlan({ ...planWith(parts), probes });
    expect(generateNetlist(drawing).text).toContain(".save i(v_r1) i(v_r2)");
  });

  test.each([1, 2, 5, 10, 20])("of %i random parts connects what belongs together", (count) => {
    for (const seed of [1, 2, 3]) {
      const plan = planWith(randomParts(count, seed));
      const drawing = drawPlan(plan);
      expect(isFaithful(drawing, plan)).toBe(true);
      expect(drawing.wires.every((wire) => isHorizontal(wire) || wire.from.x === wire.to.x)).toBe(true);
      expect(findCollisions(drawing).map(({ names }) => names)).toEqual([]);
      // The same every time.
      if (seed === 1) expect(drawPlan(plan)).toEqual(drawing);
    }
  }, 60_000);

  test("of a large circuit has labels where wires would take too long", () => {
    const plan = planWith(randomParts(450, 1));
    const drawing = drawPlan(plan);
    expect(isFaithful(drawing, plan)).toBe(true);
    expect(drawing.components.filter(({ kind }) => kind === "label").length).toBeGreaterThan(400);
  }, 60_000);

  test("of nothing is an empty sheet", () => {
    expect(drawPlan(planWith([]))).toMatchObject({ components: [], wires: [], directives: ".op" });
  });
});

describe("a changed drawing", () => {
  const parts = randomParts(16, 4);
  const plan = planWith(parts);
  const old = drawPlan(plan);
  const placed = ({ components }: SchematicDocument) =>
    new Map(components.map(({ name, at, rotation }) => [name, JSON.stringify([at, rotation])]));
  const change = (next: Plan): SchematicDocument => {
    const drawing = changeDrawing(next, old);
    if (!drawing) throw new Error("it was not taken as a change");
    expect(isFaithful(drawing, next)).toBe(true);
    return drawing;
  };

  test("keeps the places and the unchanged values of parts", () => {
    const [one, ...others] = parts as [Part, ...Part[]];
    const drawing = change(planWith([{ ...one, values: { ...one.values, value: "9" } }, ...others]));
    expect(find(drawing, one.name).values["value"]).toBe("9");
    for (const [name, place] of placed(old)) expect(placed(drawing).get(name)).toBe(place);
    expect(drawing.wires).toHaveLength(old.wires.length);
  });

  test("takes a new part to its neighbours", () => {
    const { nodes } = parts[5] as Part;
    const [node = ""] = Object.values(nodes).filter((name) => name !== "0" && name !== "vcc");
    const drawing = change(planWith([...parts, resistor("Rnew", node, "0")]));
    for (const { name } of parts) expect(placed(drawing).get(name)).toBe(placed(old).get(name));
    expect(find(drawing, "Rnew")).toBeDefined();
  });

  test("loses the wires that led to a part that is gone", () => {
    const drawing = change(planWith(parts.slice(0, -1)));
    expect(drawing.wires.length).toBeLessThanOrEqual(old.wires.length);
  });

  test("is none if the circuits have little in common", () => {
    expect(changeDrawing(planWith(randomParts(16, 5).map((part) => ({ ...part, name: `${part.name}x` }))), old)).toBeNull();
  });
});

describe("wires", () => {
  const pin = (x: number, y: number, node: number, outX = 0, outY = 0) => ({ x, y, node, outX, outY });
  const sheet = { hard: [{ left: 2, right: 6, top: -2, bottom: 2 }], soft: [], points: [] };

  test("go around what is in the way", () => {
    const pins = [pin(0, 0, 1), pin(8, 0, 1)];
    const router = new Router({ ...sheet, points: pins }, pins);
    const { pieces, parted } = router.join(1, [[{ x: 0, y: 0 }], [{ x: 8, y: 0 }]]);
    expect(parted).toEqual([]);
    const inside = ({ x, y }: { x: number; y: number }) => x > 2 && x < 6 && y > -2 && y < 2;
    expect(pieces.length).toBeGreaterThan(2);
    expect(pieces.some(({ from, to }) => inside(from) || inside(to))).toBe(false);
  });

  test("never touch the pin of another node", () => {
    const wall = Array.from({ length: 60 }, (_, index) => pin(4, index - 30, 2));
    const pins = [pin(0, 0, 1), pin(8, 0, 1)];
    const router = new Router({ hard: [], soft: [], points: [...pins, ...wall] }, pins);
    const { pieces, parted } = router.join(1, [[{ x: 0, y: 0 }], [{ x: 8, y: 0 }]]);
    for (const { from, to } of pieces) {
      const isCrossed = from.y === to.y && Math.min(from.x, to.x) <= 4 && Math.max(from.x, to.x) >= 4;
      if (isCrossed) expect(Math.abs(from.y)).toBeGreaterThan(29);
    }
    expect(parted.length === 0 || parted.length === 2).toBe(true);
  });
});
