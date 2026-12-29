// Places that a string, a list or a map does not have, and the order of keys (6.16, 7.4.6, 7.8 to 7.10).
// Same in: none. Verilator 5.020 sorts negative keys behind the others and has no `x`.
`timescale 1ns/1ns
module top;
  string s = "abc";
  int q[$] = '{1, 2, 3}, d[], few[$:1];
  logic [3:0] l[$];
  int m[int], n[bit [3:0]];
  int k;
  initial begin
    $display("%0d %0d [%s] [%s]", s.getc(3), s.getc(-1), s.substr(1, 5), s.substr(2, 1));
    s.putc(3, "z"); s.putc(0, 8'd0); $display("%s", s);
    s.itoa(5); $display("%s %0d", s, "" == s);
    s = "12_3x"; $display("%0d %0d", s.atoi(), s.atobin());
    s = "zz"; $display("%0d", s.atohex());
    // Reading gives the first value of the type, and writing changes nothing.
    $display("%0d %0d %b", q[3], q[-1], l[0]);
    q[5] = 1; $display("%0d", q.size());
    q[3] = 4; $display("%0d", q.size());
    q.insert(9, 1); q.delete(9); $display("%0d", q.size());
    q.insert(4, 5); $display("%0d %0d", q.size(), q[$]);
    q = q[2:9]; $display("%p", q);
    q = q[1:0]; $display("%p %0d", q, q.pop_front());
    few = '{1, 2, 3}; few.push_front(0); $display("%p", few);
    d = new[2]; d[7] = 1; $display("%p", d);
    d = new[0]; $display("%0d", d.size());
    m = '{5: 1, -3: 2, 0: 3, default: 9};
    foreach (m[i]) $write("%0d:%0d ", i, m[i]); $display("");
    $display("%0d %0d %0d", m[77], m.num(), m.exists(77));
    k = 5; $display("%0d", m.next(k)); $display("%0d", k);
    $display("%0d %0d", m.last(k), k); $display("%0d %0d", m.prev(k), k);
    m.delete(); $display("%0d", m.first(k));
    n[15] = 1; n[3] = 2; n[4'bx] = 5; foreach (n[i]) $write("%0d ", i); $display("");
    l.push_back(4'bx1); $display("%b", l[0]);
    $finish;
  end
endmodule
