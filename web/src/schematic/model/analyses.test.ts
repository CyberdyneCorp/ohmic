import { expect, test } from "vitest";
import { emptySchematic, type SchematicDocument } from "../../contracts";
import { DOWN, ground, label, part, voltage } from "../examples/draw";
import { suggestAnalyses } from "./analyses";
import { drawing } from "./testing";

const statement = (document: SchematicDocument, wanted: string) =>
  suggestAnalyses(document).find(({ title }) => title === wanted)?.statement;

const source = (name: string, values = {}) => part("voltage-source", name, -5, 0, values);
const load = [part("resistor", "R1", 0, 0, {}, DOWN), ground(0, 4)];
const loop = [
  [-5, 0, 0, 0],
  [-5, 4, 0, 4],
];

test("a DC sweep names a source that is there", () => {
  expect(statement(drawing([...load, source("Vcc")], loop), "DC sweep")).toBe(".dc Vcc 0 5 50m");
  const current = part("current-source", "I1", -5, 0);
  expect(statement(drawing([...load, current], loop), "DC sweep")).toBe(".dc I1 0 5m 50u");
  expect(statement(drawing(load), "DC sweep")).toBeNull();
});

test("distortion is that of a net that is there, and brings its transient analysis", () => {
  const circuit = (more: ReturnType<typeof part>[] = [], directives: string[] = []) =>
    statement(drawing([source("V1"), ...load, ...more], loop, directives), "Distortion");
  expect(circuit()).toBe(".tran 5u 5m\n.four 1k v(v1_plus)");
  expect(circuit([], [".tran 1u 5m"])).toBe(".four 1k v(v1_plus)");
  expect(circuit([label("load", 0, 0)], [".tran 1u 5m"])).toBe(".four 1k v(load)");
  expect(circuit([voltage(0, 0)], [".tran 1u 5m"])).toBe(".four 1k v(v1_plus)");
  expect(circuit([label("a", 0, 0), label("out", 9, 9)], [".tran 1 2"])).toBe(".four 1k v(a)");
  expect(statement(emptySchematic(), "Distortion")).toBeNull();
});

test("distortion follows the frequency of the source", () => {
  const sine = source("V1", { wave: "sine", frequency: "440" });
  expect(statement(drawing([sine, ...load], loop), "Distortion")).toBe(
    ".tran 11.4u 11.4m\n.four 440 v(v1_plus)",
  );
});
