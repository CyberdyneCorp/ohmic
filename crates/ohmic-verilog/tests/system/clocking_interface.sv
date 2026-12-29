// A program that drives a design through the clocking block of an interface (14, 24 and 25.5).
// Same in: none. Verilator 5.020 has no clocking blocks in a `modport`. Checked by hand.
`timescale 1ns/1ns
interface bus_if(input logic clk);
  logic [7:0] data, back;
  logic valid = 0, ready;
  clocking cb @(posedge clk);
    default input #1step output #2;
    output data, valid;
    input ready, back;
  endclocking
  clocking mon @(posedge clk);
    input data, valid;
  endclocking
  modport tb(clocking cb);
  modport dut(input clk, data, valid, output ready, back);
endinterface
module dut(bus_if.dut b);
  logic [1:0] n = 0;
  always_ff @(posedge b.clk) begin
    n <= n + 1;
    b.ready <= n[0];
    if (b.valid) b.back <= b.data + 1;
  end
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_if b(clk);
  dut d(b);
  test t(b);
  always @(b.data or b.valid) $display("%0t data %0d valid %b", $time, b.data, b.valid);
endmodule
program test(bus_if.tb b);
  default clocking cycles @(b.cb); endclocking
  initial begin
    ##1 b.cb.valid <= 1; b.cb.data <= 10;
    ##1 $display("%0t back %0d ready %b", $time, b.cb.back, b.cb.ready);
    b.cb.data <= 20;
    ##1 $display("%0t back %0d ready %b", $time, b.cb.back, b.cb.ready);
    b.cb.data <= ##2 30;
    repeat (4) begin @(b.cb); $display("%0t back %0d", $time, b.cb.back); end
    #3 b.cb.data <= 40;
    $display("%0t now", $time);
    ##3 $display("%0t back %0d", $time, b.cb.back);
  end
endprogram
