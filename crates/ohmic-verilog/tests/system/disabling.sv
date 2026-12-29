// `disable` of a block or task that is around it, or that several processes are in (9.6.2).
// Same in: icarus. Verilator 5.020 cannot disable a task or a block of another process.
`timescale 1ns/1ns
module top;
  // Ends every call of the task, also from within.
  task automatic call(input int id, input int pause);
    #(pause) if (id == 1) disable call;
    #5 $display("never: call %0d", id);
  endtask
  initial begin
    // What a `fork` in the block has started ends with it.
    begin : inner
      fork #3 $display("never: inner"); join_none
      #1 disable inner;
      $display("never: behind");
    end
    $display("%0t inner", $time);
    #5;
    // It stops here although the block is over.
    begin : over
      fork #3 $display("never: over"); join_none
    end
    #1 disable over;
    #5 $display("%0t over", $time);
    fork call(1, 2); call(2, 3); join
    $display("%0t calls", $time);
    // What the process has started before the block goes on.
    fork #10 $display("%0t before", $time); join_none
    begin : waits #100 $display("never: waits"); end
    $display("%0t waits", $time);
    #20 $finish;
  end
  initial #17 disable waits;
endmodule
