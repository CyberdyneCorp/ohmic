// Nets with real numbers in a file, also at the ports of an instance.
`timescale 1ns/1ns
module double(input wreal a, output wreal y);
  assign y = 2 * a;
endmodule
module top;
  real r;
  wreal net;
  wreal twice;
  assign #2 net = r;
  double d(net, twice);
  initial begin
    $dumpfile("real_nets.vcd");
    $dumpvars;
    r = 0.75;
    #5 r = -1.0e-7;
    #5 r = 1.0e9;
    #1 r = 3;
    #5 $finish;
  end
endmodule
