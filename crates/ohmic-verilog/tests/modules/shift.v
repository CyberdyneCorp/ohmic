// Shift registers: serial in, parallel in, and a linear feedback one.
`timescale 1ns/1ns
module shift #(parameter N = 8, parameter [N-1:0] SEED = 1) (input clk, input load, input sin, input [N-1:0] p, output reg [N-1:0] q, output sout);
    assign sout = q[N-1];
    initial q = SEED;
    always @(posedge clk) if (load) q <= p; else q <= {q[N-2:0], sin};
endmodule
module top;
    reg clk, load, sin;
    wire [7:0] q; wire s;
    wire [69:0] long; wire t;
    reg [15:0] lfsr;
    shift a(clk, load, s ^ q[5] ^ q[4] ^ q[3], 8'h5a, q, s);
    shift #(70, 70'h3_0123_4567_89ab_cdef) b(clk, 1'b0, s, 70'd0, long, t);
    integer i;
    initial begin
        lfsr = 16'hace1; clk = 0; load = 0; sin = 0;
        for (i = 0; i < 100; i = i + 1) begin
            #5 clk = 1; lfsr = {1'b0, lfsr[15:1]} ^ (lfsr[0] ? 16'hb400 : 16'h0);
            #5 clk = 0;
            load = i == 40;
            $display("%d %b %h %b %h", i, q, long, t, lfsr);
        end
        $finish(0);
    end
endmodule
