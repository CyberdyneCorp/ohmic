// Immediate assertions, plain and deferred, with the values at the moment of the check (16.3, 16.4).
// Same in: verilator. Icarus Verilog 12 does not read the module.
`timescale 1ns/1ns
module top;
    logic clk = 0;
    logic [3:0] count = 0, twice;
    int passed, failed;

    assign twice = count * 2;
    always #5 clk = ~clk;

    always @(posedge clk) begin
        count <= count + 1;
        // The assertion sees the values from before the non-blocking assignment.
        range: assert (count < 5) passed += 1; else begin
            failed += 1;
            $display("%0t: count is %0d", $time, count);
        end
        assume (count != 7) else $display("%0t: seven", $time);
    end

    function automatic int half(int value);
        assert (value % 2 == 0) else $display("%0d is odd", value);
        return value / 2;
    endfunction

    // All signals have settled when this one counts.
    always_comb
        assert final (twice == 4'(count * 2)) else $display("twice is late");

    initial begin
        if (half(6) == 3) assert (half(7) == 3);
        assert (1);
        #82 $display("%0d passed, %0d failed", passed, failed);
        $finish;
    end
endmodule
