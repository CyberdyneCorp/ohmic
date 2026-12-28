// `$monitor` shows what has changed at the end of a point of time.
`timescale 1ns/1ns
module top;
    reg [3:0] a = 0;
    reg b;
    real r = 0.5;
    initial $monitor("%0t a=%0d b=%b r=%g", $time, a, b, r);
    initial begin
        #1 a = 1; a = 2;
        #1 a = 3; a = 2;
        #1 b = 0; r = 1.5;
        #1;
        #1 $monitoroff; a = 5;
        #1 a = 6;
        #2 $monitoron;
        #1 a = 7;
        #1 $monitorh(a, , b); a = 12;
        #1 a = 13;
        #5 a = 1; $strobe("strobe %0d", a);
    end
endmodule
