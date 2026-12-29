// Queues, dynamic and associative arrays with their methods (7.5 to 7.12).
// Same in: verilator. Icarus Verilog 12 does not read the module.
`timescale 1ns/1ns
module top;
  int q[$], d[], r[$];
  int m[string];
  string k;
  int im[int];
  initial begin
    q.push_back(3); q.push_back(1); q.push_front(7);
    $display("%0d %0d %0d %0d", q.size(), q[0], q[1], q[$]);
    q.insert(1, 9);
    foreach (q[i]) $write("%0d ", q[i]); $display("");
    void'(q.pop_front());
    $display("%0d", q.pop_back());
    q[0] = 5; $display("%0d %0d", q[0], q.size());
    q = {q, 10, 20, 30}; $display("%0d %0d", q.size(), q[q.size()-1]);
    q.delete(1); foreach (q[i]) $write("%0d ", q[i]); $display("");
    r = q[1:$]; foreach (r[i]) $write("%0d ", r[i]); $display("");
    d = new[4]; d[2] = 6; foreach (d[i]) $write("%0d ", d[i]); $display("");
    d = new[6](d); $display("%0d %0d", d.size(), d[2]);
    d = '{4, 2, 9}; d.sort(); foreach (d[i]) $write("%0d ", d[i]); $display("");
    d.rsort(); foreach (d[i]) $write("%0d ", d[i]); $display("");
    d.reverse(); foreach (d[i]) $write("%0d ", d[i]); $display("");
    $display("%0d %0d", d.sum(), d.product());
    r = d.find(x) with (x > 3); $display("%0d %0d", r.size(), r[0]);
    r = d.find_index with (item == 9); $display("%0d %0d", r.size(), r[0]);
    r = d.max(); $display("%0d", r[0]);
    $display("%0d", d.sum() with (item * 2));
    m["a"] = 1; m["zz"] = 26; m["b"] = 2;
    $display("%0d %0d %0d", m.num(), m["zz"], m.exists("q"));
    if (m.first(k)) do $display("%s=%0d", k, m[k]); while (m.next(k));
    foreach (m[j]) $display("%s -> %0d", j, m[j]);
    m.delete("a"); $display("%0d", m.size());
    im[3] = 1; im[5] = 2; im[0] = 3; foreach (im[j]) $write("%0d:%0d ", j, im[j]); $display("");
    im[5]++; im[7] += 4; $display("%0d %0d", im[5], im[7]);
    d.delete(); $display("%0d", d.size());
    q = {}; $display("%0d", q.size());
    $finish;
  end
endmodule
