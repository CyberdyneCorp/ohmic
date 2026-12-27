`timescale 1ns / 1ps

module counter #(parameter width = 4) (
    input clk, input reset, output reg [width-1:0] q
);
    initial q = 0;
    always @(posedge clk or posedge reset)
        if (reset) q <= 0; else q <= #2 q + 1;
    always @(q) if ($time > 0) $display("%0d q=%d", $time, q);
endmodule

module inverter(input a, output y);
    assign #1 y = ~a;
endmodule

module not_gate(input a, output y);
    assign y = ~a;
endmodule

module slow_inverter #(parameter delay = 1) (input a, output y);
    assign #delay y = ~a;
endmodule

module clock #(parameter half = 5) (output reg c);
    initial c = 0;
    always #half c = ~c;
endmodule

module pad(input enable, input value, inout p, output seen);
    assign p = enable ? value : 1'bz;
    assign seen = p;
endmodule

module weak(input value, output y);
    assign (pull1, pull0) y = value;
endmodule

module levels(output high, output low);
    assign high = 1, low = 0;
endmodule

module stopper #(parameter last = 2) (input c);
    integer n;
    initial begin
        n = 0;
        $display("begin");
    end
    always @(posedge c) begin
        n = n + 1;
        if (n == last) begin
            $display("enough");
            $finish;
        end
    end
endmodule

module shows(input a, output y);
    assign y = ~a;
    initial #0 $display("%b at %0d", a, $time);
endmodule
