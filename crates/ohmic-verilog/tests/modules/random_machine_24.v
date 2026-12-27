`timescale 1ns/1ns
module dut(input clk, input rst, input [2:0] in0, input [2:0] in1, input [2:0] in2, output reg [12:0] r0, output reg [3:0] r1, output reg [32:0] r2, output reg [7:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 3180;
            r1 <= 5;
            r2 <= 192490;
            r3 <= 77;
        end else begin
            casez (r2[1:0])
            2'd0:
                casez (r3[1:0])
                2'd0:
                    casez (r0[1:0])
                    2'd0:
                        r3 <= (((in0) && (r2[21:4])) <<< ((12) ^ (r1[3])));
                    2'd1:
                        r2 <= (((r1) ^ (r3)) - ((in0) >> (r0[in1 +: 3])));
                    2'd2:
                        r1 <= (^(r2) === 1'b1 ? (r1) : (r1));
                    default:
                        r0[12:7] <= ((r0[r0 +: 3]) ^ (30));
                    endcase
                default:
                    if (((in1) != (31'b1111111110101100000100000000100)))
                        r2 <= (((30) & (r2)) * (r3));
                    else
                        r1 <= (((r2) * (16'b1011000111100000)) ^ {(r2 % r3)});
                endcase
            2'd1:
                if (((r2) + (in1)))
                    if (((33'bzzxzzz10010x0x11x101xx1xzx1x1z001) & (130'sb0100100010101110111010001000110001100011100011010011000100011001011010001101001001000111101111100101000101001101010111110000011101)))
                        r2 <= {(r3 / r3)};
                    else
                        r2[31:29] <= (((r2) ^ (r1)) + ((r2) || (r3)));
            default:
                if ($unsigned((33'b100101111100101111100101011100001)))
                    if (((r2) + (r0[r3 +: 2])))
                        r3 <= (|(r0));
                    else
                        r1 <= (((in2[2:2]) <<< (r1)) * (130'sb1001010000000010100000000111010100010011100010001110101111110111010010110110101010111010111101001100011100010111001001101110100111));
                else
                    if (((4) && (r3[4])))
                        r1[1:0] <= ((8'b11110111) ** 2);
            endcase
            if ($signed((r2)))
                if (((in2[2:1]) << 38))
                    r2 <= {(in1 / in2)};
            else
                r1 <= (+(in0));
            if ({(r0 % r3)})
                if (((in1) << 14))
                    if ((^(r3[6:4])))
                        r3[6:4] <= ((r3) & (r0));
                    else
                        r3[6:0] <= ((in0) ~^ $unsigned((in0)));
            if ({(in1 % r2)})
                begin
                    r0 <= ((^(r3) === 1'b1 ? (26) : (r0)) & (r0));
                    r0[12:11] <= ((r0[12]) - {(in1 % r1)});
                end
        end
    assign sum = {2{r1}};
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [2:0] in0;
    reg [2:0] in1;
    reg [2:0] in2;
    wire [12:0] r0;
    wire [3:0] r1;
    wire [32:0] r2;
    wire [7:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 408360487; in0 = 0; in1 = 0; in2 = 0;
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
