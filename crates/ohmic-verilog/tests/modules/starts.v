`timescale 1ns / 1ps
// What happens at the start, lines of `$write`, and functions in constants and beside them.
module flag(output y);
    reg r = 0;
    assign y = r;
endmodule

module above #(parameter N = 3) (output [7:0] y);
    function integer next(input integer x);
        next = x + 1;
    endfunction
    localparam M = next(N);
    assign y = M;
endmodule

module top;
    parameter P = 8'b0110_1101;
    event e;
    reg [7:0] n;
    reg [7:0] m [0:7];
    wire a;
    wire [7:0] b;
    wire [3:0] q;

    flag f(a);
    above g(b);

    function integer twice(input integer x);
        twice = x * 2;
    endfunction
    function [7:0] now(input dummy);
        now = n;
    endfunction
    localparam PART = P[twice(1) +: 3];

    wire [7:0] w = m[twice(1)];
    assign q[twice(1)] = 1;

    always @e $display("%0d: event", $time);
    initial begin
        #1 $display("%b %0d %b %b", a, b, PART, q);
        $write("one\ntwo ");
        $write("and three\n");
        #1 $write("four\n");
        m[2] = 7;
        #1 $display("%0d", w);
        n = 5;
        #(now(0)) $display("%0d", $time);
        n = 7;
        #(now(0)) $display("%0d", $time);
        -> e;
        #1 $display("%0d %0d", 4294967295 + 1, 5000000000 * 2);
        $display("[%s]", "µA");
    end
endmodule
