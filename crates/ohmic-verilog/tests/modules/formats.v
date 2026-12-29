// The texts of $display.
`timescale 1ns/1ns
module top;
    reg [7:0] a = 8'hab; reg signed [7:0] s = -5; reg [11:0] m = 12'h0_7; reg [99:0] w = 100'd1267650600228229401496703205375; integer i = -42; reg [39:0] t = "Hi!"; reg [63:0] big = 64'hffff_ffff_ffff_ffff;
    initial begin
        $display(a, s, i,, m); $display("%d|%0d|%5d|%05d|%-5d|", a, a, a, a, a); $display("%d|%0d|%6d|%06d|%-6d|", s, s, s, s, s);
        $display("%h|%0h|%b|%0b|%o|%0o", m, m, m, m, m, m); $display("%4h|%2h|%20b|%6o", m, m, m, m);
        $display("%d|%0d|%h", w, w, w); $display("%d %d %0d", big, i, big); $displayh(a, " ", s); $displayb(a,,s); $displayo(m);
        $display("%s|%0s|%8s|%c|%s", t, t, "ab", 8'd65, "text"); $display("100%% %m \"q\" \\ \t|"); $write("no line, "); $write("then"); $display(" end");
        $display("%d %h %b", 8'bx, 8'bz, 4'b1x0z); $display("%d %d %h %o", 8'b1xxxxxxx, 8'b1zzzzzzz, 12'b0000_xxxx_zz01, 7'bx_zz1_111);
        $display("%e %f %g %g %g %0.3f %8.2f|", 1234.5678, 0.1, 1e10, 0.0001, 1.0/3, 3.14159, 2.5); $display("%0d %d", 2.5, 3.5); $display("%f %g", a, s); $display(1.5, 2.0,, -0.25);
        #7 $display("%t|%0t|%8t", $time, $time, $time); $display("%0d %0d", $time, $stime); $display("%0d %0d %0d", 5 - 8, 4'd5 - 4'd8, s >>> 1);
        $display("%b", 1 == 1.0); $display("%x %X %D %B", 255, 255, 7, 2'd2); $display("a", "b", 1'b1, "c"); $display; $display("%0d%0d", 1, 2, 3, 4'hf);
      $display("%08.3f|%09.2f|%-08.2f|%010.3e|%08g|", 3.14159, -2.5, 2.5, 1.5, 0.25);
  end
endmodule
