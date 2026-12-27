// One counter and a million clock edges.
`timescale 1ns/1ns
module top;
    reg clk = 0; reg [31:0] q = 0;
    always @(posedge clk) q <= q + 1;
    initial begin repeat (1000000) begin #5 clk = 1; #5 clk = 0; end $display("%0d", q); end
endmodule
