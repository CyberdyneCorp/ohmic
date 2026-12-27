// Loops, cases and waits.
`timescale 1ns/1ns
module top;
    integer i, n; reg [7:0] s; reg go = 0; reg [3:0] c;
    initial begin
        i = 0; while (i < 5) begin i = i + 2; $write("%0d,", i); end $write("\n");
        repeat (3) begin $write("r"); end $display("");
        n = -2; repeat (n) $display("never"); n = 4; repeat (n) begin n = 1; $write("n"); end $display;
        begin : loop for (i = 0; 1; i = i + 1) begin : body if (i == 3) disable body; if (i == 6) disable loop; $write("%0d ", i); end end $display("left at %0d", i);
        for (i = 0; i < 16; i = i + 1) begin
            c = i;
            case (c) 0, 1: s = "a"; 2: s = "b"; 4'b01x0: s = "x"; default: s = "-"; endcase $write("%s", s);
            casez (c) 4'b1??1: s = "z"; 4'b00zz: s = "y"; default: s = "."; endcase $write("%s", s);
            casex (c) 4'b1x0x: s = "w"; 4'bx1x0: s = "v"; endcase $write("%s ", s);
        end
        $display;
        c = 4'b1x0z; casez (c) 4'b1000: s = 1; 4'b1x00: s = 2; default: s = 3; endcase $display("%0d", s);
        casex (c) 4'b0000: s = 1; 4'b1111: s = 2; 4'b1001: s = 3; endcase $display("%0d", s);
        case (1'b1) c[0]: s = 0; c[3]: s = 33; endcase $display("%0d", s);
        if (c[2]) s = 1; else s = 2; $display("%0d", s);
        #5 go = 1; #5 go = 0;
    end
    initial begin wait (go) $display("%0t gone", $time); wait (!go); $display("%0t back", $time); wait (1) $display("at once"); end
    reg [1:0] q = 0; wire odd = ^q; 
    initial forever begin #3 q = q + 1; if ($time > 40) begin $display("sums %0d", sums); $finish(0); end end
    always @(odd or go) $display("%0t %b %b", $time, odd, go);
    always @(posedge q[1], negedge go) $display("%0t edge", $time);
    integer sums = 0; always @(q + go) sums = sums + 1;
    always @* s = q + go;
    always @(*) if (s > 2) $display("%0t s %0d", $time, s);
endmodule
