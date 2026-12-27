`timescale 1ns/1ns
module dut(input clk, input rst, input [7:0] in0, input [2:0] in1, input [2:0] in2, output reg [1:0] r0, output reg [0:0] r1, output reg [12:0] r2, output reg [3:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 3;
            r1 <= 1;
            r2 <= 2997;
            r3 <= 15;
        end else begin
            if (((r2[9:8]) ~^ (16'b1010110110111110)))
                case (r2[1:0])
                2'd0:
                    begin
                        r1 <= ((in0) & $signed((in0[5])));
                        r3[3:0] <= (((r2) - (64'b0011101101110111010100101001111110000111001000100001010110110111)) ^ ((in1) + (r3[2])));
                    end
                default:
                    r1 <= ((in2) <= (in0[in2 -: 1]));
                endcase
            else
                casex (r0[1:0])
                2'd0:
                    casex ({r1, in0[0]})
                    2'd0:
                        r2 <= $unsigned((-2));
                    default:
                        r1 <= ({(r3 % in1)} && ((r1) ^ (r0[0])));
                    endcase
                2'd1:
                    begin
                        r0 <= (((r3) | (r2)) >>> (in0));
                        r2 <= (((in0[3]) + (r2)) && ((26) !== (in1)));
                    end
                default:
                    if (((r3[2]) === (in2)))
                        r2 <= ((39) && ((r2) <= (3'b011)));
                    else
                        r2[7:4] <= {(r1 + r1), 8'sb11111101};
                endcase
            begin
                r0 <= (((r2) >> (r2)) ^ (9));
                begin
                    begin
                        r3[2:2] <= {(r2 + in0), (in1 + in1)};
                        r3 <= {(r3 / r3)};
                    end
                    begin
                        r3[0:0] <= ((in1) <<< (1'bx));
                        r2 <= ({2{32'bz01xx100z0zx0z0x10x0x1z111zz101x}} >> 48);
                    end
                end
            end
            case (r2[1:0])
            2'd0:
                begin
                    begin
                        r2[9:8] <= ((r1) << 39);
                        r3[3:1] <= ((12) != ((in0[in0 +: 2]) ** 1));
                    end
                    casez (r2[1:0])
                    2'd0:
                        r2 <= $signed((in2));
                    2'd1:
                        r0 <= ((in0[5]) ~^ (in1[2]));
                    2'd2:
                        r0 <= ((in0[7:4]) & (8'sb11000110));
                    default:
                        r1 <= $signed({(in1 + in2), 130'b0001100110011100111111100001001000000111000101110011100100101110001110100001100101100001000011101010110110000000110111000010010111});
                    endcase
                end
            2'd1:
                if ($unsigned((r3)))
                    r0 <= (&((r2) * (32'b00110110101110000100011011011000)));
                else
                    r0 <= (^((130'sb1111111001101101010111001011101110100110110011010000010000101101010001100000001001000111111111110111000101101100000011001111010100) && (2'sb11)) === 1'b1 ? ((r3) <= (in1)) : (7'sb0111100));
            default:
                if (((r3) ** 0))
                    r0 <= {32'b11010010001001111010001001110110, in0};
                else
                    casez (r2[1:0])
                    2'd0:
                        r2 <= {in2, (r1 + r0)};
                    2'd1:
                        r2 <= (^(in0) === 1'b1 ? (in1[0:0]) : (r0));
                    2'd2:
                        r1 <= (&((in1[2:2]) >>> 20));
                    default:
                        r3 <= ((r3) >= (r2));
                    endcase
            endcase
            begin
                begin
                    casex (r2[1:0])
                    2'd0:
                        r1 <= ({(r2 / in0)} || (r0));
                    default:
                        r3 <= {(in0 % in0)};
                    endcase
                    casex ({r1, in0[0]})
                    2'd0:
                        r3 <= ((13) ~^ {(r1 / r3)});
                    default:
                        r0 <= ((7'b0111111) <<< {2{(r1 + r0)}});
                    endcase
                end
                casex (r2[1:0])
                2'd0:
                    casex (r0[1:0])
                    2'd0:
                        r2 <= ((7'b1010110) << 64);
                    default:
                        r0 <= $signed((^(39) === 1'b1 ? (in2[2]) : (r3)));
                    endcase
                default:
                    if ({2{31'sb0010110000100000101000010100101}})
                        r2 <= ((r2[12]) !== (130'b0110100001101001101000111010101001101111000111001111011101101111101100100001010010111010101011100110000000010101110111110000001111));
                endcase
            end
        end
    assign sum = {r3, r2};
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [7:0] in0;
    reg [2:0] in1;
    reg [2:0] in2;
    wire [1:0] r0;
    wire [0:0] r1;
    wire [12:0] r2;
    wire [3:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 916638694; in0 = 0; in1 = 0; in2 = 0;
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
