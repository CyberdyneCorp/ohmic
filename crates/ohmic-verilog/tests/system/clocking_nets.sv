// Clocking blocks with nets, `inout`, `##0` and samples of the present time (14).
// Same in: none. Verilator 5.020 has no `inout` and no `##0` there. Checked by hand.
`timescale 1ns/1ns
module top;
  logic clk = 0, d = 0; logic [3:0] q = 0, late = 5, w; wire [3:0] net; int n = 0;
  assign net = w;
  always #5 clk = ~clk;
  default clocking cb @(posedge clk);
    input #1step a = q; input #0 z = q; input #3 e = late;
    output #1 d; inout w;
  endclocking
  always @(posedge clk) q <= q + 1;
  always #2 late = late + 1;
  always @(cb) $display("%0t cb %0d %0d %0d", $time, cb.a, cb.z, cb.e);
  always @(d) $display("%0t d %b", $time, d);
  always @(w) $display("%0t w %0d", $time, w);
  initial begin
    cb.w <= 3;
    @(cb); cb.d <= 1; cb.w <= 9;
    ##2 cb.d <= 0;
    ##0 $display("%0t zero", $time);
    #1 ##0 $display("%0t next", $time);
    n = 2; ##n $display("%0t two", $time);
    $display("w %0d", cb.w);
    @(posedge cb.a[2]) $display("%0t bit", $time);
    $finish;
  end
endmodule
