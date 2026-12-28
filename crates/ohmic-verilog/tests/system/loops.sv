// Loops with variables of their own, and jumps out of them.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    int total;
    logic [7:0] list [5];
    function automatic int find(input int wanted);
        for (int i = 0; i < 5; i++) begin
            if (list[i] == wanted) return i;
        end
        return -1;
    endfunction
    task automatic show(input int from);
        if (from > 3) return;
        $display("from %0d", from);
    endtask
    initial begin
        #1;
        for (int i = 0, int j = 10; i < j; i++, j--) total += j - i;
        $display("%0d", total);
        for (int i = 0; i < 5; i++) list[i] = i * i;
        $display("%0d %0d", find(9), find(10));
        total = 0;
        for (int i = 0; i < 10; i++) begin
            if (i == 2) continue;
            if (i == 6) break;
            total += i;
        end
        $display("%0d", total);
        do begin total--; if (total == 5) break; end while (total > 0);
        $display("%0d", total);
        while (1) begin total++; if (total > 20) break; end
        $display("%0d", total);
        repeat (10) begin total++; if (total < 25) continue; break; end
        $display("%0d", total);
        forever begin total += 7; if (total > 60) break; end
        $display("%0d", total);
        foreach (list[i]) begin
            if (i == 1) continue;
            $display("%0d %0d", i, list[i]);
            if (i == 3) break;
        end
        for (int i = 0; i < 3; i++)
            for (int k = 0; k < 3; k++) begin
                if (k > i) break;
                $display("%0d%0d", i, k);
            end
        show(1); show(4); show(3);
        begin
            automatic int inner = 3;
            inner += total;
            $display("%0d", inner);
        end
    end
endmodule
