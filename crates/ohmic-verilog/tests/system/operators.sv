// Assignments with operators, wildcards, sets, casts and queries.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    logic [7:0] a = 8'h3c, b;
    logic signed [7:0] s = -100;
    int i = 5;
    real x;
    initial begin
        #1;
        a += 8'd5; $display("%h", a);
        a -= 1; $display("%h", a);
        a *= 3; $display("%h", a);
        a /= 7; $display("%h", a);
        a %= 10; $display("%h", a);
        a |= 8'hf0; $display("%h", a);
        a &= 8'h5f; $display("%h", a);
        a ^= '1; $display("%h", a);
        a <<= 2; $display("%h", a);
        a >>= 1; $display("%h", a);
        s >>>= 2; $display("%0d", s);
        s <<<= 1; $display("%0d", s);
        i++; ++i; $display("%0d", i);
        i--; --i; i--; $display("%0d", i);
        a = 8'b1010_0101;
        $display("%b %b %b", a ==? 8'b1x1z_0101, a ==? 8'b0xxx_xxxx, a !=? 8'b0xxx_xxxx);
        b = 8'b1010_1101;
        $display("%b %b %b", i inside {1, 3, [4:7]}, i inside {1, 3}, i inside {[5:$bits(a)]});
        $display("%b", a inside {8'b1010_????});
        $display("%0d %0d %0d", signed'(a), unsigned'(s), 4'(a));
        $display("%0d %0d", int'(2.6), byte'(300));
        x = real'(i) / 2; $display("%.2f", x);
        $display("%0d %0d %0d %0d", $clog2(1), $clog2(8), $clog2(9), $bits(a));
        $display("%0d %b %b", $countones(a), $onehot(8'h10), $onehot0(8'h11));
        $display("%b", $isunknown(a));
        $display("%b %b", 1'b1 -> 1'b0, 1'b0 <-> 1'b0);
        $display("%b", {<<{8'b1100_1010}});
        $display("%h", {<<4{16'h1234}});
        $display("%h", {<<8{32'h12345678}});
        {<<4{a, b}} = 16'h1234; $display("%h %h", a, b);
        $display("%b", {4{2'b10}} == 8'haa);
    end
endmodule
