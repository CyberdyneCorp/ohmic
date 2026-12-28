// Names outside of modules, in blocks, and in a nested scope.
// Same in: verilator.
`timescale 1ns/1ns
localparam int OUTER = 40;
int shared = 5;
function automatic int twice(int x);
    return 2 * x;
endfunction
module other;
    initial #3 shared += OUTER;
endmodule
module top;
    other o();
    int x = 1;
    initial begin : main
        int x = 2;
        begin : inner
            static int x = 3;
            $display("%0d", x);
        end : inner
        $display("%0d %0d %0d", x, top.x, $unit::shared);
        #5 $display("%0d %0d", shared, twice(shared));
    end : main
    initial fork
        #1 $display("one");
        begin : two
            automatic int late = 2;
            #late $display("two");
        end
    join
    event e;
    initial begin #7 -> e; end
    always @(e) $display("event %0t", $time);
    initial begin wait (shared > 10); $display("waited %0t", $time); end
endmodule
