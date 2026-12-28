// Functions without a result, with defaults, names, references and outputs.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    typedef logic [7:0] number_t;
    int calls = 0;
    int data [4];
    function void note(input number_t what = 7);
        calls++;
        $display("note %0d", what);
    endfunction
    function automatic int add(input int a, input int b = 10, input int c = 100);
        return a + b + c;
    endfunction
    function automatic void swap(ref int a, ref int b);
        int keep = a;
        a = b;
        b = keep;
    endfunction
    function automatic int divide(input int a, b, output int rest);
        rest = a % b;
        return a / b;
    endfunction
    function automatic int fact(input int n);
        if (n <= 1) return 1;
        return n * fact(n - 1);
    endfunction
    function automatic int sum(input int list [4]);
        sum = 0;
        foreach (list[i]) sum += list[i];
    endfunction
    function int counter();
        static int kept = 0;
        kept++;
        return kept;
    endfunction
    task automatic wait_and_add(input int by, inout int value);
        #by value += by;
    endtask
    int x = 1, y = 2, rest, q;
    initial begin
        note(); note(3); note(.what(9));
        $display("%0d %0d %0d %0d", add(1), add(1, 2), add(1, , 3), add(.c(5), .a(1)));
        swap(x, y); $display("%0d %0d", x, y);
        q = divide(17, 5, rest); $display("%0d %0d", q, rest);
        $display("%0d", fact(6));
        data = '{1, 2, 3, 4}; $display("%0d", sum(data));
        void'(counter()); void'(counter()); $display("%0d", counter());
        wait_and_add(3, x); $display("%0d %0d", x, $time);
        $display("%0d", calls);
    end
endmodule
