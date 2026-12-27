// Several lists of scopes, levels and signals at one time.
`timescale 1ns/1ns
module leaf(input [3:0] a, output [3:0] y);
  wire [3:0] inner = ~a;
  assign y = inner;
endmodule
module middle(input [3:0] a, output [3:0] y);
  wire [3:0] own = a + 1;
  leaf deep(own, y);
endmodule
module top;
  reg [3:0] a;
  wire [3:0] y, unseen;
  middle m1(a, y);
  middle m2(a, unseen);
  initial begin
    $dumpfile("lists.vcd");
    $dumpvars(1, m1);
    $dumpvars(2, m2, a);
    for (a = 0; a < 9; a = a + 1) #2;
    $finish;
  end
endmodule
