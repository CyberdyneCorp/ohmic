// Several copies of a process at once, each with variables of its own (9.3.2 and 6.21).
// Same in: none. In Verilator 5.020 they share their variables. Checked by hand.
`timescale 1ns/1ns
module top;
  mailbox #(int) box = new(1);
  int total = 0;
  task automatic work(input int id, input int pause);
    int own = id * 10;
    #(pause) own += 1;
    total += own;
    $display("%0t work %0d %0d", $time, id, own);
  endtask
  task automatic start(input int id);
    int mine = id + 100;
    fork
      begin #(id * 2) $display("%0t start %0d %0d", $time, id, mine); end
    join_none
    #1 mine = mine;
  endtask
  task automatic copy(input longint t0);
    #25 $display("%0t copy of %0t", $time, t0);
  endtask
  // Every edge starts one more copy.
  logic clk = 0;
  always @(posedge clk)
    fork
      copy($time);
    join_none
  initial begin
    #3 clk = 1; #1 clk = 0; #9 clk = 1; #1 clk = 0; #9 clk = 1;
  end
  initial begin
    fork
      #300 $display("%0t a", $time);
      #100 $display("%0t b", $time);
      #200 $display("%0t c", $time);
    join_any
    $display("%0t any", $time);
    wait fork;
    $display("%0t all", $time);
    for (int i = 0; i < 4; i++) begin
      automatic int k = i;
      fork
        begin
          work(k, 2 + k);
          #20 $display("%0t loop %0d", $time, k);
        end
      join_none
    end
    $display("%0t none", $time);
    wait fork;
    $display("%0t total %0d", $time, total);
    for (int i = 1; i <= 3; i++) start(i);
    #20;
    // What a stopped process has started stops with it.
    fork
      begin
        fork #7 $display("never"); #3 $display("%0t inner", $time); join_none
        #2 $display("%0t outer ends", $time);
      end
      forever #2 $display("%0t tick", $time);
    join_none
    #5 disable fork;
    #20 $display("%0t quiet", $time);
    // Two producers and a mailbox with one place.
    fork
      begin box.put(1); box.put(2); #1 $display("%0t both put", $time); end
      begin
        int n;
        #10 box.get(n); $display("%0t got %0d", $time, n);
        #10 box.get(n); $display("%0t got %0d", $time, n);
      end
    join
    $display("%0t end", $time);
    $finish;
  end
endmodule
