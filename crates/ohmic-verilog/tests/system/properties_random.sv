// Random properties of `tools/check_properties.py`, with every result of every attempt (16.8 to 16.14).
// Same in: none. No free simulator knows such sequences. The results are those that the script calculates.
module top;
    logic clk = 0;
    int n = 0;
    logic [23:0] all_a = 24'hdd5576;
    wire a = all_a[n];
    logic [23:0] all_b = 24'hb7705f;
    wire b = all_b[n];
    logic [23:0] all_c = 24'hb17a70;
    wire c = all_c[n];
    p0: assert property (@(posedge clk) (a[*1:2]) |=> (!b))
        $display("0 %0d 1", $sampled(n)); else $display("0 %0d 0", $sampled(n));
    p1: assert property (@(posedge clk) (b[=2]) |=> ((!a or a) |=> ((c ##[2:3] (c ##1 b ##1 b)))))
        $display("1 %0d 1", $sampled(n)); else $display("1 %0d 0", $sampled(n));
    p2: assert property (@(posedge clk) (b[*1]) |=> (((c) and (((c[*2])[*1:2])))))
        $display("2 %0d 1", $sampled(n)); else $display("2 %0d 0", $sampled(n));
    p3: assert property (@(posedge clk) c |=> (not ((!b ##[1:$] c ##2 b)[*2])))
        $display("3 %0d 1", $sampled(n)); else $display("3 %0d 0", $sampled(n));
    p4: assert property (@(posedge clk) (b or b) |=> ((a ##0 a) |=> (((##1 a ##[0:1] c) ##2 (b or c)))))
        $display("4 %0d 1", $sampled(n)); else $display("4 %0d 0", $sampled(n));
    p5: assert property (@(posedge clk) (a ##2 !a) |=> ((a or !c) |=> ((c ##1 (a ##1 a)))))
        $display("5 %0d 1", $sampled(n)); else $display("5 %0d 0", $sampled(n));
    p6: assert property (@(posedge clk) (((!a or a) |-> ((##[2:$] (##2 !a)))) and (((not ((##2 !c)[*1:$])) and (((b throughout !a) or !c))))))
        $display("6 %0d 1", $sampled(n)); else $display("6 %0d 0", $sampled(n));
    p7: assert property (@(posedge clk) (((b ##[2:$] !c ##[1:2] b) |=> (a)) and ((c ##2 b) |-> (((a[->1]) ##[2:4] (b ##1 a ##1 !b))))))
        $display("7 %0d 1", $sampled(n)); else $display("7 %0d 0", $sampled(n));
    p8: assert property (@(posedge clk) ((c |-> (!c)) and (!b |-> ((c[*2:3])))))
        $display("8 %0d 1", $sampled(n)); else $display("8 %0d 0", $sampled(n));
    p9: assert property (@(posedge clk) (c[=2]))
        $display("9 %0d 1", $sampled(n)); else $display("9 %0d 0", $sampled(n));
    p10: assert property (@(posedge clk) (!b[->1]) |=> (not (c[=1])))
        $display("10 %0d 1", $sampled(n)); else $display("10 %0d 0", $sampled(n));
    p11: assert property (@(posedge clk) !b |-> ((c ##1 (a[*0]))))
        $display("11 %0d 1", $sampled(n)); else $display("11 %0d 0", $sampled(n));
    p12: assert property (@(posedge clk) a |-> (if (!c) (not !b) else ((a[->1]))))
        $display("12 %0d 1", $sampled(n)); else $display("12 %0d 0", $sampled(n));
    p13: assert property (@(posedge clk) c |-> ((a or b) |-> (b)))
        $display("13 %0d 1", $sampled(n)); else $display("13 %0d 0", $sampled(n));
    p14: assert property (@(posedge clk) c)
        $display("14 %0d 1", $sampled(n)); else $display("14 %0d 0", $sampled(n));
    p15: assert property (@(posedge clk) a)
        $display("15 %0d 1", $sampled(n)); else $display("15 %0d 0", $sampled(n));
    p16: assert property (@(posedge clk) a |=> ((!c ##2 c ##2 b) |-> (((c[*2:$]) ##2 (a ##1 a)))))
        $display("16 %0d 1", $sampled(n)); else $display("16 %0d 0", $sampled(n));
    p17: assert property (@(posedge clk) (a ##[1:$] !c) |-> ((!a[->2]) |=> (((b or a) ##2 (b ##[2:$] a ##2 a)))))
        $display("17 %0d 1", $sampled(n)); else $display("17 %0d 0", $sampled(n));
    p18: assert property (@(posedge clk) c |=> (if (c) (((a ##2 c ##[0:1] !c) or a)) else (a)))
        $display("18 %0d 1", $sampled(n)); else $display("18 %0d 0", $sampled(n));
    p19: assert property (@(posedge clk) not (##0 (c[->1:2])))
        $display("19 %0d 1", $sampled(n)); else $display("19 %0d 0", $sampled(n));
    p20: assert property (@(posedge clk) (a throughout !b) |=> (((not (!c throughout (a[*1]))) and ((a[*2:3])))))
        $display("20 %0d 1", $sampled(n)); else $display("20 %0d 0", $sampled(n));
    p21: assert property (@(posedge clk) (((!b[*1]) |=> (((c[*2]) ##0 (!a[=1])))) and ((a[->2]) |=> (!a))))
        $display("21 %0d 1", $sampled(n)); else $display("21 %0d 0", $sampled(n));
    p22: assert property (@(posedge clk) if (a) (not (a throughout (b throughout !b))) else (a))
        $display("22 %0d 1", $sampled(n)); else $display("22 %0d 0", $sampled(n));
    p23: assert property (@(posedge clk) (a or (a[=1])))
        $display("23 %0d 1", $sampled(n)); else $display("23 %0d 0", $sampled(n));
    p24: assert property (@(posedge clk) (##0 (!c ##1 a ##2 b)))
        $display("24 %0d 1", $sampled(n)); else $display("24 %0d 0", $sampled(n));
    p25: assert property (@(posedge clk) (a[=1]) |-> (c |=> (not !a)))
        $display("25 %0d 1", $sampled(n)); else $display("25 %0d 0", $sampled(n));
    p26: assert property (@(posedge clk) (c ##[2:4] b) |-> (((b[->1:2]) ##1 (!b[->2]))))
        $display("26 %0d 1", $sampled(n)); else $display("26 %0d 0", $sampled(n));
    p27: assert property (@(posedge clk) not (##2 (b[->2])))
        $display("27 %0d 1", $sampled(n)); else $display("27 %0d 0", $sampled(n));
    p28: assert property (@(posedge clk) !b)
        $display("28 %0d 1", $sampled(n)); else $display("28 %0d 0", $sampled(n));
    p29: assert property (@(posedge clk) (##2 (a[*1])))
        $display("29 %0d 1", $sampled(n)); else $display("29 %0d 0", $sampled(n));
    initial repeat (24) begin #1 clk = 1; #1 clk = 0; n++; end
endmodule
