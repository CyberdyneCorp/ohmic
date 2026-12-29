// What a process misses while `suspend` holds it: events, but neither conditions nor delays (9.7).
// Same in: none. Icarus Verilog 12 has no processes, and Verilator 5.020 no `suspend`. Worked out by hand.
`timescale 1ns/1ns
module top;
  process p;
  event go;
  logic clk = 0;
  int x;
  initial begin
    fork begin p = process::self(); @go $display("%0t event", $time); end join_none
    #1 p.suspend();
    #1 ->go;
    #3 p.resume();
    #1 $display("%0t it waits again: %s", $time, p.status().name());
    ->go;
    #1;
    fork begin p = process::self(); @(posedge clk) $display("%0t edge", $time); end join_none
    #1 p.suspend(); clk = 1;
    #1 clk = 0; p.resume();
    #1 clk = 1;
    #1;
    fork begin p = process::self(); wait (x == 1) $display("%0t condition", $time); end join_none
    #1 p.suspend(); x = 1;
    #3 p.resume();
    #1;
    fork begin p = process::self(); #2 $display("%0t delay", $time); end join_none
    #1 p.suspend();
    #3 p.resume();
    #1 $finish;
  end
endmodule
