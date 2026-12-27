// The logic of an analog-to-digital converter that finds one bit after the other.

`timescale 1ns / 100ps

module sar #(parameter bits = 8) (
    input clk,
    input is_above,                 // whether the input is above the trial voltage
    output reg sample,
    output reg [bits-1:0] trial,    // drives the capacitors
    output reg [bits-1:0] result
);
    reg [bits-1:0] mask;            // the bit that is being tried

    initial begin
        sample = 1;
        trial = 0;
        result = 0;
        mask = 0;
    end

    // The comparator has a whole period to decide.
    always @(posedge clk) begin
        if (sample) begin
            sample <= 0;
            mask <= 1 << (bits - 1);
            trial <= 1 << (bits - 1);
        end else if (mask != 0) begin
            trial <= (is_above ? trial : trial & ~mask) | mask >> 1;
            mask <= mask >> 1;
        end else begin
            result <= trial;
            $display("%0d ns: code %0d", $time, trial);
            trial <= 0;
            sample <= 1;
        end
    end
endmodule
