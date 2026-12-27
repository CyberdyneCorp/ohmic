`timescale 1ns/1ns
module dut(input clk, input rst, input [2:0] in0, input [7:0] in1, input [7:0] in2, output reg [0:0] r0, output reg [7:0] r1, output reg [12:0] r2, output reg [32:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 1;
            r1 <= 37;
            r2 <= 7368;
            r3 <= 635411;
        end else begin
            if ((^(r1) === 1'b1 ? (13) : (in1)))
                r1 <= (((r2) && (r1)) ~^ (r3));
            begin
                begin
                    r2[11:7] <= ((r1) || (r0));
                    if (((in1) & (in0)))
                        r0 <= (((r3) >>> 55) < (r3));
                end
                r3[31:17] <= {(in1 % r3)};
            end
            begin
                r3 <= ((-1) - (r0));
                casez (r2[1:0])
                2'd0:
                    r0 <= ({(r2 % r1)} - (~&(in2)));
                2'd1:
                    r2 <= (^((12) >>> 69) === 1'b1 ? (|(r2)) : ((r1) + (r1[5:3])));
                default:
                    r3 <= (((r3) & (r1)) + {r1, in2});
                endcase
            end
            begin
                r0 <= {in0, 3'b011};
                r2[10:8] <= ((r0) * (r1));
            end
        end
    assign sum = {r1, r3};
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [2:0] in0;
    reg [7:0] in1;
    reg [7:0] in2;
    wire [0:0] r0;
    wire [7:0] r1;
    wire [12:0] r2;
    wire [32:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 141108807; in0 = 0; in1 = 0; in2 = 0;
        #1 rst = 1; #1 rst = 0;
        for (i = 0; i < 60; i = i + 1) begin
            seed = seed * 1103515245 + 12345; in0 = seed >> 8;
            seed = seed * 1103515245 + 12345; in1 = seed >> 9;
            seed = seed * 1103515245 + 12345; in2 = seed >> 10;
            #4 clk = 1; #1 clk = 0;
            #1 $display("%0d %h %h %h %h %h", i, r0, r1, r2, r3, sum);
        end
    end
endmodule
