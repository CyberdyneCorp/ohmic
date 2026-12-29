// Lists of structures, of lists and in maps, and lists as arguments (7.5 to 7.12).
// Same in: none. Verilator 5.020 stops with an internal error, and Icarus Verilog 12 has no such lists.
// The expected text was found by hand.
`timescale 1ns/1ns
module top;
  typedef struct { string name; int n; logic [3:0] bits; } item_t;
  typedef struct packed { logic [7:0] a; logic [7:0] b; } pair_t;
  item_t q[$], it;
  pair_t pq[$], p;
  real r[$];
  string sq[$], names[], t;
  int mat[][];
  int qq[$][$];
  int fixed[4];
  int total;
  logic [3:0] lq[$:2];
  int cnt[string];
  int byname[string][$];
  byte bq[$];
  bit [7:0] idx;
  int e[pair_t];
  function automatic int sum_of(int v[$]);
    int s = 0;
    foreach (v[i]) s += v[i];
    return s;
  endfunction
  function automatic void fill(ref int v[$], input int n);
    for (int i = 0; i < n; i++) v.push_back(i * i);
  endfunction
  int a1[$];
  initial begin
    it.name = "one"; it.n = 1; it.bits = 5; q.push_back(it);
    it.name = "two"; it.n = 2; q.push_back(it);
    it.name="zero"; it.n=0; it.bits=4'hx; q.push_front(it);
    foreach (q[i]) $display("%0d %s %0d %b", i, q[i].name, q[i].n, q[i].bits);
    q[1].n = 77; q[1].bits[0] = 0; q[1].name = {q[1].name, "!"};
    $display("%s %0d %b", q[1].name, q[1].n, q[1].bits);
    it = q.pop_back(); $display("%s %0d", it.name, q.size());
    p = '{a: 1, b: 2}; pq.push_back(p); p.a = 9; pq.push_back(p);
    $display("%0h %0h %0h", pq[0], pq[1], pq[1].a);
    pq[0].b = 8'hff; $display("%h", pq[0]);
    r.push_back(1.5); r.push_back(-2.25); r.push_back(3);
    $display("%0.2f %0.2f %0.2f", r[0], r[1], r.sum());
    r.sort(); $display("%0.2f %0.2f", r[0], r.pop_back());
    sq = '{"pear", "apple", "fig"}; sq.sort(); foreach (sq[i]) $write("%s ", sq[i]); $display("");
    names = new[2]; names[0] = "x"; $display("[%s][%s]", names[0], names[1]);
    mat = new[3]; foreach (mat[i]) mat[i] = new[i + 1];
    foreach (mat[i, j]) mat[i][j] = 10 * i + j;
    foreach (mat[i, j]) $write("%0d ", mat[i][j]); $display("");
    qq.push_back('{1, 2}); qq.push_back('{3}); qq[1].push_back(4); qq[0][1] = 9;
    foreach (qq[i, j]) $write("%0d ", qq[i][j]); $display(" %0d", qq[1].size());
    fixed = '{4, 1, 3, 2}; fixed.sort(); foreach (fixed[i]) $write("%0d ", fixed[i]); $display("");
    fixed.rsort(); $display("%0d %0d", fixed[0], fixed.sum());
    total = fixed.sum() with (item > 2 ? item : 0); $display("%0d", total);
    lq.push_back(1); lq.push_back(2); lq.push_back(3); $display("%0d", lq.size());
    cnt["a"]++; cnt["a"]++; cnt["b"] += 5; $display("%0d %0d %0d", cnt["a"], cnt["b"], cnt.num());
    byname["k"].push_back(3); byname["k"].push_back(4); $display("%0d %0d", byname["k"].size(), byname["k"][1]);
    bq = {8'd1, 8'd200}; $display("%0d", bq[1]);
    fill(a1, 5); $display("%0d %0d", a1.size(), sum_of(a1));
    if (3 inside {a1}) $display("in"); else $display("out");
    if (4 inside {a1}) $display("in"); else $display("out");
    e[p] = 3; $display("%0d %0d", e.exists(p), e[p]);
    $display("%p", a1);
    a1 = a1.find with (item % 2 == 0); $display("%0d", a1.size());
    a1 = '{3, 3, 1}; a1 = a1.unique(); $display("%0d", a1.size());
    a1 = '{5, 6, 7, 8}; a1 = a1[1:2]; $display("%0d %0d %0d", a1.size(), a1[0], a1[$]);
    a1 = {}; $display("%0d", a1.sum());
    $display("%0d", $size(fixed));
    t = "abc"; foreach (t[i]) $write("%c.", t[i]); $display("");
  end
endmodule
