// Assertions at each clock, and values from earlier events (16.9.3 and 16.14).
// Same in: verilator. Icarus Verilog 12 has no properties.
module top;
    bit clk = 0, reset = 1, req = 0, ack = 0;
    bit [7:0] data = 0;
    int n = 0;
    int failures[8], marks[8];
    function automatic void note(int which);
        failures[which]++;
        marks[which] = marks[which] * 31 + n;
    endfunction
    default clocking cb @(posedge clk); endclocking
    p1: assert property (disable iff (reset) req |-> ack) else note(0);
    p2: assert property (disable iff (reset) req |=> ack) else note(2);
    p3: assert property (@(posedge clk) $rose(req) |-> data > $past(data)) else note(3);
    p4: assert property (@(posedge clk) $fell(ack) |-> $stable(data)) else note(4);
    p5: assert property (@(posedge clk) $past(req, 3) |-> ack || data[0]) else note(5);
    p6: assert property (@(posedge clk) not (req && ack && data[1])) else note(6);
    p7: assert property (@(posedge clk) $changed(data) |=> !req) else note(7);
    initial begin
        repeat (60) begin
            #5 clk = 1;
            #2 n++;
            reset = n < 4 || n == 30;
            req = n * 7 % 5 < 2;
            ack = n * 3 % 7 > 2;
            if (n % 3 == 0) data = data * 5 + 3;
            #3 clk = 0;
        end
        foreach (failures[i]) $display("p%0d failed %0d times: %0d", i, failures[i], marks[i]);
        $finish;
    end
endmodule
