// The integer types, their signs, their two or four states, and the new numbers.
// Same in: icarus. Verilator has no `x` and no `z`.
`timescale 1ns/1ns
module top;
    logic l;
    logic [7:0] v = 'z;
    logic signed [7:0] sv = -8'sd3;
    bit b;
    bit [3:0] nibble;
    byte tiny = -1;
    byte unsigned plain = 8'hff;
    shortint half = 16'h8000;
    int whole = 32'h7fff_ffff;
    int unsigned count;
    longint wide = 64'h1234_5678_9abc_def0;
    integer old;
    reg [2:0] r;
    logic [71:0] big = '1;
    var logic q = 1'b1;

    initial begin
        #1;
        $display("%b %b %b %b %b %b", l, b, nibble, old === 32'bx, r, count);
        $display("%b %0d %0d %0d %0d %0d %0d", v, sv, tiny, plain, half, whole, wide);
        whole++;
        $display("%0d %h", whole, big);
        nibble = 4'b1x0z;
        $display("%b", nibble);
        v = 'x; $display("%b", v);
        v = '1; $display("%b", v);
        v = '0; $display("%b", v);
        v = 8'h80;
        sv = v; whole = sv; $display("%0d %0d", sv, whole);
        whole = v; $display("%0d", whole);
        tiny = 200; plain = 200; $display("%0d %0d %b", tiny, plain, tiny < plain);
        half = tiny * 300; $display("%0d", half);
        count = -1; $display("%0d %b", count, count > 0);
        wide = whole - 1000; $display("%0d", wide);
        l = 'z; b = l; $display("%b %b", l, b);
        big = 'x; $display("%b", big[70:66]);
        $display("%b", (v == '1) ? 4'd1 : '1);
        $display("%b", q);
    end
endmodule
