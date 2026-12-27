import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import { expect, test } from "vitest";
import { isDigital, isVerilog, verilogLanguage } from "./verilog";

const TAGS = { number: tags.number, string: tags.string, command: tags.meta, keyword: tags.keyword, name: tags.name };
const classes = tagHighlighter(
  [...Object.entries(TAGS), ["comment", tags.comment] as const].map(([name, tag]) => ({ tag, class: name })),
);

/** The pieces of a text as `style:text`. */
function styles(kind: "analog" | "digital", text: string): string[] {
  const found: string[] = [];
  const tree = verilogLanguage(TAGS, kind).parser.parse(text);
  highlightTree(tree, classes, (from, to, style) => found.push(`${style}:${text.slice(from, to)}`));
  return found;
}

test("files are known by their ending", () => {
  expect(["a.v", "b/A.V", "a.va", "a.vams", "a.lib", null].map(isVerilog)).toEqual([true, true, true, true, false, false]);
  expect(["a.v", "a.va", null].map(isDigital)).toEqual([true, false, false]);
});

test("the two languages differ in words and numbers", () => {
  expect(styles("digital", "always #5 q <= 4'b1x0z; // go")).toEqual([
    ...["keyword:always", "number:5", "name:q", "number:4'b1x0z", "comment:// go"],
  ]);
  expect(styles("digital", "electrical 8'shFF")).toEqual(["name:electrical", "number:8'shFF"]);
  expect(styles("analog", "electrical always 1n")).toEqual(["keyword:electrical", "name:always", "number:1n"]);
  expect(styles("digital", '`define A $display("x")')).toEqual([
    ...["command:`define", "name:A", "command:$display", 'string:"x"'],
  ]);
});
