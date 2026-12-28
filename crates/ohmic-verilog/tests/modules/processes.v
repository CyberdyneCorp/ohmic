// `fork`, `disable` of blocks and tasks elsewhere, and events on the right side of assignments.
`timescale 1ns/100ps
module top;
    reg [3:0] a = 0, b = 0, c = 0;
    reg clk = 0;
    integer i, n = 0;
    always #5 clk = ~clk;

    initial begin
        fork
            #2 $display("first %0t", $time);
            begin #3 $display("second %0t", $time); #1 $display("more %0t", $time); end
            begin : inner #1 $display("third %0t", $time); #10 $display("never"); end
        join
        $display("joined %0t", $time);
        fork join
        fork : named
            reg [7:0] own;
            begin own = 7; #4 $display("own %0d %0t", own, $time); end
            fork #1 n = n + 1; #2 n = n + 1; join
        join
        $display("again %0d %0t", n, $time);
    end
    initial #6 disable inner;

    // A part stops all others, and later the block around them.
    initial begin : outer
        #1;
        fork : parts
            #100 $display("no");
            begin #7.4 disable parts; $display("not here"); end
        join
        $display("after parts %0t", $time);
        fork
            #100 $display("no");
            begin #3 disable outer; $display("not here"); end
        join
        $display("not here");
    end

    task pause(input integer d);
        begin #d $display("pause ends %0t", $time); end
    endtask
    initial begin pause(30); $display("pause left %0t", $time); end
    initial #21 disable pause;

    // The block that is stopped goes on with its loop.
    always begin : loop
        for (i = 0; i < 10; i = i + 1) begin : body
            #7 c = c + 1;
            if (i == 2) disable body;
            #1 $display("body %0d %0t", i, $time);
        end
        #1000;
    end
    initial begin #40 disable loop; #1 $display("loop left c=%0d", c); end

    // Both sides are read before the wait.
    initial begin a = repeat (3) @(posedge clk) a + 9; $display("a %0d %0t", a, $time); end
    initial begin
        b <= repeat (2) @(posedge clk) 4'd3;
        b <= @(negedge clk) 4'd4;
        b <= repeat (0) @(negedge clk) 4'd5;
        $display("goes on %0t %0d", $time, b);
        #60 $finish(0);
    end
    always @(b) if ($time > 0) $display("b %0d %0t", b, $time);

    // Tasks with a fork inside, at the same time from two places.
    task automatic both(input integer p, q, output integer r);
        begin fork #p; #q; join r = p + q; end
    endtask
    integer x, y;
    initial begin #50 both(1, 3, x); $display("x %0d %0t", x, $time); end
    initial begin #50 both(7, 2, y); $display("y %0d %0t", y, $time); end
endmodule
