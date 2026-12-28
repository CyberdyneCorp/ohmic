// Names in other scopes, `defparam`, and arrays of instances and gates.
`timescale 1ns/1ns
module cell1 #(parameter W = 4, parameter START = 0) (input clk, input [W-1:0] d, output reg [W-1:0] q);
    integer count = 0;
    event ticked;
    localparam LAST = W - 1;
    initial q = START;
    always @(posedge clk) begin : body
        integer local_count;
        q <= d;
        count = count + 1;
        local_count = count * 2;
        -> ticked;
    end
    task report(input integer n); $display("%m n=%0d q=%h count=%0d", n, q, count); endtask
    function [W-1:0] twice(input [W-1:0] v); twice = v + q; endfunction
endmodule

module bit1(input a, b, input [1:0] sel, inout z, output y);
    parameter SCALE = 1;
    assign y = SCALE ? (a ^ b) : a;
    assign z = sel == 1 ? a : 1'bz;
    initial #1 $display("%m scale=%0d", SCALE);
endmodule

module chain(input clk, input [3:0] d);
    genvar i;
    parameter N = 3;
    for (i = 0; i < N; i = i + 1) begin : stage
        wire [3:0] out;
        if (i == 0) begin : first cell1 #(.START(9)) c(clk, d, out); end
        else begin : later
            cell1 c(clk, stage[i-1].out, out);
        end
    end
    wire [3:0] last = stage[N-1].out;
    defparam stage[2].later.c.START = 5;
endmodule

module top;
    reg clk = 0;
    reg [3:0] d = 3, a = 4'b0110, b = 4'b0011;
    reg [1:0] sel = 1;
    wire [3:0] y, z, n, m, e;
    wire [0:3] r;
    chain #(.N(4)) one(clk, d);
    chain two(clk, d);
    bit1 row[3:0](a, b, sel, z, y);
    bit1 back[0:3](.a(a), .b(1'b1), .sel(sel), .z(r), .y());
    nand gates[3:0](n, a, b, 1'b1);
    bufif1 (weak0, weak1) tri_[1:0](m[2:1], a[1:0], b[1]);
    cell1 #(.W(2)) pair[1:0](clk, {a[3:2], b[1:0]}, e);
    defparam top.row[2].SCALE = 0, two.N = 3, pair[1].START = 2;
    defparam back[3].SCALE = 7;
    integer i;
    initial begin
        #1 $display("%b %b %b %b %b %b", y, z, n, m, r, e);
        $display("%h %h %h %h", one.last, two.last, two.stage[0].out, two.stage[2].later.c.q);
        for (i = 0; i < 4; i = i + 1) begin
            #5 clk = 1;
            #5 clk = 0; d = d + 1;
            two.stage[0].first.c.report(i);
            two.stage[1].later.c.report(one.stage[1].later.c.count);
            $display("%h %h %h %b", one.last, two.last, two.stage[1].later.c.twice(4'h5), e);
        end
        top.two.stage[0].first.c.count = 100;
        $display("%0d %0d %0d", two.stage[0].first.c.count, two.stage[0].first.c.body.local_count, pair[0].LAST);
        force two.stage[0].out = 4'hf;
        #1 $display("%h", two.stage[0].out);
        release two.stage[0].out;
        #1 -> two.stage[1].later.c.ticked;
        #1 disable top.waits.inner;
        #1 $display("%h", two.stage[0].out);
        #10 $finish(0);
    end
    always @(two.stage[1].later.c.ticked) $display("ticked %0t", $time);
    always @(posedge two.stage[0].first.c.clk) $display("edge %0t", $time);
    initial begin : waits
        begin : inner #1000; end
        $display("inner left %0t", $time);
    end
endmodule
