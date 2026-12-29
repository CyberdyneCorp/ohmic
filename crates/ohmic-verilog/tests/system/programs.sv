// Programs run after all others at a time, and end the simulation (24).
// Same in: none. Verilator 5.020 treats a program like a module. Checked by hand.
`timescale 1ns/1ns
module top;
  logic clk = 0; logic [3:0] q = 0;
  always #5 clk = ~clk;
  always @(posedge clk) q <= q + 1;
  test t(clk, q);
  other o(clk);
  final $display("%0t final", $time);
endmodule
program test(input logic clk, input logic [3:0] q);
  int k;
  task wait_clk(int n); repeat (n) @(posedge clk); endtask
  initial begin
    @(posedge clk) $display("%0t q %0d", $time, q);
    wait_clk(2); $display("%0t q %0d", $time, q);
    k <= 5; #0 $display("k %0d", k); #1 $display("k %0d", k);
  end
  initial begin
    fork forever #7 $display("%0t loop", $time); join_none
    #30 $display("%0t second", $time);
  end
  final $display("test ends");
endprogram
program other(input logic clk);
  initial begin repeat (6) @(posedge clk); $display("%0t exit", $time); $exit; $display("never"); end
  initial forever #20 $display("%0t other", $time);
endprogram
