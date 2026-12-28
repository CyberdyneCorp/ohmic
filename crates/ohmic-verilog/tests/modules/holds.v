// `force`, `release`, and `assign` and `deassign` in procedures.
`timescale 1ns/1ns
module top;
    reg [3:0] a = 1, b = 2, v = 0;
    reg en = 0;
    wire [3:0] sum = a + b;
    wire [7:0] n;
    tri1 up;
    reg q, d = 0, clk = 0, reset = 0;
    real r = 1.5;
    assign n[3:0] = a;
    assign n[7:4] = b;
    assign up = en ? 1'b0 : 1'bz;
    always #5 clk = ~clk;
    always @(posedge clk) q <= d;
    always @(reset) if (reset) assign q = 0; else deassign q;

    initial repeat (140) #1 $strobe("%0t sum=%0d n=%h v=%0d up=%b q=%b r=%g", $time, sum, n, v, up, q, r);
    initial begin
        #1 force sum = 4'd4; force n[5:2] = 4'b1111;
        #1 a = 7; b = 3;
        #1 v = 5; force v = 4'd9; v = 2;
        #1 a = 8; v = 3;
        #1 release sum; release n;
        #1 release v;
        #1 v = 4;
        #1 force up = 0; force r = 2.5; r = 7;
        #1 en = 1; force v = 1;
        #1 en = 0; force v = 6; a = 9;
        #1 release up; release v; release r; a = 1;
        #1 r = 8;
        #1 assign v = 4'd3; v = 0;
        #1 v = 2;
        #1 assign v = 4'd5;
        #1 force v = 9;
        #1 deassign v;
        #1 release v; v = 7;
        #1 assign v = 4'd5;
        #1 deassign v;
        #1 v = 8;
        #1 force {sum[1:0], v} = 6'b010110;
        #1 a = 6;
        #1 release v; v = 0;
        #1 release sum;
    end
    initial begin
        #100 d = 1;
        #12 reset = 1;
        #20 reset = 0;
        #20 $finish(0);
    end
endmodule
