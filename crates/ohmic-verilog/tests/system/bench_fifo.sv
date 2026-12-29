// A whole test bench: a FIFO with a scoreboard in a queue, and the same with a fault that it has to find.
// Same in: verilator. Icarus Verilog 12 has no mailboxes and no properties.
`timescale 1ns/1ns
module fifo #(parameter int DEPTH = 4, parameter bit HAS_FAULT = 0) (
    input  logic       clk, reset, push, pop,
    input  logic [7:0] in,
    output logic [7:0] out,
    output logic       full, empty
);
    logic [7:0] store [DEPTH];
    int first, count;
    wire takes = push && !full, gives = pop && !empty;
    assign full = count == DEPTH;
    assign empty = count == 0;
    assign out = store[first];
    always_ff @(posedge clk)
        if (reset) begin
            first <= 0;
            count <= 0;
        end else begin
            if (takes) store[(first + count) % DEPTH] <= in;
            if (gives) first <= (first + 1) % DEPTH;
            // The fault: a word is lost if the last free place is filled while another word leaves.
            if (HAS_FAULT && takes && gives && count == DEPTH - 1) count <= count - 1;
            else count <= count + int'(takes) - int'(gives);
        end
endmodule

typedef struct packed { logic [7:0] data; int number; } word_t;

module bench #(parameter bit HAS_FAULT = 0) (output bit is_done);
    bit clk = 0, reset = 1, push = 0, pop = 0;
    logic [7:0] in = 0, out;
    logic full, empty;
    fifo #(.HAS_FAULT(HAS_FAULT)) dut (.*);
    always #5 clk = !clk;

    word_t expected[$], next, right;
    mailbox #(word_t) seen = new();
    int sent, received, mistakes, broken;
    int coverage[string];
    int unsigned state = 7;
    function automatic int unsigned random(int unsigned below);
        state = state * 32'd1103515245 + 32'd12345;
        return (state >> 16) % below;
    endfunction

    // What goes in and comes out at each clock.
    always @(posedge clk) if (!reset) begin
        if (pop && !empty) begin
            automatic word_t word = '{data: out, number: received};
            received++;
            seen.put(word);
        end
        if (push && !full) begin
            automatic word_t word = '{data: in, number: sent};
            expected.push_back(word);
            sent++;
        end
        if (full) coverage["full"]++;
        if (empty) coverage["empty"]++;
        if (push && pop) coverage["both"]++;
    end

    // The scoreboard compares in its own time.
    task check(word_t word);
        if (expected.size() == 0) begin
            mistakes++;
            return;
        end
        right = expected.pop_front();
        if (right.data !== word.data) begin
            mistakes++;
            if (mistakes == 1)
                $display("%0t: word %0d is %h and not %h", $time, word.number, word.data, right.data);
        end
    endtask

    task score();
        forever begin
            seen.get(next);
            check(next);
        end
    endtask

    function void note();
        broken++;
    endfunction
    never_both: assert property (@(posedge clk) disable iff (reset) !(full && empty)) else note();
    keeps: assert property (@(posedge clk) disable iff (reset) full && !pop |=> full) else note();

    initial begin
        fork
            score();
        join_none
        repeat (2) @(negedge clk);
        reset = 0;
        for (int phase = 0; phase < 3; phase++)
            repeat (60) begin
                push = random(4) > phase;
                pop = random(4) < phase + 1;
                in = 8'(random(256));
                @(negedge clk);
            end
        push = 0;
        pop = 1;
        repeat (8) @(negedge clk);
        disable fork;
        $display("fault %0d: %0d sent, %0d received, %0d left, %0d broken rules, %s", HAS_FAULT, sent,
            received, expected.size(), broken, mistakes == 0 && expected.size() == 0 ? "right" : "WRONG");
        foreach (coverage[name]) $display("    %s: %0d", name, coverage[name]);
        is_done = 1;
    end
endmodule

module top;
    bit [1:0] done;
    bench good(done[0]);
    bench #(.HAS_FAULT(1)) bad(done[1]);
    initial begin
        wait (done[0]);
        wait (done[1]);
        $finish;
    end
endmodule
