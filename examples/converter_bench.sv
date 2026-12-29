// A digital-to-analog converter behind a bus, and the test bench that checks both: the bus with
// assertions, and the voltage that the ladder of resistors in the netlist makes of the code.
`timescale 1ns/1ns

interface bus (input logic clk);
    logic       valid = 0, ready;
    logic [7:0] data = 0;

    // The test bench looks just before the clock, and drives 10 ns behind it.
    clocking cb @(posedge clk);
        default input #1step output #10;
        input  ready;
        output valid, data;
    endclocking
    modport bench (clocking cb);
    modport device (input clk, valid, data, output ready);

    default clocking @(posedge clk); endclocking
    stays: assert property (valid && !ready |=> valid && $stable(data))
        else $error("the data changed from %h to %h before they were taken", $past(data), $sampled(data));
    taken: assert property (valid |-> ##[0:3] ready);
    cover property (valid && ready ##1 valid);
endinterface

// Takes a byte every third clock. With HAS_FAULT two of its lines are swapped.
module converter #(parameter bit HAS_FAULT = 0) (bus.device b, output logic [7:0] code = 0);
    logic [1:0] rest = 0;
    assign b.ready = rest == 0;
    always_ff @(posedge b.clk)
        if (rest != 0) rest <= rest - 1;
        else if (b.valid) begin
            code <= HAS_FAULT ? {b.data[7:4], b.data[2], b.data[3], b.data[1:0]} : b.data;
            rest <= 2;
        end
endmodule

module bench #(parameter bit HAS_FAULT = 0) (output logic [7:0] code, input real level);
    logic clk = 0;
    bus link (clk);
    converter #(.HAS_FAULT(HAS_FAULT)) dut (.b(link), .code);
    always #50 clk = !clk;

    logic [7:0] sent[$];
    int taken = 0, mistakes = 0;
    always @(posedge clk) if (link.valid && link.ready) taken++;

    // Offers bytes one after the other. Each stays until it is taken.
    task automatic send(input logic [7:0] bytes[$]);
        @(link.cb);
        foreach (bytes[i]) begin
            link.cb.data <= bytes[i];
            link.cb.valid <= 1;
            do @(link.cb); while (!link.cb.ready);
            sent.push_back(bytes[i]);
        end
        link.cb.valid <= 0;
    endtask

    // Compares the voltage with that of the last byte, once it has settled.
    task automatic check();
        real wanted;
        wanted = 5.0 * sent[$] / 256;
        #1500;
        if (level > wanted - 0.01 && level < wanted + 0.01)
            $display("%0d ns: %h gives %.3f V", $time, sent[$], level);
        else begin
            mistakes++;
            $error("%h gives %.3f V and not %.3f V", sent[$], level, wanted);
        end
    endtask

    initial begin
        send('{8'h80});
        check();
        send('{8'h01, 8'h02, 8'h03, 8'h33});
        check();
        send('{8'hff, 8'h08});
        check();
        assert (taken == sent.size()) else $error("%0d of %0d bytes arrived", taken, sent.size());
        $display("%0d bytes, %0d mistakes", taken, mistakes);
        $finish;
    end
endmodule
