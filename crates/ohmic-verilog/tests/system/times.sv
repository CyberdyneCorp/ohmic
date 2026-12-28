// Numbers with a unit of time.
// Same in: icarus. Verilator cuts `$time` instead of rounding it, and ignores the time in `y <= #2ns 1`.
`timescale 1ns/1ps
module top;
    timeunit 1ns;
    timeprecision 1ps;
    realtime t;
    logic y = 0;
    initial begin
        #10ns $display("%0t", $time);
        #0.5us $display("%0t", $time);
        #1500ps $display("%0t %.3f", $time, $realtime);
        t = 2.5ns; $display("%.3f", t);
        #t $display("%.3f", $realtime);
        y <= #2ns 1;
        #1ns $display("%b", y);
        #1.5ns $display("%b", y);
    end
endmodule
