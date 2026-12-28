// Drivers of parts that overlap in many ways, across the borders of 64 bits.
`timescale 1ns/1ns
module part(inout [69:0] p, input [69:0] v, input on);
  assign (pull1, strong0) p = on ? v : 70'bz;
endmodule
module top;
  reg [299:0] v = 0;
  reg [7:0] on;
  integer seed, k;
  wire [299:0] a;
  wand [299:0] b;
  wor [299:0] c;
  tri1 [299:0] d;
  assign a[199:0] = on[0] ? v[299:100] : 200'bz;
  assign (weak1, pull0) a[299:50] = v[249:0];
  assign (supply1, highz0) a[130:120] = v[10:0];
  bufif1 (a[63], v[0], on[1]), (a[64], v[1], on[2]);
  assign b[100:3] = v[97:0], b[299:64] = v[299:64], b[64:63] = v[5:4];
  assign c[100:3] = v[97:0], c[299:64] = v[299:64], c[127:0] = {v[63:0], v[127:64]};
  assign d[255:192] = on[3] ? v[63:0] : 64'bz, d[200:190] = on[4] ? v[20:10] : 11'bz;
  genvar g;
  generate for (g = 0; g < 4; g = g + 1) begin : parts
    part one(a[g * 71 + 69:g * 71], v[g * 9 + 69:g * 9], on[g + 4]);
    part two(d[g * 71 + 73:g * 71 + 4], v[g * 9 + 100:g * 9 + 31], on[g]);
  end endgenerate
  initial begin
    seed = 7;
    for (k = 0; k < 40; k = k + 1) begin
      v = {v[260:0], v[299:261]} ^ {10{seed}};
      if (k % 5 == 3) v[k * 7 +: 9] = 9'b101001010;
      on = seed[23:16];
      seed = seed * 1103515245 + 12345;
      #1 $display("%h\n%h\n%h\n%h", a, b, c, d);
      if (k % 8 == 0) $display("%b\n%b", a, d);
    end
  end
endmodule
