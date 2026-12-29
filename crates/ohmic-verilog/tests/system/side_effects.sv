// Arguments of a method that change the list which the method changes (7.10.2).
// Same in: verilator. Icarus Verilog 12 cannot insert into a queue here.
module top;
  int q[$], got, count[string];
  function automatic int take(); return q.pop_front(); endfunction
  function automatic int note(string name); count[name] = 1; return count.num(); endfunction
  function void show(string text);
    $write("%s:", text);
    foreach (q[i]) $write(" %0d", q[i]);
    $display;
  endfunction
  initial begin
    q = {1, 2, 3, 4};
    q.push_front(q.pop_back()); show("to the front");
    q.push_back(q.pop_front()); show("to the back");
    q.insert(1, q.pop_back());  show("between");
    q.push_back(take());        show("by a function");
    q.push_back(q.size());      show("the size");
    q.delete(take());           show("removed");
    q[0] = q.pop_back();        show("replaced");
    q[q.pop_front() - 4] = 8;   show("by an index");
    got = q[q.pop_front() - 8]; show("read");
    $display("%0d", got);
    count["a"] = 0;
    count["b"] = note("c");
    $display("%0d %0d", count.num(), count["b"]);
    $finish;
  end
endmodule
