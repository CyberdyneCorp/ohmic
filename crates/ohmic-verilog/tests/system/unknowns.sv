// What is not known, where Verilator has only 0 and 1.
// Same in: none. Icarus Verilog 12 differs in two values: by 7.2.1 `p.b` is 0, and
// by 11.4.3 `5 + 4'b10xz` is all `x`, which an `int` keeps as 0.
`timescale 1ns/1ns
module top;
    typedef enum logic [1:0] {A = 1, B} state_t;
    typedef enum bit [1:0] {C = 1, D} other_t;
    state_t s;
    other_t o;
    struct packed { logic a; bit b; logic [1:0] c; } p;
    logic [3:0] v = 4'b10xz;
    bit [3:0] b;
    int i;
    logic [3:0] m [2];
    logic [0:3] w;
    initial begin
        #1 $display("%b %b %b %b", s, o, p, p.b);
        b = v; $display("%b", b);
        i = v; $display("%b", i);
        $display("%b %b %b", v ==? 4'b10xx, v ==? 4'b10x1, v ==? 4'b0xxx);
        $display("%b %b", v !=? 4'b1xxx, 4'b1000 ==? v);
        $display("%b %b", $isunknown(v), $countones(v));
        $display("%b", m[1]);
        i = 'x; $display("%0d", m[i]);
        m[i] = 3; m[0] = 1; $display("%b %b", m[0], m[1]);
        p = '1; p.c = 'x; $display("%b", p);
        s = state_t'(2'b1x); $display("%b", s);
        if (v[1]) $display("wrong"); else $display("else");
        $display("%b", v[1] ? 4'b1100 : 4'b1010);
        w = v; $display("%b %b", w[0], w[2:3]);
        casez (v) 4'b1?0?: $display("a"); 4'b10?1: $display("b"); default: $display("c"); endcase
        i = 5; i += v; $display("%b", i);
        b++; $display("%b", b);
        v++; $display("%b", v);
    end
endmodule
