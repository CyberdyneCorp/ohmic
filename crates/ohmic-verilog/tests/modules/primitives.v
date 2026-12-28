// User-defined primitives with and without a state.
`timescale 1ns/1ns
primitive mux(o, s, a, b);
    output o; input s, a, b;
    table
    //  s a b : o
        0 1 ? : 1;
        0 0 ? : 0;
        1 ? 1 : 1;
        1 ? 0 : 0;
        x 0 0 : 0;
        x 1 1 : 1;
    endtable
endprimitive

primitive flip(q, d, clk, clear);
    output q; input d, clk, clear; reg q;
    initial q = 1'b1;
    table
        ?    ?    1 : ? : 0;
        1  (01)   0 : ? : 1;
        0    r    0 : ? : 0;
        1    p    0 : 1 : 1;
        0    p    0 : 0 : 0;
        ?    n    0 : ? : -;
        *    ?    0 : ? : -;
        ?    ? (?0) : ? : -;
    endtable
endprimitive

primitive latch(q, g, d);
    output q; reg q;
    input g, d;
    initial q = 1'bx;
    table
        1 0 : ? : 0;
        1 1 : ? : 1;
        0 ? : ? : -;
        x 0 : 0 : -;
        x 1 : 1 : -;
    endtable
endprimitive

module top;
    reg s, a, b, d = 0, clear = 0;
    reg clk = 0;
    wire o, q, l, late, faint;
    wire [1:0] v;
    integer i;
    mux m(o, s, a, b);
    mux #3 (late, s, a, b), (v[1], a, b, s);
    mux #(1, 2) w(faint, s, a, 1'b1);
    flip f(q, d, clk, clear), g(v[0], ~d, clk, 1'b0);
    latch t(l, clk, d);
    function bit3(input integer i);
        case (i % 4) 0: bit3 = 0; 1: bit3 = 1; 2: bit3 = 1'bx; default: bit3 = 1'bz; endcase
    endfunction
    initial begin
        for (i = 0; i < 64; i = i + 1) begin
            s = bit3(i); a = bit3(i >> 2); b = bit3(i >> 4);
            #4 $display("%b%b%b %b %b %b %b", s, a, b, o, late, v[1], faint);
        end
        // A clock, since what happens to the first values at time 0 depends on the order.
        #1 clk = 1;
        #1 clk = 0;
        for (i = 0; i < 200; i = i + 1) begin
            case ($random & 7)
                0, 1, 2: clk = ~clk;
                3: d = $random;
                4: clear = $random;
                5: clk = bit3($random & 3);
                6: d = bit3($random & 3);
                7: clear = bit3($random & 3);
            endcase
            #1 $display("%b%b%b %b %b %b", d, clk, clear, q, v[0], l);
        end
    end
endmodule
