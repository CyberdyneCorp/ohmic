`timescale 1ns/1ns
module dut(input clk, input rst, input [2:0] in0, input [7:0] in1, input [1:0] in2, output reg [12:0] r0, output reg [12:0] r1, output reg [32:0] r2, output reg [32:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 5364;
            r1 <= 2775;
            r2 <= 56581;
            r3 <= 863026;
        end else begin
            if (((65'b11101100000000111100010000011011011001001100001000010111000110000) * (r0)))
                casez (r2[1:0])
                2'd0:
                    case (r1[1:0])
                    2'd0:
                        r0 <= (^{1{31'b0000010100110001101011000101111}} === 1'b1 ? ((r0) ^ (r0[12:12])) : ((in2) + (r0)));
                    default:
                        r1 <= ((~&(r3[r0 +: 4])) > (in2));
                    endcase
                default:
                    begin
                        r1 <= ((in0) + (r0));
                        r2[22:7] <= (((r1[11:10]) * (r0)) - (r1));
                    end
                endcase
            casex (r3[1:0])
            2'd0:
                casez (r2[1:0])
                2'd0:
                    r3 <= (((r2) >> 68) <<< 64);
                2'd1:
                    r1[1:1] <= ((64'sb0100010001001001100000011101010111110000011111010010100010110100) ** 0);
                2'd2:
                    if (((r0) ^ (r0)))
                        r0[11:4] <= {r3, (in0 + r2)};
                    else
                        r1 <= (^(~^(in0[0:0])) === 1'b1 ? ((in2) | (in2)) : ((in0) * (r0)));
                default:
                    r1 <= (((r0) - (r1)) ^ (in1));
                endcase
            2'd1:
                r2 <= ({(r1 % r1)} ** 4);
            default:
                if (((r1) + (r0[3:2])))
                    if (((in1) | (9'b010011111)))
                        r0 <= (~|((in1) - (in1)));
                    else
                        r0[8:5] <= {(r1 / in1)};
            endcase
            r3[14:13] <= (((in0) != (16'b0000101100011110)) * ((in0[2]) - (9'sb000111100)));
            if (((in2[1:0]) >> 11))
                r2[19:15] <= {(in1 / r2)};
            else
                r2 <= ($signed((in0)) ** 2);
        end
    assign sum = (((r0[10:5]) ~^ (r0[in2 +: 4])) >> (!(in1)));
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [2:0] in0;
    reg [7:0] in1;
    reg [1:0] in2;
    wire [12:0] r0;
    wire [12:0] r1;
    wire [32:0] r2;
    wire [32:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 667072318; in0 = 0; in1 = 0; in2 = 0;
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
