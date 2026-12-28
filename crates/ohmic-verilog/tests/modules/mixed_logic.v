// The digital half of a mixed module, with a stimulus in place of its analog half. The test
// `the_digital_half_does_what_icarus_verilog_says` of ohmic-session replaces `level` by
// the potential of a node that has the same values.
`timescale 1ns/1ps

module logic_half(output reg [7:0] sum, output reg flag);
    real level, last, smooth;
    integer rises, i;
    reg [3:0] window;
    reg clk;

    // STIMULUS
    initial begin
        level = 0;
        #0.3;
        for (i = 0; i < 40; i = i + 1) begin
            #2.5 level = ((i * 7) % 11) * 0.25 - 1.0;
        end
    end
    // END

    initial begin
        clk = 0; sum = 0; flag = 0; rises = 0; window = 0; last = 0; smooth = 0;
        repeat (50) #2 clk = ~clk;
    end

    always @(posedge clk) begin
        smooth = 0.75 * smooth + 0.25 * level;
        window <= {window[2:0], level > last};
        last <= level;
        sum <= sum + $rtoi(level * 4.0);
    end

    always @(level > 0.4) if (level > 0.4) rises = rises + 1;

    always @(negedge clk) begin
        flag = ^window;
        $display("%t %b %0d %b %0d %.6f %.3f", $time, window, sum, flag, rises, smooth, level);
    end
endmodule

module top;
    wire [7:0] sum;
    wire flag;
    logic_half half(sum, flag);
endmodule
