// Ports and nets with real numbers.
// Same in: icarus, verilator.
`timescale 1ns/1ns
module gain #(parameter real K = 2.0)(input real in, output real out);
    assign out = K * in;
endmodule
module top;
    real a = 1.25, b, c;
    gain #(.K(3.0)) first(.in(a), .out(b));
    gain second(.in(b), .out(c));
    function automatic real half(input real x); return x / 2; endfunction
    initial begin
        #1 $display("%.3f %.3f", b, c);
        a = -2; #1 $display("%.3f %.3f %.3f", b, c, half(c));
        a++; #1 $display("%.3f", a);
        a += 0.5; #1 $display("%.3f %.3f", a, c);
    end
endmodule
