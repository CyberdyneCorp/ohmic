import { expect, test } from "vitest";
import { pretty } from "../view/labels";
import type { Parameter, Rule } from "./catalogue";
import { saturationCurrent } from "./models";
import { doubtAbout, mistakeIn, parseNumber } from "./values";

test.each([
  ["4.7k", 4700],
  ["10uF", 10e-6],
  ["10µF", 10e-6],
  ["1meg", 1e6],
  ["1MEGohm", 1e6],
  ["1M", 1e-3],
  ["1mil", 25.4e-6],
  ["-3", -3],
  [".5", 0.5],
  ["1e3", 1000],
  ["1e-3k", 1],
  ["5V", 5],
  ["100Ω", 100],
  ["2T", 2e12],
  ["4k7", null],
  ["", null],
  ["k", null],
  ["1 2", null],
  ["{r}", null],
])("%s is %s", (text, value) => {
  const parsed = parseNumber(text);
  if (value === null) expect(parsed).toBeNull();
  else expect(parsed).toBeCloseTo(value, 12 - Math.round(Math.log10(Math.abs(value))));
});

const parameter = (rule: Rule, more: Partial<Parameter> = {}): Parameter => ({
  key: "x",
  label: "X",
  unit: "",
  initial: "",
  rule,
  ...more,
});

test.each<[Rule, string, string | null]>([
  ["positive", "1k", null],
  ["positive", "0", "more than 0"],
  ["positive", "{2*r}", null],
  ["positive", "", "missing"],
  ["not-negative", "0", null],
  ["not-negative", "-1", "negative"],
  ["number", "-1", null],
  ["number", "4k7", "write 4.7k"],
  ["number", "a lot", "not a number"],
  ["percent", "101", "from 0 to 100"],
  ["percent", "{p}", "not a number"],
  ["points", "0 0 1m 5", null],
  ["points", "0,0 1m,5", null],
  ["points", "0 0 1m", "every time"],
  ["points", "1m 0 0 5", "grow"],
  ["points", "0 x", "numbers"],
  ["model", "my model", "one word"],
  ["model", "2n2222", null],
  ["model", "q2n2222", null],
])("%s: %s", (rule, text, mistake) => {
  const found = mistakeIn(parameter(rule), text);
  if (mistake === null) expect(found).toBeNull();
  else expect(found).toContain(mistake);
});

test("optional values and choices", () => {
  expect(mistakeIn(parameter("positive", { optional: true }), " ")).toBeNull();
  const choice = parameter("number", { choices: ["DC", "sine"] });
  expect(mistakeIn(choice, "DC")).toBeNull();
  expect(mistakeIn(choice, "square")).toContain("cannot be");
});

test("values that are rarely meant", () => {
  expect(doubtAbout(parameter("number"), "10M")).toContain("milli");
  expect(doubtAbout(parameter("number", { unit: "F" }), "1F")).toContain("femto");
  expect(doubtAbout(parameter("number", { unit: "F" }), "1uF")).toBeNull();
});

test("an LED carries its current at its voltage", () => {
  const is = Number(saturationCurrent(2, 20e-3, 0.5, 2));
  const drop = 2 * 0.025865 * Math.log(20e-3 / is + 1) + 20e-3 * 0.5;
  expect(drop).toBeCloseTo(2, 3);
});

test.each([
  ["4.7k", "Ω", "4.7 kΩ"],
  ["1meg", "Ω", "1 MΩ"],
  ["10u", "F", "10 µF"],
  ["1M", "Ω", "1 mΩ"],
  ["12", "V", "12 V"],
  ["{r}", "Ω", "{r}"],
  ["3.69030941553353e-11", "H", "36.9 pH"],
  ["0.266535044422507", "Ω", "266.5 mΩ"],
  ["100.00000", "Ω", "100 Ω"],
  ["0.0000000", "V", "0 V"],
])("%s and %s are shown as %s", (text, unit, shown) => {
  expect(pretty(text, unit)).toBe(shown);
});
