// Delays of nets and gates: rise, fall and turn-off, and pulses that are too short.
`timescale 10ns/100ps
module top;
    reg a = 0, e = 1; reg [3:0] v = 0;
    wire b, c, d, g; wire [3:0] w; wire #2.5 y = ~a;
    assign #3 b = a; assign #(2, 4) c = a; bufif1 #(1, 2, 3) (d, a, e); and #(1:2:3) (g, a, e);
    assign #(2, 5) w = v;
    always @(b) $display("%0t b %b", $time, b);
    always @(c) $display("%t c %b", $time, c);
    always @(d) $display("%0t d %b", $time, d);
    always @(g) $display("%0t g %b", $time, g);
    always @(w) $display("%0t w %h", $time, w);
    always @(y) $display("%0t y %b %g", $time, y, $realtime);
    initial begin
        #10 a = 1; #10 a = 0; #10 a = 1; #1 a = 0; #10 a = 1; #2 a = 0; #1 a = 1; #10 e = 0; #10 e = 1; #10 a = 1'bx; #10 a = 1'bz;
        #10 v = 3; #10 v = 4'hf; #10 v = 0; #10 v = 4'bz;
        #1.04 $display("%0t %0d %g", $time, $time, $realtime);
        #1.06 $display("%0t %0d %g", $time, $time, $realtime);
    end
endmodule
