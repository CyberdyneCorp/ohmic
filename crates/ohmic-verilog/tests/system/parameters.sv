// Parameters with types, with structures, and types as parameters.
// Same in: verilator.
`timescale 1ns/1ns
typedef struct packed { logic [3:0] a; logic [3:0] b; } pair_t;
module show #(parameter type T = logic [3:0], parameter int COUNT = 2, parameter pair_t P = '{a: 1, b: 2},
              localparam int WIDTH = $bits(T) * COUNT)(input T in [COUNT], output logic [WIDTH-1:0] flat);
    always_comb for (int i = 0; i < COUNT; i++) flat[i * $bits(T) +: $bits(T)] = in[i];
    initial #1 $display("%0d %0d %0d %0d", $bits(T), WIDTH, P.a, P.b);
endmodule
module top;
    logic [3:0] a [2] = '{4'h3, 4'h9};
    pair_t b [3];
    logic [7:0] fa;
    logic [23:0] fb;
    localparam pair_t Q = 8'h7e;
    localparam logic [7:0] R = Q.b + 8'd1;
    localparam byte unsigned S = 8'd250 + 8'd10;
    parameter real HALF = 1.0 / 2;
    parameter shortint NEGATIVE = -7;
    const int fixed = 12;
    show x(.in(a), .flat(fa));
    show #(.T(pair_t), .COUNT(3), .P(Q)) y(.in(b), .flat(fb));
    initial begin
        b[0] = '{1, 2}; b[1] = '{3, 4}; b[2] = '{5, 6};
        #2 $display("%h %h", fa, fb);
        $display("%0d %0d %.2f %0d %0d", R, S, HALF, NEGATIVE, fixed);
    end
endmodule
