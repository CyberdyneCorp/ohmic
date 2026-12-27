// Generated hardware, hierarchy, parameters.
`timescale 1ns/1ns
module full_adder(input a, b, ci, output s, co);
    wire p; assign p = a ^ b; assign {co, s} = {1'b0, a} + {1'b0, b} + {1'b0, ci};
endmodule
module adder #(parameter N = 4, parameter KIND = 0) (input [N-1:0] a, b, input ci, output [N-1:0] s, output co);
    genvar i;
    generate
        if (KIND == 0) begin : ripple
            wire [N:0] c; assign c[0] = ci; assign co = c[N];
            for (i = 0; i < N; i = i + 1) begin : bits
                full_adder fa(a[i], b[i], c[i], s[i], c[i+1]);
                if (i == N - 1) initial $display("%m is the last");
            end
        end else begin : direct
            assign {co, s} = a + b + ci;
        end
    endgenerate
    generate case (N) 4: initial $display("four"); 8, 9: initial $display("eight or nine"); default: initial $display("%0d", N); endcase endgenerate
endmodule
module tree #(parameter N = 8) (input [N-1:0] x, output y);
    generate if (N == 1) assign y = x[0]; else begin : halves
        wire l, r; localparam H = N / 2;
        tree #(H) low(x[H-1:0], l); tree #(N - H) high(.x(x[N-1:H]), .y(r));
        assign y = l ^ r;
    end endgenerate
endmodule
module top;
    reg [7:0] a, b; reg ci; wire [7:0] s; wire co; wire [3:0] t; wire cp; wire y;
    adder #(8) x(a, b, ci, s, co); adder #(.KIND(1)) z(.a(a[3:0]), .b(b[7:4]), .ci(ci), .s(t), .co(cp));
    tree #(8) p(a, y);
    genvar g; wire [3:0] inv; for (g = 0; g < 4; g = g + 1) not (inv[g], a[g]);
    integer i;
    initial for (i = 0; i < 40; i = i + 1) begin
        a = i * 37; b = i * 91 + 5; ci = i[2];
        #1 $display("%d + %d + %b = %b %d, %b %d, parity %b, %b", a, b, ci, co, s, cp, t, y, inv);
    end
endmodule
