`timescale 1ns/1ns
module dut(input clk, input rst, input [7:0] in0, input [2:0] in1, input [15:0] in2, output reg [3:0] r0, output reg [2:0] r1, output reg [12:0] r2, output reg [7:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 0;
            r1 <= 5;
            r2 <= 7905;
            r3 <= 140;
        end else begin
            begin
                if (((r1) == (r1[0])))
                    casex (r2[1:0])
                    2'd0:
                        r0 <= {(in1 + in1), (r0 + in0)};
                    default:
                        r1[1:1] <= (((r1) && (14)) << 55);
                    endcase
                else
                    r2[12:7] <= $unsigned($signed((in0)));
                r2 <= ($unsigned((in2)) + ((r2) | (r0)));
            end
            begin
                if (((in1) <<< (r3[5:2])))
                    r0 <= ((r1[2:2]) <<< ((r2) || (r1)));
                else
                    begin
                        r2 <= ($signed((r2[5])) > {(in1 / r0)});
                        r0 <= $signed((16));
                    end
                begin
                    if (((r3[3:3]) >>> (in1)))
                        r1 <= (^(in2[14:13]) === 1'b1 ? {(r3 % r3)} : ((r3[3]) * (r1)));
                    else
                        r2 <= {in1, in2};
                    r3[7:1] <= ((r3[5]) > (31'b1101110010001000000001011110101));
                end
            end
            casez (r0[1:0])
            2'd0:
                r1 <= (&((r3) ^ (r3)));
            2'd1:
                if ({2{r2}})
                    r3 <= (~^(r2));
                else
                    begin
                        r0[1:1] <= $unsigned((18));
                        r3[7:2] <= ({1{130'b0101000010001110111111100111110001111011011100010100001110000111000001010100110111100110110010110111100111100000000001010011110101}} >> $unsigned((r0)));
                    end
            default:
                if (((1'sb1) - (33'b000001110101110110000110011100011)))
                    r1 <= ((r2[7]) ^ (r3));
            endcase
            r1 <= (~((in1[1:1]) + (in1)));
        end
    assign sum = {(in1 + in0), 31'b1010100100000011001001001010000};
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [7:0] in0;
    reg [2:0] in1;
    reg [15:0] in2;
    wire [3:0] r0;
    wire [2:0] r1;
    wire [12:0] r2;
    wire [7:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 815776022; in0 = 0; in1 = 0; in2 = 0;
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
