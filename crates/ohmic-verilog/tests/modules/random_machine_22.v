`timescale 1ns/1ns
module dut(input clk, input rst, input [15:0] in0, input [2:0] in1, input [1:0] in2, output reg [1:0] r0, output reg [1:0] r1, output reg [0:0] r2, output reg [7:0] r3, output [31:0] sum);
    always @(posedge clk or posedge rst)
        if (rst) begin
            r0 <= 2;
            r1 <= 0;
            r2 <= 0;
            r3 <= 137;
        end else begin
            begin
                if ({3{r2}})
                    if ({r1, (r3 + in1)})
                        r1 <= (~|(in1[2:2]));
                else
                    if (((37) >>> 34))
                        r2 <= (((r0) >> (r0)) && (in1));
                r1 <= (((23) & (r1)) != (8'b10010101));
            end
            r0 <= (^(~|(24)) === 1'b1 ? ((in2) == (in0[5:3])) : (in2));
            r2 <= (((r3[in1 -: 2]) | (r3)) * ((r1[0:0]) == (16'b0010100000001111)));
            begin
                casex (r0[1:0])
                2'd0:
                    if (((r2) * (25)))
                        r2 <= $signed((r3));
                    else
                        r3 <= ((31'b1x1z0x110zx1z0x1z1zz0zzzx1x0001) >>> (&(r0[0])));
                2'd1:
                    if ((^(r3[5:2]) === 1'b1 ? (r3[7:6]) : (16'sb0001110011100010)))
                        r1 <= {in0, in1};
                2'd2:
                    if ({(in0 % in1)})
                        r2 <= $signed({r3, (r1 + in2)});
                default:
                    begin
                        r2 <= ((!(r3)) > ((63'b110000100101000110010110101001011101100000110000110010001110001) * (r1)));
                        r0 <= ((in0) | (r1));
                    end
                endcase
                begin
                    begin
                        r0 <= {(in2 % r3)};
                        r0 <= (((63'sb001011110111101111100100001011111011011101111110111011010101110) !== (r3)) !== ((9'b010001000) != (22)));
                    end
                    r2 <= ({3{in2}} | (r1));
                end
            end
        end
    assign sum = (((r1) && (in1)) + (~^((in1) ** 2)));
endmodule
module top;
    reg clk = 0, rst = 0; wire [31:0] sum;
    reg [15:0] in0;
    reg [2:0] in1;
    reg [1:0] in2;
    wire [1:0] r0;
    wire [1:0] r1;
    wire [0:0] r2;
    wire [7:0] r3;
    dut d(clk, rst, in0, in1, in2, r0, r1, r2, r3, sum);
    reg [31:0] seed; integer i;
    initial begin
        seed = 569327416; in0 = 0; in1 = 0; in2 = 0;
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
