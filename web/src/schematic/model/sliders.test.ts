import { expect, test } from "vitest";
import type { SchematicDocument } from "../../contracts";
import { draw, part } from "../examples/draw";
import { remove } from "./edit";
import { paramsIn, withParam } from "./params";
import { parseSchematic } from "./read";
import {
  carriedSliders,
  changeSlider,
  including,
  lastPosition,
  mistakeInRange,
  mistakeInSlid,
  MOST_SLIDERS,
  positionOf,
  rangeFor,
  setSlid,
  shownSliders,
  summaryOf,
  targetOf,
  toggleSlider,
  valueAt,
} from "./sliders";
import { parseNumber, writeNumber } from "./values";

const LINES = [".param r=1k c = {2*r} ; r=9", "+ gain=3", ".step param r list 1 2", ".subckt x a", ".param in=1", ".ends", "* .param no=1"];
const { document } = draw("divider", "Divider", "", [".param load=4.7k", ".tran 1u 1m"], [
  part("resistor", "R1", 0, 0, { value: "4.7k" }),
  part("voltage-source", "V1", 8, 0, { value: "-5" }),
  part("potentiometer", "R2", 16, 0, {}),
  part("capacitor", "C1", 24, 0, { value: "{load}" }),
], []);
const idOf = (name: string) => document.components.find((one) => one.name === name)?.id ?? "";
const on = (...keys: [component: string | null, key: string][]): SchematicDocument =>
  keys.reduce((now, [component, key]) => toggleSlider(now, { component, key }), document);
const log = { low: 470, high: 47e3, log: true, step: 0 };
const linear = { low: 0, high: 10, log: false, step: 0.25 };

test.each([
  [4700, "4.7k"],
  [1e-7, "100n"],
  [0.001, "1m"],
  [2.2e6, "2.2meg"],
  [0, "0"],
  [-0.5, "-500m"],
  [1, "1"],
  [999.9999999, "1k"],
  [1e-20, "1e-20"],
  [3e16, "30000000000000000"],
])("%s is written %s, and read as the same number", (value, text) => {
  expect(writeNumber(value)).toBe(text);
  expect((parseNumber(text) ?? NaN) / (value || 1)).toBeCloseTo(value === 0 ? 0 : 1, 6);
});

test("parameters are found where their value can be changed", () => {
  const found = paramsIn(LINES.join("\n"));
  expect(found.map(({ name, text }) => [name, text])).toEqual([["c", "{2*r}"], ["gain", "3"]]);
  expect(withParam(LINES.join("\n"), "gain", "4k").split("\n")[1]).toBe("+ gain=4k");
  expect(withParam(LINES.join("\n"), "in", "4")).toBe(LINES.join("\n"));
  expect(paramsIn(".param a=1\n.param A=2")).toEqual([]);
});

test("a value that goes on is no number", () => {
  const of = (text: string) => paramsIn(text).map(({ name, text: value }) => `${name} ${value}`);
  for (const text of [".param x=2 * 3", ".param x = 2 + 3", ".param x=2\n+ * 3", ".param x=(2 * 3)"]) expect(of(text)).toEqual([]);
  expect(of(".param x=2 * 3 y=1")).toEqual(["y 1"]);
  expect(of(".param x=2, y=3\n+ z=4 f(a)=2*a\n.op")).toEqual(["x 2", "y 3", "z 4"]);
  expect(of(".param x=2 ; two\n.param y=3 $ three")).toEqual(["x 2", "y 3"]);
});

test("ranges suit the value", () => {
  const range = (component: string | null, key: string) => {
    const target = targetOf(document, { component, key });
    return target && rangeFor(target);
  };
  expect(range(idOf("R1"), "value")).toEqual(log);
  expect(range(null, "load")).toEqual(log);
  expect(range(idOf("V1"), "value")).toEqual({ low: -10, high: 0, log: false, step: 0.1 });
  expect(range(idOf("R2"), "position")).toEqual({ low: 0, high: 100, log: false, step: 1 });
  expect(rangeFor({ value: 0, unit: "V", parameter: null })).toEqual({ low: -1, high: 1, log: false, step: 0.02 });
});

