// Ports with other names outside, with several signals.
module split(.in({high, low}), .out(q), clk);
    input [3:0] high; input [1:0] low; input clk; output [5:0] q; reg [5:0] q;
    always @(posedge clk) q <= {low, high};
endmodule
module join2({a, b}, {y, z}, c);
    input [1:0] a; input b, c; output y; output [2:0] z;
    assign y = ^a ^ b, z = {a, b} & {3{c}};
endmodule
module top;
    reg [5:0] in = 6'b101101; reg clk = 0, c = 1;
    wire [5:0] out; wire [3:0] yz; wire [7:0] all; wire y; wire [2:0] z;
    split one(.clk(clk), .in(in), .out(out));
    join2 two(in[2:0], yz, c), three({in[4:3], c}, {y, z}, c);
    join2 row[1:0](in, all, c);
    initial begin
        #1 $display("%b %b %b %b %b", out, yz, y, z, all);
        clk = 1;
        #1 $display("%b %b %b %b %b", out, yz, y, z, all);
        in = 6'b010011; c = 0; clk = 0;
        #1 clk = 1;
        #1 $display("%b %b %b %b %b", out, yz, y, z, all);
    end
endmodule
