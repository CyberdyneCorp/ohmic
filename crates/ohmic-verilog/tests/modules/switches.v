// Strengths, switches and charges.
`timescale 1ns/1ns
module top;
    reg a, b, c, n, p;
    wire w0, w1, w2, w3, w4, w5, m1, m2, m3, m4;
    supply1 vdd; supply0 gnd;
    // Two drivers of all strengths.
    assign (strong0, pull1) w0 = a; assign (weak0, strong1) w0 = b;
    assign (pull1, strong0) w1 = a; assign (strong0, strong1) w1 = b;
    assign (highz1, strong0) w2 = a; pullup (w2);
    assign (highz0, pull1) w3 = a; assign (weak0, weak1) w3 = b;
    bufif1 (w4, a, c); assign (pull0, pull1) w4 = b;
    notif0 (weak0, pull1) (w5, a, c); assign (pull0, weak1) w5 = b;
    // Switches one after the other.
    nmos (m1, a, n); pmos (m1, b, p);
    cmos (m2, b, n, p); nmos (m3, vdd, n); pmos (m3, gnd, n); nmos (m4, gnd, n); pullup (m4);
    // Switches in both directions, in a row and in a ring.
    wire t0, t1, t2, t3, t4; wire [2:0] bus;
    assign t0 = a; assign (pull0, pull1) t2 = b; assign (pull0, pull1) t4 = c;
    tranif1 (t0, t1, n); rtran (t1, t2); tranif0 (t2, t3, p); rtranif1 (t3, t4, p);
    rtranif0 (t4, t0, n);
    tran pass [2:0](bus, {bus[1:0], t2});
    // An inverter and a gate made of transistors.
    wire inv, middle, both;
    pmos (inv, vdd, a); nmos (inv, gnd, a);
    pmos (both, vdd, a); pmos (both, vdd, b); nmos (both, middle, a); nmos (middle, gnd, b);
    integer i;
    function [1:0] level(input integer k);
        level = k == 0 ? 2'b00 : k == 1 ? 2'b01 : k == 2 ? 2'b1x : 2'bzz;
    endfunction
    task pick(output reg q, input integer k);
        case (k) 0: q = 0; 1: q = 1; 2: q = 1'bx; default: q = 1'bz; endcase
    endtask
    initial begin
        for (i = 0; i < 1024; i = i + 5) begin
            pick(a, i % 4); pick(b, i / 4 % 4); pick(c, i / 16 % 4); pick(n, i / 64 % 4); pick(p, i / 256);
            #6 $display("%b%b%b%b%b %v %v %v %v %v %v", a, b, c, n, p, w0, w1, w2, w3, w4, w5);
            $display("  %v %v %v %v %v %v %v %v %v %b", m1, m2, m3, m4, t0, t1, t2, t3, t4, bus);
            $display("  %v %v %v", inv, both, middle);
        end
    end
endmodule
