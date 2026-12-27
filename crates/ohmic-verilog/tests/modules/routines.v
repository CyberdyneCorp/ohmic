// Functions and tasks: static, automatic and recursive ones, constant functions.
`timescale 1ns/1ns
module top;
    function automatic [63:0] factorial(input [7:0] n);
        factorial = n <= 1 ? 1 : n * factorial(n - 1);
    endfunction
    function automatic integer fib(input integer n);
        begin : body
            integer a;
            if (n < 2) fib = n; else begin
                a = fib(n - 1); fib = a + fib(n - 2); end
        end
    endfunction
    function integer log2(input integer n); begin n = n - 1; for (log2 = 0; n > 0; log2 = log2 + 1) n = n >> 1; end endfunction
    function signed [7:0] negate(input signed [7:0] x); negate = -x; endfunction
    function integer calls(input dummy); begin calls = seen + 1; seen = calls; end endfunction
    integer seen = 0;
    localparam W = log2(1000); parameter [W-1:0] MAX = ~0; reg [W-1:0] r = MAX;
    task automatic count(input integer id, input integer n, inout integer sum);
        integer i;
        for (i = 0; i < n; i = i + 1) begin #1 sum = sum + id; $display("%0t task %0d %0d", $time, id, i); end
    endtask
    task find(input [15:0] x, output integer at, output found);
        begin : look
            found = 0; at = 15;
            forever begin if (x[at]) begin found = 1; disable look; end if (at == 0) disable find; at = at - 1; end
        end
    endtask
    integer i, s1 = 0, s2 = 100; reg f; reg signed [15:0] wide;
    initial begin
        for (i = 0; i < 21; i = i + 1) $display("%0d %0d %0d", i, factorial(i), fib(i < 15 ? i : 15));
        $display("%0d %h %0d", W, MAX, log2(65537)); wide = negate(8'sd100); $display("%0d %0d", wide, negate(-128));
        repeat (3) $write("%0d ", calls(0)); $display;
        find(16'h0420, i, f); $display("%0d %b", i, f); find(0, i, f); $display("%0d %b", i, f);
        count(1, 3, s1); $display("sum %0d", s1);
    end
    initial begin #0.5 count(10, 4, s2); $display("sum %0d", s2); end
endmodule
