`timescale 1ns/1ns
module dut(input clk, input rst, input [15:0] in0, input [2:0] in1, input [15:0] in2, output reg [2:0] r0, output reg [3:0] r1, output reg [3:0] r2, output reg [2:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 0;
            r1 <= 13;
            r2 <= 8;
            r3 <= 3;
        end else begin
            r1 <= ($unsigned((r1)) | (r1));
            begin
                case (r2[1:0])
                2'd0:
                    if (((r1) <<< 5))
                        r2[2:0] <= ((r1) ^ (r0[2:1]));
                    else
                        r3 <= (((r1) >> 51) & (r0[0]));
                2'd1:
                    if ((!(in0[4])))
                        r3 <= (^(^(r3) === 1'b1 ? (r3) : (r0[2:2])) === 1'b1 ? ((r2) & (r1)) : (r0));
                default:
                    begin
                        r0[1:0] <= (~((31'b0111010000011000000101000100000) ~^ (r0)));
                        r2[2:1] <= ((r2[3]) * (r1));
                    end
                endcase
                r0 <= {1{9'sb101100101}};
            end
            casez (r0[1:0])
            2'd0:
                if ({1{r1}})
                    begin
                        r3 <= $signed(((in1) & (3'sb100)));
                        r0 <= ((32'b01000100110101011110000010001000) ** 3);
                    end
                else
                    r0[2:1] <= {2{(r3 + in2)}};
            2'd1:
                r2 <= {4'b0110, 32'b01111011010111101011001011000111};
            2'd2:
                casex (r0[1:0])
                2'd0:
                    r1[2:1] <= (^(in2[6]));
                2'd1:
                    r3 <= ((r3) & $unsigned((100'b1000111010111000111001110111011101111111111010111000110101111011111110001100011111001011011010101010)));
                2'd2:
                    if (((4'sb0111) ^ (13)))
                        r0 <= (^$unsigned((r2)) === 1'b1 ? ((r0) - (r1)) : (in0));
                    else
                        r0[2:0] <= (((in2) << 56) && (&(r1)));
                default:
                    casez (r0[1:0])
                    2'd0:
                        r2[0:0] <= (((16'sb1111100011110100) & (r3)) ** 1);
                    default:
                        r1 <= ((r3) & ((in0[r2 +: 4]) ** 2));
                    endcase
                endcase
            default:
                r3 <= (((in2) * (63'b101000011010001011011100101000001100011100100110001111111101011)) ~^ ((4'sb0100) ^ (r0)));
            endcase
            begin
                r1 <= (&(r2[0]));
                if ({3'sbz0x, (in2 + r0)})
                    if ((^(in0) === 1'b1 ? (3'b001) : (-2)))
                        r0[0:0] <= {3{8'b10100011}};
                    else
                        r3 <= (^((130'sbzz00010z010z0xx10zz110xzzzx000zx0x100z111xxx1zzzz00zxzx01100z1x110x1x01110xxx110zx0xzxzzx1xzz11zz0zxx11z011xz1z0x10z0z0xx11z1zz1zz) + (r3[0:0])) === 1'b1 ? (r2[3]) : ((11) ** 4));
                else
                    if ((^(in1)))
                        r0[2:0] <= $signed((r1[1:1]));
            end
        end
    assign sum = ($unsigned((9'b010110111)) && ((r2) && (r1)));
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [15:0] in0;
    reg [2:0] in1;
    reg [15:0] in2;
    wire [2:0] r0;
    wire [3:0] r1;
    wire [3:0] r2;
    wire [2:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 824828611; in0 = 0; in1 = 0; in2 = 0;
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
