// A serial transmitter and receiver, back to back.
`timescale 1us/10ns
`define IDLE 2'd0
`define START 2'd1
`define DATA 2'd2
`define STOP 2'd3
module tx #(parameter DIV = 8) (input clk, input rst, input send, input [7:0] data, output reg line, output busy);
    reg [1:0] state; reg [7:0] hold; reg [2:0] bitno; integer count;
    assign busy = state != `IDLE;
    always @(posedge clk or posedge rst)
        if (rst) begin state <= `IDLE; line <= 1; count <= 0; bitno <= 0; end
        else if (state == `IDLE) begin
            if (send) begin hold <= data; state <= `START; line <= 0; count <= 0; end
        end else if (count == DIV-1) begin
            count <= 0;
            case (state)
                `START: begin state <= `DATA; line <= hold[0]; bitno <= 0; end
                `DATA: if (bitno == 7) begin state <= `STOP; line <= 1; end
                       else begin bitno <= bitno + 1; line <= hold[bitno + 1]; end
                `STOP: state <= `IDLE;
            endcase
        end else count <= count + 1;
endmodule
module rx #(parameter DIV = 8) (input clk, input rst, input line, output reg [7:0] data, output reg ready, output reg error);
    localparam HALF = DIV / 2;
    reg [3:0] phase; reg [$clog2(DIV):0] count; reg active;
    always @(posedge clk or posedge rst)
        if (rst) {active, ready, error, phase, count} <= 0;
        else begin
            ready <= 0;
            if (!active) begin
                if (!line) begin active <= 1; count <= HALF; phase <= 0; end
            end else if (count == DIV - 1) begin
                count <= 0; phase <= phase + 1;
                if (phase < 9) data <= {line, data[7:1]};
                else begin active <= 0; ready <= line; error <= ~line; end
            end else if (0) active <= 0;
            else count <= count + 1;
        end
endmodule
module top;
    reg clk = 0, rst = 1, send = 0; reg [7:0] data;
    wire line, busy, ready, error; wire [7:0] got;
    tx #(8) t(clk, rst, send, data, line, busy);
    rx #(.DIV(8)) r(clk, rst, line, got, ready, error);
    always #0.5 clk = !clk;
    reg [8*13-1:0] text = "Hello, world!";
    task put(input [7:0] c);
        begin
            data = c; send = 1;
            @(posedge busy) send = 0;
            wait (!busy);
        end
    endtask
    integer i;
    initial begin
        #2.25 rst = 0;
        for (i = 12; i >= 0; i = i - 1) put(text[8*i +: 8]);
        #20 $display("done at %0t", $time);
        $finish(0);
    end
    always @(posedge clk) if (ready) $display("%t got %s (%h) %b", $time, got, got, error);
endmodule
