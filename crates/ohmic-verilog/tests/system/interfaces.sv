// Interfaces with parameters, functions and modports.
// Same in: verilator.
`timescale 1ns/1ns
interface bus #(parameter int WIDTH = 8) (input logic clk);
    logic valid, ready;
    logic [WIDTH-1:0] data;
    modport source(output valid, data, input ready, clk);
    modport sink(input valid, data, clk, output ready);
endinterface
module producer(bus.source b);
    initial begin b.valid = 0; b.data = 0; end
    always @(posedge b.clk) begin
        b.valid <= 1;
        if (b.ready) b.data <= b.data + 3;
    end
endmodule
module consumer(bus.sink b, output logic [15:0] sum);
    initial sum = 0;
    assign b.ready = b.valid;
    always @(posedge b.clk) if (b.valid && b.ready) sum <= sum + b.data;
endmodule
module top;
    logic clk = 0;
    logic [15:0] sum;
    bus #(.WIDTH(12)) link(.clk(clk));
    producer p(.b(link));
    consumer c(.b(link), .sum(sum));
    initial begin
        repeat (8) begin
            #5 clk = 1;
            #5 clk = 0;
            $display("%b %b %h %0d", link.valid, link.ready, link.data, sum);
        end
        $display("%0d", $bits(link.data));
    end
endmodule
