// Everything that a value change dump can hold; Icarus Verilog 12 has written `parts.vcd`.
`timescale 1ns/100ps
module leaf(input clk, input [3:0] a, output reg [0:3] q);
  integer n;
  wire [7:0] both = {a, q};
  initial begin n = 0; q = 0; end
  always @(posedge clk) begin q <= a ^ q; n = n + 1; end
endmodule
module top;
  reg clk, en;
  reg [3:0] a;
  reg [7:0] memory[0:3];
  wire [0:3] q;
  tri [3:0] bus;
  assign bus = en ? a : 4'bz;
  leaf u1(.clk(clk), .a(a), .q(q));
  genvar i;
  generate
    for (i = 0; i < 2; i = i + 1) begin : gen
      wire w;
      assign #0.3 w = a[i];
    end
  endgenerate
  initial begin
    $dumpfile("parts.vcd");
    $dumpvars;
    clk = 0; a = 4'b01x0; en = 0; memory[0] = 1;
    #3.3 a = 5;
    #3 $dumpoff;
    #10 $dumpon;
    #4 en = 1;
    #3.7 $dumpall;
    #20 $finish;
  end
  always #1.7 clk = ~clk;
  always #5.1 begin
    a = a + 3;
    begin : inner
      reg z;
      z = a[0];
    end
  end
endmodule