test("positions go from end to end, and back to the same place", () => {
  for (const range of [log, linear, { ...log, step: 12 }, { ...linear, step: 0 }, { ...linear, step: 3 }]) {
    const last = lastPosition(range);
    for (let position = 0; position <= last; position++) {
      expect(positionOf(range, valueAt(range, position))).toBe(position);
    }
  }
  expect([0, 200].map((at) => valueAt(log, at))).toEqual([470, 47e3]);
  expect(valueAt(linear, 3)).toBe(0.75);
  expect(valueAt({ ...linear, step: 3 }, 4)).toBe(10);
});

test("preferred values", () => {
  const range = { low: 900, high: 11e3, log: true, step: 6 };
  const values = Array.from({ length: lastPosition(range) + 1 }, (_, at) => valueAt(range, at));
  expect(values).toEqual([1000, 1500, 2200, 3300, 4700, 6800, 10000]);
  expect(valueAt({ ...range, step: 96 }, 1)).toBe(931);
});

test("ranges that make no sense are refused", () => {
  expect(mistakeInRange(log)).toBeNull();
  expect(mistakeInRange({ ...log, low: 0 })).toContain("above 0");
  expect(mistakeInRange({ ...linear, high: 0 })).toContain("above its start");
  expect(mistakeInRange({ ...linear, high: NaN })).toContain("numbers");
  expect(mistakeInRange({ ...linear, step: 1e-9 })).toContain("too small");
  expect(mistakeInRange({ ...linear, step: 11 })).toContain("larger");
});

test("a slider comes and goes, and moves what it belongs to", () => {
  const document = on([idOf("R1"), "value"], [null, "load"], [idOf("C1"), "value"]);
  // The capacitor has an expression, which no slider can move.
  expect(shownSliders(document).map(({ target }) => target.name)).toEqual(["R1", "load"]);
  expect(summaryOf(document)).toBe("R1 4.7k, load 4.7k");
  expect(on([null, "load"], [null, "load"])).not.toHaveProperty("sliders");
  const [first, second] = document.sliders ?? [];
  const slid = setSlid(setSlid(document, first!, "10k"), second!, "1k");
  expect(slid.components.find(({ name }) => name === "R1")?.values["value"]).toBe("10k");
  expect(slid.directives).toBe(".param load=1k\n.tran 1u 1m");
  expect(changeSlider(document, including(first!, 1e6)).sliders?.[0]?.high).toBe(1e6);
  expect(shownSliders({ ...document, directives: "" })).toHaveLength(1);
});

test("there is an end to sliders", () => {
  const names = Array.from({ length: MOST_SLIDERS + 1 }, (_, index) => `p${index}`);
  const many = { ...document, directives: names.map((name) => `.param ${name}=1`).join("\n") };
  const full = names.reduce((now, key) => toggleSlider(now, { component: null, key }), many);
  expect(full.sliders).toHaveLength(MOST_SLIDERS);
});

test("typed values are checked like those of the part", () => {
  const target = targetOf(document, { component: idOf("R1"), key: "value" })!;
  expect(mistakeInSlid(target, "3.3k")).toBeNull();
  expect(mistakeInSlid(target, "-1")).toContain("Resistance");
  expect(mistakeInSlid(target, "{r}")).toContain("not a number");
});

test("sliders are saved, and go with their parts", () => {
  const document = on([idOf("R1"), "value"], [null, "load"]);
  expect(parseSchematic(JSON.stringify(document))).toEqual(document);
  expect(remove(document, new Set([idOf("R1")])).sliders?.map(({ key }) => key)).toEqual(["load"]);
  const renamed = document.components.map((one) => ({ ...one, id: `x${one.id}` }));
  const { sliders: _none, ...plain } = document;
  const other = carriedSliders({ ...plain, components: renamed }, document);
  expect(other.sliders?.map(({ component }) => component)).toEqual([`x${idOf("R1")}`, null]);
});

test("sliders from elsewhere are checked", () => {
  const read = (more: object) =>
    parseSchematic(JSON.stringify({ ...document, sliders: [{ component: null, key: "load", ...linear, ...more }] })).sliders;
  expect(read({})).toHaveLength(1);
  expect(read({ component: "nobody" })).toBeUndefined();
  for (const wrong of [{ low: 20 }, { low: "1" }, { log: true, low: 1, step: 5 }, { key: 3 }]) {
    expect(() => read(wrong)).toThrow(/slider/);
  }
});
