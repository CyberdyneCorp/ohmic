// Packages, their import, and names with `::`.
// Same in: verilator.
`timescale 1ns/1ns
package base;
    localparam int WIDTH = 8;
    typedef logic [WIDTH-1:0] data_t;
    typedef enum logic [1:0] {ADD, SUB, AND} op_t;
    function automatic data_t double(input data_t x);
        return x << 1;
    endfunction
endpackage
package more;
    import base::*;
    parameter data_t START = 8'h11;
    typedef struct packed { op_t op; data_t a, b; } request_t;
endpackage : more
module unit import base::*; import more::request_t; #(parameter int N = WIDTH)
    (input request_t in, output data_t out);
    always_comb
        case (in.op)
            ADD: out = in.a + in.b;
            SUB: out = in.a - in.b;
            AND: out = in.a & in.b;
            default: out = '0;
        endcase
endmodule
module top;
    more::request_t in;
    base::data_t out;
    unit dut(.in, .out);
    import base::SUB;
    initial begin
        in = '{op: base::ADD, a: more::START, b: 8'h22}; #1 $display("%h", out);
        in.op = SUB; #1 $display("%h", out);
        in.op = base::AND; #1 $display("%h", out);
        $display("%h %0d %0d", base::double(8'h41), base::WIDTH, dut.N);
    end
endmodule
