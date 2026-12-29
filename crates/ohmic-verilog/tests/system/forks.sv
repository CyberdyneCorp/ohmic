// Processes that nobody waits for: join_any, join_none, wait fork and disable fork (9.3.2 and 9.6).
// Same in: none. In Verilator 5.020 the copies of a process share their variables. Checked by hand.
`timescale 1ns/1ns
module top;
  int done; event go;
  task automatic work(input int id, input int wait_for);
    int mine = id * 10;
    #(wait_for) mine += 1;
    $display("%0t work %0d %0d", $time, id, mine);
  endtask
  task automatic start(input int id);
    int local_id = id + 100;
    fork
      begin #(id) $display("%0t start %0d %0d", $time, id, local_id); done++; end
    join_none
    local_id = local_id + 1000;
  endtask
  initial begin
    fork
      #3 $display("%0t a", $time);
      #1 $display("%0t b", $time);
      #2 $display("%0t c", $time);
    join_any
    $display("%0t any", $time);
    wait fork;
    $display("%0t all", $time);
    for (int i = 0; i < 4; i++) begin
      automatic int k = i;
      fork
        begin
          repeat (k + 1) #1 $display("%0t loop %0d %0d", $time, k, i);
          work(k, 2);
        end
      join_none
    end
    $display("%0t none", $time);
    wait fork;
    $display("%0t end", $time);
    for (int i = 1; i <= 3; i++) start(i);
    wait (done == 3);
    $display("%0t tasks", $time);
    fork : both
      #5 $display("never");
      #1 $display("%0t first", $time);
    join_any
    disable both;
    fork
      forever #1 $display("%0t tick", $time);
      begin fork #10 $display("never 2"); join_none end
    join_none
    #3;
    disable fork;
    $display("%0t quiet", $time);
    begin
      automatic int flag = 0;
      fork begin #4 flag = 1; end join_none
      wait (flag == 1);
      $display("%0t flag", $time);
    end
    #20 $display("%0t over", $time);
    $finish;
  end
endmodule
