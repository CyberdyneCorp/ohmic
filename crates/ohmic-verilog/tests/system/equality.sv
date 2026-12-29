// `==` of lists, maps and structures looks at each element, and is unknown if unknown bits matter (11.2.2, 11.4.5).
// Same in: none. Icarus Verilog 12 cannot compare them, and Verilator 5.020 has no `x`. Calculated by hand.
module top;
  typedef struct { logic [3:0] v; int q[$]; string s; } record;
  record a, b;
  logic [3:0] p[$], q[$];
  logic m[string], n[string];
  real x[$], y[$];
  initial begin
    p = '{4'b1x00, 4'd2}; q = p;
    $display("the same: %b %b %b %b", p == q, p != q, p === q, p !== q);
    q[0] = 4'b1000;
    $display("perhaps:  %b %b %b %b", p == q, p != q, p === q, p !== q);
    q[1] = 3;
    $display("differs:  %b %b %b %b", p == q, p != q, p === q, p !== q);
    q = '{4'b1000};
    $display("shorter:  %b %b", p == q, p != q);
    a.v = 4'bx; b = a;
    $display("record:   %b %b", a == b, a === b);
    b.s = "z";
    $display("text:     %b %b", a == b, a === b);
    m["a"] = 1'bx; n["a"] = 0;
    $display("map:      %b %b", m == n, m === n);
    n["b"] = 1;
    $display("keys:     %b %b", m == n, m === n);
    x = '{0.0}; y = '{-0.0};
    $display("zeros:    %b", x == y);
  end
endmodule
