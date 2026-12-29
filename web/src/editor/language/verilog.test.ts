import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import { expect, test } from "vitest";
import { isVerilog, type Kind, kindOf, verilogLanguage } from "./verilog";

const TAGS = { number: tags.number, string: tags.string, command: tags.meta, keyword: tags.keyword, name: tags.name };
const classes = tagHighlighter(
  [...Object.entries(TAGS), ["comment", tags.comment] as const].map(([name, tag]) => ({ tag, class: name })),
);

/** The pieces of a text as `style:text`. */
function styles(kind: Kind, text: string): string[] {
  const found: string[] = [];
  const tree = verilogLanguage(TAGS, kind).parser.parse(text);
  highlightTree(tree, classes, (from, to, style) => found.push(`${style}:${text.slice(from, to)}`));
  return found;
}

test("files are known by their ending", () => {
  expect(["a.v", "b/A.V", "a.va", "a.vams", "a.sv", "a.SVH", "a.lib", "a.svg", null].map(isVerilog)).toEqual([
    ...[true, true, true, true, true, true, false, false, false],
  ]);
  expect(["a.v", "A.V", "a.va", "a.vams", "a.sv", "a.svh"].map(kindOf)).toEqual(["digital", "digital", "analog", "mixed", "system", "system"]);
});

test("the two languages differ in words and numbers", () => {
  expect(styles("digital", "always #5 q <= 4'b1x0z; // go")).toEqual([
    ...["keyword:always", "number:5", "name:q", "number:4'b1x0z", "comment:// go"],
  ]);
  expect(styles("digital", "electrical 8'shFF")).toEqual(["name:electrical", "number:8'shFF"]);
  expect(styles("digital", "fork force uwire specify trireg")).toHaveLength(5);
  expect(styles("digital", "fork force")).toEqual(["keyword:fork", "keyword:force"]);
  expect(styles("analog", "defparam cell")).toEqual(["keyword:defparam", "name:cell"]);
  expect(styles("analog", "electrical always 1n")).toEqual(["keyword:electrical", "name:always", "number:1n"]);
  expect(styles("digital", '`define A $display("x")')).toEqual([
    ...["command:`define", "name:A", "command:$display", 'string:"x"'],
  ]);
});

test("a file with both halves has the words and numbers of both", () => {
  expect(styles("mixed", "analog V(a) <+ d === 1'b1 ? 1.5n : 0;")).toEqual([
    ...["keyword:analog", "name:V", "name:a", "name:d", "number:1'b1", "number:1.5n", "number:0"],
  ]);
  expect(styles("mixed", "electrical always connectrules merged")).toEqual([
    ...["keyword:electrical", "keyword:always", "keyword:connectrules", "keyword:merged"],
  ]);
  expect(styles("mixed", "nettype real volt")).toEqual(["keyword:nettype", "keyword:real", "name:volt"]);
  for (const kind of ["digital", "mixed"] as const) {
    expect(styles(kind, "wreal a = `wrealZState")).toEqual(["keyword:wreal", "name:a", "command:`wrealZState"]);
  }
});

test("SystemVerilog has more words and numbers, which are names in Verilog", () => {
  expect(styles("system", "always_ff logic '0 'x 10ns 8'hff")).toEqual([
    ...["keyword:always_ff", "keyword:logic", "number:'0", "number:'x", "number:10ns", "number:8'hff"],
  ]);
  expect(styles("system", "type_t'(a) wire")).toEqual(["name:type_t", "name:a", "keyword:wire"]);
  expect(styles("digital", "always_ff logic")).toEqual(["name:always_ff", "name:logic"]);
});
