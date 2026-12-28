// The logic of a voltmeter that measures a voltage by two times.

`timescale 1ns / 1ns

package meter;
    typedef enum logic [1:0] {RESET, CHARGE, DISCHARGE, SHOW} state_t;

    // Which switches at the integrator are closed.
    typedef struct packed {
        logic empty;        // shorts the capacitor
        logic to_input;
        logic to_reference;
    } switches_t;

    localparam int CHARGING = 250;      // clocks

    // Three decimal digits, the first one at the left.
    function automatic logic [2:0][3:0] digits(input int number);
        for (int i = 0; i < 3; i++) begin
            digits[i] = number % 10;
            number /= 10;
        end
    endfunction
endpackage

module dual_slope import meter::*; (
    input  logic clk,
    input  logic is_charged,            // from the comparator
    output switches_t switches,
    output state_t state,
    output logic [9:0] result
);
    state_t next;
    logic [9:0] count;

    always_comb begin
        next = state;
        unique case (state)
            RESET:     if (count == 20) next = CHARGE;
            CHARGE:    if (count == CHARGING - 1) next = DISCHARGE;
            DISCHARGE: if (!is_charged || count == '1) next = SHOW;
            SHOW:      next = RESET;
        endcase
    end

    initial begin
        state = RESET;
        count = '0;
        result = '0;
    end

    always @(posedge clk) begin
        state <= next;
        count <= next == state ? count + 1'b1 : '0;
        if (state == DISCHARGE && next == SHOW) begin
            automatic logic [2:0][3:0] shown = digits(count);
            result <= count;
            $display("%0d us: %0d.%0d%0d V", $time / 1000, shown[2], shown[1], shown[0]);
        end
    end

    always_comb begin
        switches = '0;
        case (state)
            CHARGE:    switches.to_input = 1;
            DISCHARGE: switches.to_reference = 1;
            default:   switches.empty = 1;
        endcase
    end

    final $display("The meter stops in the state %s.", state.name());
endmodule
