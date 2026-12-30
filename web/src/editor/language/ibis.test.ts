import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import { expect, test } from "vitest";
import { ibisLanguage, isIbis, isNetlist } from "./ibis";

const TAGS = { command: tags.meta, constant: tags.atom, number: tags.number, name: tags.name, operator: tags.operator };
const classes = tagHighlighter(
  [...Object.entries(TAGS), ["comment", tags.comment] as const].map(([name, tag]) => ({ tag, class: name })),
);

function styles(text: string): string[] {
  const found: string[] = [];
  const tree = ibisLanguage(TAGS).parser.parse(text);
  highlightTree(tree, classes, (from, to, style) => found.push(`${style}:${text.slice(from, to)}`));
  return found;
}

test("files are known by their ending", () => {
  expect(["a.ibs", "b/A.IBS", "a.ib", null].map(isIbis)).toEqual([true, true, false, false]);
  expect(["a.ibs", "a.va", "a.lib", null].map(isNetlist)).toEqual([false, false, true, true]);
});

test("keywords, numbers and comments have colours", () => {
  expect(styles("[Ramp] | speed\ndV/dt_r 1.2/0.5n NA\n-3.3 -78mA")).toEqual([
    ...["command:[Ramp]", "comment:| speed"],
    ...["name:dV", "operator:/", "name:dt_r", "number:1.2", "operator:/", "number:0.5n", "constant:NA"],
    ...["number:-3.3", "number:-78mA"],
  ]);
  expect(styles("Vinl = 0.8V\n1A2 3-state")).toEqual(["name:Vinl", "operator:=", "number:0.8V", "name:1A2", "name:3-state"]);
});
