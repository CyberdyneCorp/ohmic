// Enumerations: their values, their methods, and state machines with them.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    enum {A, B, C} first;
    typedef enum logic [2:0] {IDLE = 3'd1, RUN, STOP = 3'd6, LAST} state_t;
    typedef enum bit [7:0] {X[3], Y[2:4] = 8'd20, Z} many_t;
    typedef enum integer {RED = -1, GREEN = 5} color_t;
    state_t state, next;
    many_t many;
    color_t color;

    initial begin
        #1;
        $display("%0d %0d %0d %0d", A, B, C, first);
        $display("%0d %0d %0d %0d", IDLE, RUN, STOP, LAST);
        $display("%0d %0d %0d %0d %0d %0d %0d", X0, X1, X2, Y2, Y3, Y4, Z);
        state = IDLE;
        $display("%0d %0d %0d", state.first(), state.last(), state.num());
        repeat (5) begin
            next = state.next();
            $display("%s %0d %s", state.name(), next, next.name());
            state = next;
        end
        $display("%0d %0d", state.next(2), state.prev());
        state = state.prev(3);
        $display("%0d", state);
        state = state_t'(3'd5);
        $display("[%s] %0d", state.name(), state);
        color = GREEN; $display("%0d %0d", color, color - 10);
        color = color.next; $display("%0d %s", color, color.name);
        if (state != IDLE) $display("not idle");
        case (color)
            RED: $display("red");
            GREEN: $display("green");
        endcase
    end
endmodule
