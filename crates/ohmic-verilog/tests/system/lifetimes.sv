// Static variables of automatic routines, which all calls share, and references that nobody writes to.
// Same in: verilator.
`timescale 1ns/1ns
module meter #(parameter int START = 0);
    task automatic step(input int by);
        static int total = START;
        automatic int fresh = 5;
        begin : inner
            static int calls = 100;
            calls++; fresh++; total += by;
            $display("%0d: %0d %0d %0d", START, total, calls, fresh);
        end
    endtask
    initial begin #1 step(1); step(2); end
    initial #(START + 2) step(3);
endmodule
module top;
    function automatic int deep(input int n);
        static int calls = 0;
        int kept = n;
        calls++;
        if (n > 0) void'(deep(n - 1));
        return kept == n ? calls : -1;
    endfunction
    function int count(input int by, output int twice);
        static int total = 10;
        total += by;
        twice = 2 * total;
        return total;
    endfunction
    task automatic later(const ref int value);
        #20 $display("%0d", value);
    endtask
    int a, b, watched = 1;
    meter #(0) first();
    meter #(5) second();
    initial begin
        $display("%0d", deep(3)); $display("%0d", deep(0));
        a = count(1, b); $display("%0d %0d", a, b);
        a = count(2, b); $display("%0d %0d", a, b);
        later(watched);
        #1 $finish;
    end
    initial #10 watched = 7;
endmodule
