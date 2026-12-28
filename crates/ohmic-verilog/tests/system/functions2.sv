// Functions with structures, in continuous assignments and for constants.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    typedef struct packed { logic [7:0] re, im; } complex_t;
    typedef struct { int low, high; } range_t;
    function automatic complex_t mul(complex_t a, complex_t b);
        mul.re = a.re * b.re - a.im * b.im;
        mul.im = a.re * b.im + a.im * b.re;
    endfunction
    function automatic range_t widen(input range_t r, input int by = 1);
        range_t out = r;
        out.low -= by; out.high += by;
        return out;
    endfunction
    function automatic int log(input int n);
        int r = 0;
        while (n > 1) begin n >>= 1; r++; end
        return r;
    endfunction
    function automatic logic [7:0] reversed(input logic [7:0] x);
        for (int i = 0; i < 8; i++) reversed[i] = x[7 - i];
    endfunction
    localparam int W = log(300);
    logic [W-1:0] sized = '1;
    complex_t a = '{8'd3, 8'd1}, b = '{8'd2, 8'd5}, c;
    range_t r = '{low: 0, high: 10};
    logic [7:0] x = 8'b0001_0111, y;
    assign c = mul(a, b);
    assign y = reversed(x);
    initial begin
        #1 $display("%0d %0d %0d", c.re, c.im, W);
        r = widen(widen(r), 5); $display("%0d %0d", r.low, r.high);
        $display("%b %b", y, sized);
        x = 1; #1 $display("%b", y);
    end
endmodule
