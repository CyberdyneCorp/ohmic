// A state machine as most designs write it.
// Same in: verilator.
`timescale 1ns/1ns
typedef enum logic [1:0] {IDLE, LOAD, SHIFT, DONE} state_t;
module serial(input logic clk, rst_n, start, input logic [7:0] data,
              output logic line, busy, output state_t state);
    state_t next;
    logic [7:0] shift;
    logic [2:0] count;
    always_ff @(posedge clk or negedge rst_n)
        if (!rst_n) begin
            state <= IDLE;
            shift <= '0;
            count <= '0;
        end else begin
            state <= next;
            unique case (state)
                LOAD: begin shift <= data; count <= '0; end
                SHIFT: begin shift <= {1'b0, shift[7:1]}; count <= count + 1'b1; end
                default: ;
            endcase
        end
    always_comb begin
        next = state;
        unique case (state)
            IDLE: if (start) next = LOAD;
            LOAD: next = SHIFT;
            SHIFT: if (count == '1) next = DONE;
            DONE: next = IDLE;
        endcase
    end
    assign line = state == SHIFT ? shift[0] : 1'b1;
    assign busy = state inside {LOAD, SHIFT};
endmodule
module top;
    logic clk = 0, rst_n = 0, start = 0, line, busy;
    logic [7:0] data = 8'hc5;
    state_t state;
    serial dut(.*);
    always #5 clk = ~clk;
    initial begin
        #12 rst_n = 1;
        #10 start = 1;
        #10 start = 0;
        #150 $finish;
    end
    always @(negedge clk) $display("%0t %0d %b %b", $time, state, line, busy);
endmodule
