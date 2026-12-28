// Ports by name, `.*`, types as parameters, and generated parts.
// Same in: icarus, verilator.
`timescale 1ns/1ns
module stage #(parameter type T = logic, parameter T RESET = '0)
    (input logic clk, rst, input T d, output T q);
    always_ff @(posedge clk) q <= rst ? RESET : d;
endmodule
module chain #(parameter int LENGTH = 3, WIDTH = 4)(input logic clk, rst, input logic [WIDTH-1:0] d, output logic [WIDTH-1:0] q);
    logic [WIDTH-1:0] link [LENGTH+1];
    assign link[0] = d;
    for (genvar i = 0; i < LENGTH; i++) begin : each
        stage #(.T(logic [WIDTH-1:0]), .RESET(i)) s(.clk, .rst, .d(link[i]), .q(link[i+1]));
    end
    assign q = link[LENGTH];
    if (LENGTH > 2) begin : long
        localparam int KIND = 7;
    end else begin : short
        localparam int KIND = 1;
    end
    initial #1 if (LENGTH > 2) $display("long");
endmodule
module top;
    logic clk = 0, rst = 1;
    logic [3:0] d = 5, q;
    chain dut(.*);
    always #5 clk = !clk;
    initial begin
        #12 $display("%0d", q);
        rst = 0;
        repeat (6) begin
            @(negedge clk) $display("%0d %0d %0d", $time, d, q);
            d++;
        end
        $finish;
    end
    final $display("the end");
endmodule
