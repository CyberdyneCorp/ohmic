// Texts on their way to variables from a program, while the machine throws old texts away (24.3.1).
// Same in: none. Verilator 5.020 ignores the delay of `<= #5`. Checked by hand.
`timescale 1ns/1ns
module top;
  string far = "none", near = "none";
  writer writer();
endmodule

program writer;
  string work;
  task fill();
    for (int i = 0; i < 6000; i++) work = {100{$sformatf("%064d", i)}};
  endtask
  initial begin
    top.far <= #5 {"la", "te"};
    top.near <= {"so", "on"};
    fill();
    #1 $display("%s %s", top.near, top.far);
    fill();
    #5 $display("%s %s %s", top.near, top.far, work.substr(6396, 6399));
  end
endprogram
