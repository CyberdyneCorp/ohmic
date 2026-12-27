// Nets with several drivers, strengths and gates.
`timescale 1ns/1ns
module top;
    reg a, b, e, f; reg [1:0] v;
    wire t, wk, pu, pd, su; wand wa; wor wo; tri0 z0; tri1 z1; tri1 [1:0] bus;
    supply0 gnd; supply1 vdd;
    assign t = e ? a : 1'bz; assign t = f ? b : 1'bz;
    assign (weak0, weak1) wk = 1'b1; assign wk = e ? a : 1'bz;
    assign (pull0, highz1) pu = a; assign (strong1, highz0) pu = b;
    pullup (pd); bufif0 (pd, b, e); notif1 #2 n1(pd, a, f);
    assign wa = a; assign wa = b; assign wo = a; assign wo = b;
    assign z0 = e ? a : 1'bz; assign z1 = e ? a : 1'bz; assign bus[0] = e ? a : 1'bz;
    assign su = gnd; assign su = 1'bz;
    wire g1, g2, g3, g4, g5, g6, g7, g8;
    and (g1, a, b, e); nand x2(g2, a, b); or (g3, a, b); nor (g4, a, b, f); xor (g5, a, b, e); xnor (g6, a, b); buf (g7, g8, a); 
    wire n; not (n, a);
    integer i;
    reg [3:0] four; 
    function [1:0] pick(input [3:0] i); pick = i; endfunction
    task level(input [1:0] code, output reg o); case (code) 0: o = 0; 1: o = 1; 2: o = 1'bx; 3: o = 1'bz; endcase endtask
    initial begin
        for (i = 0; i < 64; i = i + 1) begin
            level(i[1:0], a); level(i[3:2], b); e = i[4]; f = i[5];
            #10 $display("%b%b%b%b t%b wk%b pu%b pd%b %b%b %b%b %b s%b g%b%b%b%b%b%b%b%b n%b", a, b, e, f, t, wk, pu, pd, wa, wo, z0, z1, bus, su, g1, g2, g3, g4, g5, g6, g7, g8, n);
        end
        $display("%b%b", gnd, vdd);
    end
endmodule
