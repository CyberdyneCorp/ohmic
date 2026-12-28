import { expect, test } from "vitest";
import { wholeNumber } from "./arithmetic";
import { moduleOf, modulesIn, PortError } from "./verilog";

const ports = (source: string, name = "m", given: [string, number][] = []) =>
  moduleOf(source, name, new Map(given)).ports.map(({ name: port, isOutput, width }) => `${isOutput ? "out" : "in"} ${port} ${width}`);

const failure = (source: string, name = "m"): string => {
  try {
    moduleOf(source, name);
  } catch (error) {
    if (error instanceof PortError) return error.message;
    throw error;
  }
  return "";
};

test("ports with their directions in the head", () => {
  const source = `// module wrong (input x);
    \`timescale 1ns / 1ps
    /* module worse (input y); */
    module m #(parameter bits = 8, parameter integer half = bits / 2) (
      input clk, reset, // two of them
      (* keep *) input wire signed [bits-1:0] a,
      output reg [half-1:0] b, c,
      output done
    ); initial $display("module no (input z);"); endmodule`;
  expect(ports(source)).toEqual(["in clk 1", "in reset 1", "in a 8", "out b 4", "out c 4", "out done 1"]);
  expect(ports(source, "m", [["bits", 4]])).toEqual(["in clk 1", "in reset 1", "in a 4", "out b 2", "out c 2", "out done 1"]);
  expect(modulesIn(source)).toEqual(["m"]);
});

test("ports with their directions in the body, in the order of the head", () => {
  const source = "module m(y, a); parameter n = 3; output [0:n] y; input a; wire a; endmodule module other; endmodule";
  expect(ports(source)).toEqual(["out y 4", "in a 1"]);
  expect(ports(source, "m", [["n", 1]])).toEqual(["out y 2", "in a 1"]);
  expect(ports(source, "other")).toEqual([]);
});

test("macros give widths, and a localparam cannot be set", () => {
  const source = "`define WIDTH 6\nmodule m #(localparam top = `WIDTH - 1) (input [top:0] a, inout b); endmodule";
  expect(ports(source, "m", [["top", 1]])).toEqual(["in a 6", "out b 1"]);
});

test("only the branches of `ifdef that count are read", () => {
  const source = "`ifdef WIDE\nmodule m(input [7:0] a);\n`elsif THIN\nmodule m(input [1:0] a);\n`else\nmodule m(input [3:0] a);\n`endif\nendmodule";
  expect(ports(source)).toEqual(["in a 4"]);
  expect(ports(`\`define WIDE\n${source}`)).toEqual(["in a 8"]);
  expect(ports(`\`define THIN\n${source}`)).toEqual(["in a 2"]);
  expect(ports(`\`define THIN\n\`undef THIN\n${source}`)).toEqual(["in a 4"]);
  expect(ports("`ifndef A\n`ifdef B\nmodule n; endmodule\n`endif\n`define A 2\n`endif\nmodule m(input [`A:0] a `ifdef B , b `endif ); endmodule")).toEqual(["in a 3"]);
});

test("macros can use others, and functions have inputs of their own", () => {
  const source = "`define W 4\n`define TOP (`W-1)\n`define ME `ME\nmodule m(a, y); function f; input [7:0] a; f = a; endfunction input [`TOP:0] a; output y; endmodule";
  expect(ports(source)).toEqual(["in a 4", "out y 1"]);
});

test("ports of SystemVerilog", () => {
  const source = `package p; localparam int W = 4; endpackage
    module automatic m import p::*; #(parameter int bits = 8) (
      input bit clk, input int a, byte b,
      output var logic [bits-1:0] q = '0, output longint unsigned n
    ); endmodule`;
  expect(ports(source)).toEqual(["in clk 1", "in a 32", "in b 8", "out q 8", "out n 64"]);
  expect(failure("module m(input state_t a); endmodule")).toContain("cannot be read here");
});

test("types and constants of packages", () => {
  const source = `package p;
      localparam int W = 4;
      typedef enum logic [1:0] {A, B, C} state_t;
      typedef enum {D, E} open_t;
      typedef logic [W-1:0] word_t;
      typedef struct packed { state_t state; logic valid; word_t [1:0] unread; } odd_t;
      typedef struct packed { state_t state; logic valid; word_t data; } bus_t;
      typedef union packed { word_t whole; logic [1:0][1:0] pairs; } both_t;
    endpackage
    module m import p::*; (input state_t s, output p::word_t w, output bus_t b, open_t o, input both_t u, input logic [W:0] v); endmodule`;
  expect(ports(source)).toEqual(["in s 2", "out w 4", "out b 7", "out o 32", "in u 4", "in v 5"]);
  // This one is left to the simulator.
  expect(failure(source.replace("input state_t s", "input odd_t s"))).toContain("cannot be read here");
});

test("says why the pins are not known", () => {
  expect(failure("module a(input x); endmodule module b; endmodule")).toBe("the source has no module m, only a, b");
  expect(failure("")).toBe("the source has no module m");
  expect(failure("module m(input [f(2):0] a); endmodule")).toBe("how many bits a has cannot be told from [f(2):0]");
  expect(failure("module m(input [99:0] a); endmodule")).toBe("a has 100 bits, and a port can have 64");
  expect(failure("module m(a, b); input a; endmodule")).toBe("m does not say whether b is an input or an output");
  expect(failure("module m(input a [3:0]); endmodule")).toContain("cannot be read here");
  expect(failure("module m(input a, bus.master b); endmodule")).toContain("cannot be read here");
});

test.each([
  ["2 + 3 * 4", 14],
  ["(2 + 3) * 4 - 1", 19],
  ["-2 ** 2 + 7 % 4", 7],
  ["1 << 3", 8],
  ["7 / 2", 3],
  ["$clog2(9)", 4],
  ["8'hff + 'd1", 256],
  ["1_000", 1000],
  ["n - 1", 4],
  ["m", null],
  ["1 / 0", null],
  ["2 +", null],
  ["(2", null],
  ["2 3", null],
  ["a ? 1 : 2", null],
  ["", null],
])("%s is %s", (text, value) => {
  expect(wholeNumber(text, new Map([["n", 5]]))).toBe(value);
});
