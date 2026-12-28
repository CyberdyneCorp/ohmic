// Packed and unpacked structures and unions.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    typedef struct packed { logic [3:0] op; logic signed [7:0] value; bit flag; } word_t;
    typedef struct { int number; logic [3:0] bits; word_t inner; } record_t;
    typedef union packed { logic [31:0] all; logic [3:0][7:0] bytes; struct packed { logic [15:0] high, low; } halves; } view_t;
    word_t w, x;
    word_t [1:0] pair;
    record_t r, s;
    record_t list [3];
    view_t u;

    initial begin
        #1;
        $display("%0d", $bits(word_t));
        w = '{op: 4'h9, value: -5, flag: 1};
        $display("%b %0d %0d %b", w, w.op, w.value, w.flag);
        w.value[3:0] = 4'h0; $display("%b %0d", w, w.value);
        x = w; x.op = '1;
        pair = {x, w};
        $display("%b", pair);
        $display("%b %0d", pair[1].op, pair[0].value);
        pair[0].value = 7; pair[1][0] = 0;
        $display("%b", pair);
        w = 13'h1fff; $display("%0d", w.value + 1);
        r = '{number: 5, bits: 4'ha, inner: '{1, 2, 0}};
        s = r; s.number += 2; s.inner.op = 4'hf;
        $display("%0d %h %b", r.number, r.bits, r.inner);
        $display("%0d %h %b", s.number, s.bits, s.inner);
        $display("%b %b", r == s, r != s);
        list[1] = s; list[0] = '{default: 0}; list[2] = '{number: 9, default: '1};
        for (int i = 0; i < 3; i++) $display("%0d %h %b", list[i].number, list[i].bits, list[i].inner);
        u.all = 32'h0123_4567;
        $display("%h %h %h %h", u.bytes[3], u.bytes[0], u.halves.high, u.halves.low);
        u.bytes[1] = 8'hee; $display("%h", u.all);
        u.halves.high = 16'hffff; $display("%h", u);
    end
endmodule
