`timescale 1ns/10ps
// Real variables, functions with them, and what becomes of them in vectors.
module top;
    real a, b, list [0:3];
    realtime t;
    parameter real HALF = 1, SHARE = HALF / 4;
    integer i;
    reg [7:0] r;
    reg signed [15:0] s;
    reg [3:0] u;
    wire [7:0] w = a * 2.0;
    wire more = a > b;
    function real mean(input real x, input real y);
        mean = (x + y) / 2;
    endfunction
    function integer near(input real x);
        near = x;
    endfunction
    task twice(input real x, output real y);
        y = 2 * x;
    endtask
    always @(a) $display("a is %g at %g, w is %0d, more is %b", a, $realtime, w, more);
    initial begin
        $display("%g %f %e %0d", a, b, SHARE, near(2.5));
        a = 1; b = 2;
        #1.5 a = mean(a, b);
        twice(a, b);
        #0 $display("%g %g %b", a, b, a == 1.5 && b != a);
        r = a + 0.75; s = -2.5; $display("%0d %0d", r, s);
        s = -2.4; $display("%0d %0d %0d", s, $rtoi(-2.7), $rtoi(1e3 / 7));
        for (i = 0; i < 4; i = i + 1) list[i] = i / 2.0 - $itor(i) / 4;
        $display("%g %g %g %g", list[0], list[1], list[2], list[3]);
        t = $realtime;
        #(a) $display("%g %g", $realtime - t, $realtime);
        #(a / 7) $display("%g", $realtime);
        u = 4'b1x01; a = u; $display("%g %g", a, $bitstoreal($realtobits(0.1)));
        a = 0.1; if (a) $display("yes"); if (!a) $display("no");
        a = a ? 7.5 : 1; b = -a;
        $display("%g %g %b %b", a, b, a <= b, a >= 7.5);
        $display("%h %h", $realtobits(1.0), $realtobits(-2.5));
        $display("%.6f %.6f %.6f", $sqrt(2.0), $pow(2.0, 0.5), 2.0 ** 0.5);
        $display("%.6f %.6f %.6f", $ln(10), $exp(1), $atan2(1.0, -1.0));
        $display("%0d %5.2f|%-8.3e|%0t", 3.7, 3.14159, 12345.678, $realtime);
        $display("%g %g %g", $itor(2.5), $itor(-1.25), $itor(b) / 2);
        repeat (3) begin #0.25 a = a + 0.5; list[r] = a; end
        r = 200; a = r; #1 s = 1e4; b = s * 1.5; $display("%g %g", a, b);
    end
endmodule
