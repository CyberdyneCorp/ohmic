// Real variables in a file: small, large and negative numbers, and the file switched off.
`timescale 1ns/1ns
module top;
  real level;
  realtime moment;
  reg [3:0] count;
  initial begin
    $dumpfile("reals.vcd");
    $dumpvars;
    level = 0.1; count = 0; moment = 0;
    #5 level = 1.0 / 3; count = 3;
    #5 level = 0.25e-20; moment = $realtime;
    #5 level = 0.25e-20;
    $dumpoff;
    #5 level = 7;
    #5 $dumpon;
    #5 level = -2.5e30;
    #1 $dumpall;
    #5 $finish;
  end
endmodule
