// Packed and unpacked arrays of several dimensions.
// Same in: verilator.
`timescale 1ns/1ns
module total(input logic [7:0] in [4], input logic [1:0][3:0] p, output logic [9:0] sum, output logic [7:0] twice [3:0]);
    always_comb begin
        sum = '0;
        foreach (in[i]) sum += in[i];
        for (int i = 0; i < 4; i++) twice[i] = in[i] << 1;
        sum += p[1];
    end
endmodule
module top;
    logic [3:0][7:0] p;
    logic [1:0][2:0][3:0] deep;
    logic [7:0] u [4];
    logic [7:0] t [3:0];
    int grid [2][3];
    bit [3:0] tiny [1:0][0:2];
    logic [9:0] sum;
    int i;
    total dut(.in(u), .p(p[0]), .sum(sum), .twice(t));
    initial begin
        p = 32'h01020304;
        $display("%h %h %h", p[3], p[0], p[2:1]);
        p[1] = 8'hff; p[2][3:0] = 4'ha;
        $display("%h", p);
        i = 3; p[i][i] = 1; $display("%h %b", p, p[i][3]);
        deep = 24'h123456;
        $display("%h %h %h %b", deep[1], deep[0][2], deep[1][1:0], deep[1][2][0]);
        u = '{8'd1, 8'd2, 8'd3, 8'd4};
        #1 $display("%0d %0d %0d %0d %0d", sum, t[0], t[1], t[2], t[3]);
        for (int a = 0; a < 2; a++) for (int b = 0; b < 3; b++) grid[a][b] = a * 10 + b;
        foreach (grid[a, b]) $display("%0d %0d %0d", a, b, grid[a][b]);
        grid[0] = grid[1]; $display("%0d %0d", grid[0][0], grid[0][2]);
        tiny = '{'{1, 2, 3}, '{4, 5, 6}};
        $display("%0d %0d %0d", tiny[1][0], tiny[0][2], tiny[0][0]);
        tiny[1] = '{default: 9}; $display("%0d %0d", tiny[1][2], tiny[0][1]);
        $display("%0d %0d %0d %0d", $size(grid), $size(grid, 2), $left(p), $right(tiny, 2));
        $display("%0d %0d %0d %0d", $low(t), $high(t), $increment(t), $dimensions(deep));
        $display("%0d %0d", $bits(grid), $unpacked_dimensions(tiny));
    end
endmodule
