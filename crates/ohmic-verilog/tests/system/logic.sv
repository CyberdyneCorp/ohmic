// The three kinds of `always`, and what wakes them up.
// Same in: icarus. Verilator has no `x`.
`timescale 1ns/1ns
module top;
    logic [3:0] a = 1, b = 2, y, z, held;
    logic open = 0, clk = 0;
    logic [3:0] memory [4];
    logic [1:0] at = 0;
    logic [3:0] read, base = 3;
    int runs = 0;
    function automatic logic [3:0] plus(input logic [3:0] x);
        return x + base;
    endfunction
    always_comb begin
        y = a & b;
        z = y | 4'd8;
    end
    always_latch if (open) held <= a;
    always_comb read = memory[at];
    logic [3:0] viaf;
    always_comb viaf = plus(a);
    logic [3:0] ff;
    always_ff @(posedge clk) ff <= a;
    initial begin
        for (int i = 0; i < 4; i++) memory[i] = i + 5;
        #1 $display("%0d %0d %b %0d %0d", y, z, held, read, viaf);
        a = 3; #1 $display("%0d %0d %b %0d %0d", y, z, held, read, viaf);
        open = 1; #1 $display("%0d", held);
        a = 6; #1 open = 0; #1 a = 7; #1 $display("%0d", held);
        at = 2; #1 $display("%0d", read);
        memory[2] = 15; #1 $display("%0d", read);
        base = 0; #1 $display("%0d", viaf);
        clk = 1; #1 $display("%0d", ff);
    end
endmodule
