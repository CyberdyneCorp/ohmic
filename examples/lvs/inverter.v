// The inverter as place and route would write it: a cell of a library, and no supplies.
module inverter (A, Y);
  input A;
  output Y;
  sky130_inv_2 stage (.A(A), .Y(Y));
endmodule
