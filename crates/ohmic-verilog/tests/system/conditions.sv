// Events with `iff`, constant arrays, arrays of instances by their number, and parameters
// Same in: verilator.
// without a default.
`timescale 1ns/1ns
package tables;
    localparam int PRIMES [4] = '{2, 3, 5, 7};
    localparam logic [7:0] ROM [2][2] = '{'{8'h11, 8'h22}, '{8'h33, 8'h44}};
endpackage

module adder #(int WIDTH, parameter int STEP = 1)(input logic [WIDTH-1:0] a, output logic [WIDTH-1:0] y);
    assign y = a + WIDTH'(STEP);
endmodule

module top;
    import tables::*;
    localparam int OWN [3] = '{10, 20, 30};
    typedef enum {A, B, C} abc_t;
    abc_t e;
    logic clk = 0, ready = 0, reset = 0;
    int taken, any;
    logic [3:0] in = 4'd9, out;
    logic [2:0][3:0] ins = 12'h123, outs;

    always #5 clk = ~clk;
    always_ff @(posedge clk iff ready or posedge reset)
        if (reset) taken <= 0; else taken <= taken + 1;
    always @(posedge clk iff ready, negedge clk iff !ready) any = any + 1;

    adder #(4) one(.a(in), .y(out));
    adder #(.WIDTH(4), .STEP(2)) many [3](.a(ins), .y(outs));

    initial begin
        #1 reset = 1; #1 reset = 0;
        #10 ready = 1;                              // 12
        #20 ready = 0;                              // 32
        #12 $display("%0d %0d", taken, any);        // 44: edges at 15 and 25; also 10 and 40
        foreach (PRIMES[i]) $display("%0d %0d", i, PRIMES[i]);
        $display("%h %h %0d", ROM[1][0], tables::ROM[0][1], OWN[2]);
        $display("%0d %h", out, outs);
        e = B;
        $display("%s %s", e.next().name(), e.next().next().name());
        $finish;
    end
endmodule
