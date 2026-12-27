// The order of events at one time: blocking and non-blocking assignments, #0, $strobe.
`timescale 1ns/1ns
module top;
    reg a, b, c, d, clk; reg [3:0] n; wire w; wire [3:0] m;
    assign w = a & b; assign m = n + 1;
    event go, back;
    initial begin
        a = 0; b = 1; clk = 0; n = 0;
        #1 a <= b; b <= a;
        $display("before %b%b", a, b); $strobe("strobe %b%b %b", a, b, w);
        #0 $display("inactive %b%b", a, b);
        #1 $display("after %b%b", a, b);
        #1 clk = 1;
        #1 n <= 1; n <= 2; n <= 3;
        #1 $display("last wins %0d %0d", n, m);
        c = 0; c = #2 1; $display("%0t c %b", $time, c);
        d <= #3 1; d <= #1 0;
        #1 $display("%0t d %b", $time, d);
        #2 $display("%0t d %b", $time, d);
        -> go; @back $display("%0t back", $time);
        #1 n = 5; n <= 7; $display("%0d", n); #0 $display("%0d %0d", n, m); #1 $display("%0d %0d", n, m);
    end
    always @(posedge clk) begin c <= 1; $display("p1 %b", c); end
    always @(go) begin #1 -> back; end
    reg [1:0] x, y;
    initial begin x = 1; y = 2; #20 x <= y; y <= x; #1 $display("swap %0d %0d", x, y); x = y; y = x; $display("no swap %0d %0d", x, y); end
endmodule
