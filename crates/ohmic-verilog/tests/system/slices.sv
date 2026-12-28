// Parts of packed arrays and structures, on both sides of assignments.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    logic [3:0][7:0] p = 32'h11223344;
    logic [0:3][7:0] q = 32'h11223344;
    logic [7:0] m [0:7];
    logic [7:0] few [2];
    struct packed { logic [1:0][3:0] n; logic [7:0] v; } s = 16'habcd;
    int i = 1;
    logic [3:0] lo;
    logic c;
    initial begin
        #1 $display("%h %h %h", p[2:1], q[0:1], q[3]);
        $display("%h %h", p[i +: 2], q[i +: 2]);
        p[i +: 2] = 16'hbeef; $display("%h", p);
        p[2][i +: 4] = 4'b0110; $display("%h", p);
        p[3:2] <= 16'h9876; #1 $display("%h", p);
        $display("%h %h %h %h", s.n, s.n[1], s.n[0][3:2], s.v[7:4]);
        s.n[i] = 4'h0; s.v[3 -: 2] = 2'b00; $display("%h", s);
        s[15:12] = 4'hf; $display("%h", s);
        for (int k = 0; k < 8; k++) m[k] = k;
        few = m[2:3]; $display("%h %h", few[0], few[1]);
        m[4:5] = '{8'haa, 8'hbb}; $display("%h %h %h", m[4], m[5], m[6]);
        m[i][7:4] = 4'hc; m[i + 1][i] = 1'b0; $display("%h %h", m[1], m[2]);
        {c, lo} = 5'h1a; $display("%b %h", c, lo);
        {p[0], s.n} = 16'h5a7b; $display("%h %h", p, s);
        p[i] += 8'h10; $display("%h", p);
        m[7] <<= 2; m[7]--; $display("%h", m[7]);
        few[1][0] = ~few[1][0]; $display("%h", few[1]);
    end
endmodule
