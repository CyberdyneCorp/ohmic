// A memory with a structure as its port, and a filter with arrays of structures.
// Same in: verilator.
`timescale 1ns/1ns
package types;
    typedef struct packed { logic write; logic [3:0] address; logic [7:0] data; } command_t;
    typedef struct packed { logic valid; logic [7:0] data; } answer_t;
endpackage
import types::*;
module memory(input logic clk, input command_t in, output answer_t out);
    logic [7:0] cells [16];
    always_ff @(posedge clk) begin
        out <= '0;
        if (in.write) cells[in.address] <= in.data;
        else out <= '{valid: 1'b1, data: cells[in.address]};
    end
endmodule
module filter #(parameter int TAPS = 4)(input logic clk, input logic signed [7:0] in, output logic signed [15:0] out);
    logic signed [7:0] K [TAPS] = '{1, -2, 3, 4};
    logic signed [7:0] line [TAPS];
    always_ff @(posedge clk) begin
        line[0] <= in;
        for (int i = 1; i < TAPS; i++) line[i] <= line[i-1];
    end
    always_comb begin
        out = 0;
        for (int i = 0; i < TAPS; i++) out += K[i] * line[i];
    end
endmodule
module top;
    logic clk = 0;
    command_t in;
    answer_t out;
    logic signed [7:0] x = 0;
    logic signed [15:0] y;
    memory m(.*);
    filter f(.clk, .in(x), .out(y));
    always #5 clk = ~clk;
    initial begin
        for (int i = 0; i < 6; i++) begin
            in = '{1'b1, i, 8'h10 + i * 3};
            @(negedge clk);
        end
        in.write = 0;
        for (int i = 5; i >= 0; i--) begin
            in.address = i; x = i * 7 - 10;
            @(negedge clk) $display("%0d %b %h %0d", i, out.valid, out.data, y);
        end
        $finish;
    end
endmodule
