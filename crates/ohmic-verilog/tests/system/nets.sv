// Nets of a type, and variables that something drives.
// Same in: none. Verilator has no `z`, and Icarus Verilog 12 does not know the assignment
// to parts of a variable. The values follow from table 6-2.
`timescale 1ns/1ns
module driver #(parameter int N = 1)(input logic on, inout wire logic [3:0] bus);
    assign bus = on ? 4'(N) : 'z;
endmodule
module top;
    typedef struct packed { logic a; logic [2:0] b; } word_t;
    wire word_t w;
    wire logic [3:0] bus;
    tri logic [3:0] other = 4'b1zz0;
    logic first = 0, second = 0;
    logic [3:0] v, half;
    assign w = '{a: 1, b: 3'd5};
    assign v = w + 1;
    assign half[1:0] = w.b[1:0];
    assign half[3:2] = '1;
    driver #(3) one(first, bus);
    driver #(5) two(.on(second), .bus);
    initial begin
        #1 $display("%b %0d %b %b %b", w.a, w.b, v, half, bus);
        first = 1; #1 $display("%b", bus);
        first = 0; second = 1; #1 $display("%b", bus);
        first = 1; #1 $display("%b", bus);
        $display("%b", other);
    end
endmodule
