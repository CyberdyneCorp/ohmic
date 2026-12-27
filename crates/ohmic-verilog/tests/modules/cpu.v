// A small processor with an accumulator: it calculates prime numbers and factorials.
`timescale 1ns/1ns
module cpu(input clk, input rst, output reg [7:0] pc, output reg [15:0] acc, output reg out, output reg halt);
    reg [15:0] mem [0:255];
    reg [15:0] ir; reg [1:0] phase; reg zero;
    wire [3:0] op = ir[15:12];
    wire [11:0] arg = ir[11:0];
    function [15:0] alu(input [3:0] op, input [15:0] a, b);
        case (op)
            4'd3: alu = a + b;
            4'd4: alu = a - b;
            4'd5: alu = a * b;
            4'd6: alu = b == 0 ? 16'hffff : a % b;
            default: alu = b;
        endcase
    endfunction
    integer i;
    initial begin
        for (i = 0; i < 256; i = i + 1) mem[i] = 0;
        // for n in 2..30: for d = 2; d < n; d++: if n % d == 0 break; else print n
        mem[0] = 16'h1064; mem[1] = 16'h2080;            // n = 2
        mem[2] = 16'h1064; mem[3] = 16'h2081;            // d = 2
        mem[4] = 16'h1081; mem[5] = 16'h4080; mem[6] = 16'h800e; // d == n: print
        mem[7] = 16'h1080; mem[8] = 16'h6081; mem[9] = 16'h8010; // n % d == 0: next
        mem[10] = 16'h1081; mem[11] = 16'h3065; mem[12] = 16'h2081; mem[13] = 16'h7004;
        mem[14] = 16'h1080; mem[15] = 16'h9000;
        mem[16] = 16'h1080; mem[17] = 16'h3065; mem[18] = 16'h2080;
        mem[19] = 16'h4066; mem[20] = 16'h8016; mem[21] = 16'h7002;
        // factorial of 8
        mem[22] = 16'h1065; mem[23] = 16'h2082; mem[24] = 16'h2083;
        mem[25] = 16'h1083; mem[26] = 16'h5082; mem[27] = 16'h2083; mem[28] = 16'h9000;
        mem[29] = 16'h1082; mem[30] = 16'h3065; mem[31] = 16'h2082; mem[32] = 16'h4067; mem[33] = 16'h8023;
        mem[34] = 16'h7019; mem[35] = 16'hf000;
        mem[100] = 2; mem[101] = 1; mem[102] = 31; mem[103] = 9;
    end
    always @(posedge clk) begin
        out <= 0;
        if (rst) begin pc <= 0; phase <= 0; acc <= 0; halt <= 0; end
        else if (!halt) case (phase)
            0: begin ir <= mem[pc]; pc <= pc + 1; phase <= 1; end
            1: begin
                phase <= 0;
                casez (op)
                    4'b0001, 4'b0011, 4'b010?, 4'b0110: acc <= alu(op, acc, mem[arg[7:0]]);
                    4'd2: mem[arg[7:0]] <= acc;
                    4'd7: pc <= arg[7:0];
                    4'd8: if (acc == 0) pc <= arg;
                    4'd9: out <= 1;
                    4'hf: halt <= 1;
                    default: $display("bad instruction %h at %h", ir, pc);
                endcase
            end
        endcase
    end
endmodule
module top;
    reg clk = 0, rst = 1; wire [7:0] pc; wire [15:0] acc; wire out, halt;
    cpu c(clk, rst, pc, acc, out, halt);
    always #1 clk = ~clk;
    integer cycles = 0;
    initial #4 rst = 0;
    always @(posedge clk) begin
        cycles <= cycles + 1;
        if (out) $display("%0d", acc);
        if (halt) begin $display("halted after %0d cycles at %h", cycles, pc); $finish(0); end
    end
endmodule
