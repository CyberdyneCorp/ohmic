// Sequences and properties with names, clocks and what turns them off (16.5 to 16.16).
// Same in: none. Verilator 5.020 has no ranges of cycles and no named sequences. Checked by hand.
`timescale 1ns/1ns
module top;
    logic clk = 0, reset = 1, req = 0, ack = 0;
    logic [7:0] data = 0;
    int n = 0;
    always #5 clk = !clk;
    default clocking cb @(posedge clk); endclocking
    default disable iff (reset);

    sequence answered(int most = 3);
        ##[1:most] ack;
    endsequence
    property handshake(start, done);
        start |-> done;
    endproperty
    asked: assert property (handshake(req, answered))
        $display("%0t pass", $time);
        else $display("%0t fail", $time);
    next: assert property (@(posedge clk) disable iff (reset) $rose(req) |=> $past(data) + 8'd1 == data)
        else $error("data %0d after %0d", data, $past(data));
    assert property (req |-> !ack);
    seen: cover property (req ##1 ack) $display("%0t covered", $time);
    counted: assert property ((req && !ack) |-> ##1 !req [*2] ##1 1'b1) else $display("%0t two", $time);

    initial begin
        #12 reset = 0;
        @(posedge clk) #1 req = 1;
        @(posedge clk) #1 req = 0; data++;
        @(posedge clk) #1 ack = 1;
        @(posedge clk) #1 ack = 0;
        @(posedge clk) #1 req = 1; 
        @(posedge clk) #1 req = 0; 
        repeat (4) @(posedge clk);
        #1 req = 1; ack = 1;
        @(posedge clk) #1 ack = 0;
        @(posedge clk) #1 reset = 1;
        repeat (4) @(posedge clk);
        $finish;
    end
endmodule
