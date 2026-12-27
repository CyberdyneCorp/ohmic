// Sixteen linear feedback registers with adders of single gates.
`timescale 1ns/1ns
module full_adder(input a, b, ci, output s, co);
    wire p, g, h;
    xor (p, a, b); xor (s, p, ci); and (g, a, b); and (h, p, ci); or (co, g, h);
endmodule
module stage #(parameter SEED = 1) (input clk, output [15:0] sum);
    reg [15:0] x = SEED, y = ~SEED;
    wire [16:0] c;
    genvar i;
    assign c[0] = 1'b0;
    for (i = 0; i < 16; i = i + 1) begin : bits
        full_adder a(x[i], y[i], c[i], sum[i], c[i+1]);
    end
    always @(posedge clk) begin
        x <= {x[14:0], x[15] ^ x[13] ^ x[12] ^ x[10]};
        y <= y + sum;
    end
endmodule
module top;
    reg clk = 0;
    wire [255:0] all;
    genvar i;
    for (i = 0; i < 16; i = i + 1) begin : stages
        stage #(i * 77 + 1) s(clk, all[16*i +: 16]);
    end
    initial begin
        repeat (5000) begin #5 clk = 1; #5 clk = 0; end
        $display("%h", all);
    end
endmodule
