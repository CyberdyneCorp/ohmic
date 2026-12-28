// Delays of paths through modules. The expected text comes from `iverilog -gspecify`.
`timescale 1ns/1ns
module gate(input a, b, output y);
  assign y = a & b;
  specify specparam ta = 3; (a => y) = ta; (b => y) = (5, 2); endspecify
endmodule
module ff(input clk, d, rst, output reg q);
  always @(posedge clk or posedge rst) if (rst) q <= 0; else q <= d;
  specify (posedge clk => (q +: d)) = (4, 6); (rst *> q) = 1; endspecify
endmodule
module mode(input a, m, output y);
  assign y = a ^ m;
  specify if (m) (a => y) = 7; ifnone (a => y) = 2; (m => y) = 4; endspecify
endmodule
module top; reg a=0,b=0,c=0,rst=0; wire y,q,z;
 gate g(a,b,y); ff f(c,a,rst,q); mode m(a,b,z);
 initial begin
  #20 a=1; #20 b=1; #20 b=0; #20 b=1; #20 a=0; #20 a=1; b=0; #20 b=1; #1 b=0; #20 a=0; b=1; #20 a=1;
  #20 c=1; #20 rst=1; #20 rst=0; c=0; #20 c=1; #20 a=0; c=0; #20 c=1;
  #20 $finish(0); end
 always @(y) $display("y %b %0t",y,$time); always @(q) $display("q %b %0t",q,$time);
 always @(z) if ($time > 9) $display("z %b %0t",z,$time);
endmodule
