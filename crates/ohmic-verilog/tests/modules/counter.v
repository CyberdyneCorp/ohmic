// A counter with load and enable, and its test.
`timescale 1ns/1ps
module counter #(parameter WIDTH = 4) (
    input clk, input rst_n, input en, input load, input [WIDTH-1:0] d,
    output reg [WIDTH-1:0] q, output carry
);
    assign carry = en & (&q);
    always @(posedge clk or negedge rst_n)
        if (!rst_n) q <= 0;
        else if (load) q <= d;
        else if (en) q <= q + 1'b1;
endmodule

module top;
    reg clk = 0, rst_n = 1, en = 0, load = 0;
    reg [7:0] d = 8'hf0;
    wire [3:0] low, high;
    wire carry, over;
    wire [2:0] three;
    counter first (clk, rst_n, en, load, d[3:0], low, carry);
    counter second (.clk(clk), .rst_n(rst_n), .en(carry), .load(load), .d(d[7:4]), .q(high), .carry(over));
    counter #(.WIDTH(3)) third (.clk(clk), .rst_n(rst_n), .en(en), .load(1'b0), .d(3'b0), .q(three), .carry());
    always #5 clk = ~clk;
    initial begin
        #1 $display("%b %b %b", low, high, over);
        #1 rst_n = 0;
        #2 rst_n = 1; en = 1;
        #1 $strobe("%0t strobe %h%h", $time, high, low);
        #200 load = 1;
        #10 load = 0;
        #300 en = 0;
        #20 $finish(0);
    end
    always @(negedge clk) $display("%0t %h%h %b %0d", $time, high, low, over, three);
endmodule
