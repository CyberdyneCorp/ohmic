// Both edges of a signal, ports left open, streams into arrays, and enumerations with a sign.
// Same in: none. Verilator has no streams into arrays, and takes the 0 after -1 for a wrap; Icarus
// Verilog has no `iff` and no streams. By hand from 6.19, 9.4.2, 11.4.14 and 23.3.2.2.
`timescale 1ns/1ns
module open(input logic a = 1, input logic b = 1);
    initial #1 $display("%b%b", a, b);
endmodule
module top;
    typedef enum logic signed [2:0] {LOW = -1, MIDDLE, HIGH} level_t;
    logic clk = 0, enable = 1;
    logic [2:0] count = 0;
    logic [3:0] parts [2];
    struct { logic [3:0] a [2]; logic [7:0] b; } mixed;
    level_t level = LOW;
    open usual();
    open left_open(.a(), .b(1'b0));
    always #2 clk = ~clk;
    always_ff @(edge clk iff enable) count <= count + 1;
    initial begin
        #1;
        for (int i = 0; i < 3; i++) begin $display("%0d %s", level, level.name()); level = level.next(); end
        parts = {>>{8'h34}}; $display("%h %h", parts[0], parts[1]);
        parts = {<<{8'h12}}; $display("%h %h", parts[0], parts[1]);
        mixed = {>>{16'h1234}}; $display("%h %h %h", mixed.a[0], mixed.a[1], mixed.b);
        #10 enable = 0;
        #6 $display("%0d", count);
        $finish;
    end
endmodule
