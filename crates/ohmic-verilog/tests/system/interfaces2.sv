// Interfaces with functions and tasks, arrays of them, and one inside of another module.
// Same in: verilator.
`timescale 1ns/1ns
interface wire_if;
    logic [7:0] a, b;
    logic [8:0] sum;
    function automatic logic [7:0] both(input logic [7:0] with_this);
        return (a & b) ^ with_this;
    endfunction
    task set(input logic [7:0] x, input logic [7:0] y);
        a = x; b = y;
    endtask
    modport add(input a, b, output sum);
endinterface
module adder(wire_if.add p);
    assign p.sum = p.a + p.b;
endmodule
module wrap(wire_if p);
    adder inner(.p(p));
endmodule
module top;
    wire_if one();
    wire_if many [2:0] ();
    wrap w(.p(one));
    for (genvar i = 0; i < 3; i++) begin : g
        adder a(.p(many[i]));
        initial begin many[i].a = i * 10; many[i].b = 1; end
    end
    initial begin
        one.set(200, 100);
        #1 $display("%0d", one.sum);
        $display("%h", one.both(8'hff));
        $display("%0d %0d %0d", many[0].sum, many[1].sum, many[2].sum);
        one.a = 1; #1 $display("%0d", one.sum);
    end
endmodule
