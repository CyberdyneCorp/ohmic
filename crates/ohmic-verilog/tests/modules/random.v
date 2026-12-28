// The random numbers of the standard, texts in variables, and `$timeformat`.
`timescale 1ns/1ps
module top;
    integer s, i, v, w;
    reg [79:0] text;
    reg [31:0] c;
    real x;
    initial begin
        for (i = 0; i < 5; i = i + 1) $display("%0d %h", $random, $random);
        s = 5;
        for (i = 0; i < 20; i = i + 1) begin
            $display("%0d %0d %0d", $random(s), $dist_uniform(s, -3, 30), $dist_normal(s, 10, 100));
            $display("%0d %0d %0d", $dist_exponential(s, 50), $dist_poisson(s, 7), $dist_chi_square(s, 5));
            $display("%0d %0d %0d", $dist_t(s, 3), $dist_erlang(s, 3, 60), s);
        end
        $display("%0d", {$random} % 100);
        v = $sscanf("12 ab 7f", "%d %s %h", i, text, c); $display("%0d %0d [%s] %h", v, i, text, c);
        v = $sscanf("12,x", "%d,%d", i, c); $display("%0d %0d %h", v, i, c);
        v = $sscanf("", "%d", i); $display("%0d", v);
        v = $sscanf("a=-5;b=1.25e1", "a=%d;b=%f", i, x); $display("%0d %0d %g", v, i, x);
        v = $sscanf("123456", "%2d%*1d%3h", i, w); $display("%0d %0d %h", v, i, w);
        $swrite(text, "v=%0d", 5); $display("[%s]", text);
        $sformat(text, "%h-%b", 8'h5a, 2'b10); $display("[%s]", text);
        $display("%0d", $test$plusargs("none"));
        #1234.567;
        $display("[%t] [%0t] [%t]", $time, $time, $realtime);
        $timeformat(-9, 2, " ns", 15); $display("[%t] [%0t] [%t]", $time, $time, $realtime);
        $timeformat(-6, 3, " us", 0); $display("[%t] [%0t]", $time, $realtime);
        $timeformat(-12, 1, " ps", 10); $display("[%t]", $realtime);
        $timeformat(-15, 0, "", 10); $display("[%t]", $realtime);
    end
    initial $printtimescale;
endmodule
