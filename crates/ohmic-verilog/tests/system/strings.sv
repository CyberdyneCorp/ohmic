// Strings: operators, methods and formats (6.16, 21.3.3).
// Same in: verilator. Icarus Verilog 12 has only `len`, `substr` and the comparisons.
`timescale 1ns/1ns
module top;
  string s, t, names[3];
  int n;
  byte c;
  typedef enum {RED, GREEN} color_t;
  color_t col;
  string p = "init";
  function automatic string twice(string a);
    return {a, a};
  endfunction
  initial begin
    s = "hello";
    t = {s, " ", "world"};
    $display("%s|%s|%0d", s, t, t.len());
    $display("%s %s", s.toupper(), "ABC");
    $display("[%s] [%10s] [%-10s]", s.substr(1, 3), s, s);
    c = s.getc(1); $display("%c %0d", c, s[0]);
    s.putc(0, "J"); $display("%s", s);
    s[1] = "u"; $display("%s", s);
    if (s < t) $display("less"); else $display("not less");
    if (s == "Jullo") $display("equal");
    n = s.compare("Jullo"); $display("%0d", n);
    s = "123abc"; $display("%0d %0h", s.atoi(), s.atohex());
    s = "3.25"; $display("%0.3f", s.atoreal());
    s.itoa(-42); $display("%s", s);
    s.hextoa(255); $display("%s", s);
    s.bintoa(5); $display("%s", s);
    names[0] = "a"; names[1] = twice("bc"); names[2] = "";
    foreach (names[i]) $display("%0d:%s:%0d", i, names[i], names[i].len());
    s = $sformatf("%0d-%h-%s", 5, 8'hab, t); $display("%s", s);
    $sformat(s, "x%0d", 7); $display(s);
    s = {3{"ab"}}; $display("%s", s);
    col = GREEN; s = col.name(); $display("%s", s);
    case (s) "RED": $display("r"); "GREEN": $display("g"); default: $display("?"); endcase
    $display("%s", p);
    s = ""; $display("%0d %0d", s.len(), s == "");
    foreach (p[i]) $write("%0d ", p[i]); $display("");
    if (s != "a") $display("ne");
    $display("%0d", "abc" < "abd");
    #5 $finish;
    $finish;
  end
endmodule
