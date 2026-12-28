// Parts of variables that change, and what depends on them.
// Same in: none. Calculated by hand. Verilator 5.020 misses a change of a member
// or element, and Icarus Verilog 12 stops at the pattern.
`timescale 1ns/1ns
module twice(input logic [7:0] in [4], output logic [7:0] out [3:0]);
    always_comb for (int i = 0; i < 4; i++) out[i] = in[i] << 1;
endmodule
module top;
    typedef struct packed { logic [7:0] re, im; } complex_t;
    complex_t a = '{8'd3, 8'd1}, b = '{8'd2, 8'd5}, c;
    logic [7:0] u [4] = '{1, 2, 3, 4}, t [3:0];
    int i = 3;
    function automatic complex_t mul(complex_t a, complex_t b);
        mul.re = a.re * b.re - a.im * b.im;
        mul.im = a.re * b.im + a.im * b.re;
    endfunction
    assign c = mul(a, b);
    twice dut(u, t);
    initial begin
        #1 $display("%0d %0d %0d", c.re, c.im, t[3]);
        a.im = 0; u[i] = 100;
        #1 $display("%0d %0d %0d", c.re, c.im, t[3]);
    end
endmodule
