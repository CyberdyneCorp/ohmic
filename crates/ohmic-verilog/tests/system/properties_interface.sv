// Assertions in interfaces and generated blocks, with repetitions, `throughout`, `or`, `and` and `if`.
// Same in: none. Verilator 5.020 has none of these. Checked by hand.
interface link(input logic clk);
    logic valid, ready;
    logic [3:0] data;
    clocking cb @(posedge clk);
        input valid, ready, data;
    endclocking
    default clocking cb;
    // What is offered stays until it is taken.
    property held;
        valid && !ready |=> valid && $stable(data);
    endproperty
    stays: assert property (held) else $display("%0t %m stays: %0d after %0d", $time, $sampled(data), $past(data));
endinterface

module tail #(parameter MOST = 2) (link l);
    property quick(n);
        disable iff (!l.valid) @(l.cb) l.cb.valid |-> ##[0:n] l.cb.ready;
    endproperty
    assert property (quick(MOST)) else $display("%0t quick %0d", $time, MOST);
    for (genvar i = 0; i < 2; i++) begin : bit_of
        c: cover property (@(posedge l.clk) l.data[i] ##1 !l.data[i]);
    end
    default disable iff (0);
endmodule

module top;
    logic clk = 0;
    always #5 clk = !clk;
    link l(clk);
    tail #(1) t(l);
    int hits;
    sequence both(a, b, n = 1); a ##n b; endsequence
    sequence twice(s); s ##1 s; endsequence
    default clocking @(posedge clk); endclocking
    cover property (twice(both(l.valid, !l.ready, .n(0)))) hits++;
    assert property ($rose(l.valid) |-> (l.ready throughout l.valid[->2]) or l.valid[=1:2] ##1 l.ready)
        else $display("%0t long", $time);
    assert property (l.valid and !l.ready |=> if (l.ready) l.data != 0 else l.data > 1) else $display("%0t if", $time);
    assert property ((l.valid |-> l.data != 7) and not (##2 l.data == 9)) else $display("%0t both", $time);
    initial begin
        l.valid = 0; l.ready = 0; l.data = 0;
        for (int i = 0; i < 24; i++) begin
            @(posedge clk);
            l.valid <= i % 7 > 1;
            l.ready <= i % 5 > 2;
            l.data <= i * 3 % 11;
        end
        #1 $display("%0d hits", hits);
        $finish;
    end
endmodule
