// `unique`, `unique0` and `priority`, which change nothing where they are kept.
// Same in: verilator.
`timescale 1ns/1ns
module top;
    logic [2:0] s;
    int out;
    initial begin
        #1;
        for (int i = 0; i < 8; i++) begin
            s = i;
            unique case (s)
                0, 1: out = 1;
                2, 3, 4: out = 2;
                default: out = 3;
            endcase
            priority casez (s)
                3'b1??: out += 10;
                3'b11?: out += 20;
                3'b0??: out += 30;
            endcase
            unique0 if (s == 1) out += 100;
            else if (s == 2) out += 200;
            case (s) inside
                [0:2]: out += 1000;
                5, 7: out += 2000;
                3'b1?0: out += 4000;
                default: out += 8000;
            endcase
            $display("%0d %0d", i, out);
        end
    end
endmodule
