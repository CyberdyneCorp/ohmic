`timescale 1ns/1ns
module dut(input clk, input rst, input [15:0] in0, input [1:0] in1, input [2:0] in2, output reg [12:0] r0, output reg [1:0] r1, output reg [12:0] r2, output reg [1:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 7819;
            r1 <= 0;
            r2 <= 2811;
            r3 <= 3;
        end else begin
            begin
                case (r1[1:0])
                2'd0:
                    r1 <= ((34) + ((in0) ** 4));
                default:
                    begin
                        r2 <= {65'bx1zz1000100z1x0x0z0zz00x0101xxzxzz00100z0100z0xz10x10000z0xzxz000, r1};
                        r0[11:7] <= (((in0) + (r3)) - (13));
                    end
                endcase
                if ({in2, 1'sb0})
                    casez (r2[1:0])
                    2'd0:
                        r3 <= ((28) <<< 39);
                    2'd1:
                        r1 <= (^(63'b000011000110011010010111011000110010110100010110111101110111000) === 1'b1 ? ((in1[1:1]) <<< 8) : {(in1 / r2)});
                    default:
                        r3 <= (^((130'b1100100100000001111100100010101101011110101100101001000111110010101101011001111111111011101111111011010111111101011000101010011101) < (in0)));
                    endcase
                else
                    r1 <= (|((in2) << 56));
            end
            begin
                casex (r3[1:0])
                2'd0:
                    begin
                        r2[12:9] <= $unsigned(((7'sb0010000) && (r3)));
                        r1 <= {in0, (r2 + r2)};
                    end
                2'd1:
                    case (r2[1:0])
                    2'd0:
                        r2[1:1] <= ((130'b1111101100100100110001000110001111001011011010100110101111101100100100111110011000100100111110001000111111100110010000110110110101) - ((r2[9]) >>> (r1)));
                    2'd1:
                        r3 <= ((r1) + (r3));
                    2'd2:
                        r1 <= (((in1[1]) >>> (r1)) ~^ {1{(in0 + in2)}});
                    default:
                        r0 <= (&(38));
                    endcase
                default:
                    if ({3{64'sb1011111100010001100100100010101110000111001110000110000011000000}})
                        r0 <= ((8'sb01001110) * (r0));
                endcase
                r0 <= ((in1) ~^ (r3[1]));
            end
            if (((130'b0101101000010100101001000011111111010011100000100101001001010111000011011100000100011100110101111001001101110111000111100011010111) > (in2)))
                case (r1[1:0])
                2'd0:
                    if ((^(4'b1111) === 1'b1 ? (r1) : (in0[15])))
                        r3 <= ((r2) ~^ (^(in1) === 1'b1 ? (in1) : (r0)));
                    else
                        r0[4:3] <= (-((r3) ** 1));
                default:
                    begin
                        r2 <= (~|(^(r0) === 1'b1 ? (r3) : (in0)));
                        r1 <= ((16'sb1110100110000011) ^ (130'sb1101111001000001011001101110101101111011001011110100110011011101101000100111110000100111100010001001111001110100111100100001110001));
                    end
                endcase
            else
                casex (r0[1:0])
                2'd0:
                    r2 <= (~^((in0) | (r3)));
                2'd1:
                    if (((in0) > (in2)))
                        r3 <= ((r1[1:1]) && (~^(r3)));
                    else
                        r1 <= (^(r2));
                default:
                    case (r0[1:0])
                    2'd0:
                        r1 <= {(in1 % r3)};
                    default:
                        r0 <= {r2, 2'sb00};
                    endcase
                endcase
            r3 <= {65'sb0z111z11xz1011xz0z00zx01xx1000000x001x0x1z10x01z0z0z0x00010101z01, (r1 + in0)};
        end
    assign sum = (^{1'b1, (r1 + in1)});
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [15:0] in0;
    reg [1:0] in1;
    reg [2:0] in2;
    wire [12:0] r0;
    wire [1:0] r1;
    wire [12:0] r2;
    wire [1:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 1031279024; in0 = 0; in1 = 0; in2 = 0;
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
