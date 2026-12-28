// Nets with real numbers: ports, arrays, expressions, delays, and events. Icarus Verilog reads them
// with -gverilog-ams.
`timescale 1ns/1ps
module add(output real y, input real a, input real b);
    always @(a or b) y = a + b;
endmodule
module twice(p, q);
    input p; output q;
    wreal p, q;
    assign q = p * 2;
endmodule
module half(x, y);
    input x; output y;
    wreal x, y;
    assign y = x + 0.5;
endmodule
module top;
    real r;
    reg q;
    wreal a = r / 2.0;
    wreal s, t, z, late, open;
    wreal k;
    wreal level = q ? 3.5 : -1.25;
    wreal arr [0:3];
    integer i;
    genvar g;
    generate
        for (g = 0; g < 4; g = g + 1) begin : row
            assign arr[g] = r * g;
        end
    endgenerate
    assign #1.5 late = r;
    add ad(s, a, 1.5);
    twice tw(a, t);
    half first(a, k), after_it(k, z);

    always @(t) $strobe("%0t s=%g t=%e k=%g z=%g %f %g", $realtime, s, t, k, z, a, arr[2]);
    always @(late) $display("%0t late %g", $realtime, late);
    always @(level) $display("%0t level %g", $realtime, level);
    initial begin
        $display("at first %g %g %g", late, open, arr[3]);
        r = 0.5; q = 0;
        #1 r = 1; q = 1;
        #1 r = 1;
        #2 r = -3.25;
        #1 r = 4;
        #4 for (i = 0; i < 4; i = i + 1) $display("%g", arr[i]);
        if (a) $display("a is true");
        if (a > 1.5 && s < 4) $display("in between");
        $display("%h", $realtobits(t));
        i = t; $display("%0d %g", i, open);
        $finish(0);
    end
endmodule
