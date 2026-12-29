// A task that disables itself ends all its calls (IEEE 1364-2005, 10.3), and a block only itself.
`timescale 1ns/1ns
module top;
  integer i, count;
  task call;
    begin
      #2 if ($time < 3) disable call;
      #5 $display("never");
    end
  endtask
  initial begin
    fork call; #1 call; join
    $display("%0t", $time);
    count = 0;
    for (i = 0; i < 6; i = i + 1) begin : round
      if (i % 2) disable round;
      count = count + i;
    end
    $display("%0d", count);
  end
endmodule
