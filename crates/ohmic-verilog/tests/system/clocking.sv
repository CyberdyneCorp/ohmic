// Clocking blocks: skews, drives and `##` (14).
// Same in: verilator. Icarus Verilog 12 has no clocking blocks.
`timescale 1ns/1ns
module dut(input logic clk, input logic [7:0] data, input logic valid, output logic [7:0] back, output logic ready);
  logic [1:0] n = 0;
  initial begin back = 0; ready = 0; end
  always @(posedge clk) begin
    n <= n + 1;
    ready <= n[0];
    if (valid) back <= data + 1;
  end
endmodule
module top;
  logic clk = 0, valid = 0, ready; logic [7:0] data = 0, back, wide = 3;
  always #5 clk = ~clk;
  dut d(.*);
  always #2 wide = wide + 1;
  default clocking cb @(posedge clk);
    default input #1step output #2;
    output data, valid;
    input ready, back;
    input #3 wide;
  endclocking
  always @(cb) $display("%0t back %0d ready %b wide %0d", $time, cb.back, cb.ready, cb.wide);
  always @(data or valid) $display("%0t data %0d valid %b", $time, data, valid);
  initial begin
    ##1 cb.valid <= 1; cb.data <= 10;
    ##1 cb.data <= 20;
    ##2 cb.data <= 30;
    #3 cb.data <= 40;
    $display("%0t now", $time);
    ##3;
    #1 $display("%0t end", $time); $finish;
  end
endmodule
