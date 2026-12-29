//! What is wrong in SystemVerilog, or missing in the program, is an error with its place.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Library, Limits, Machine, Notice};
use ohmic_veriloga::{NoFiles, Options, Problem};

/// Builds the last module of a text and runs it to its end: what it writes with all warnings, or
/// the first error.
fn run(text: &str) -> Result<String, String> {
    let line = |problem: &Problem| {
        let line = problem.place.span.line_column(text).0;
        format!("{} {line}: {}", problem.code, problem.message)
    };
    let library = Library::parse_system("test.sv", text, &NoFiles, &Options::default())
        .map_err(|failure| line(failure.problems.last().unwrap()))?;
    let module = library.modules().last().unwrap().to_owned();
    let limits = Limits { bits: 1 << 22, parts: 100_000, work: 1_000_000 };
    let built = library.build(&module, &[], &NoFiles, limits, &CancelToken::default());
    let (design, warnings) = built.map_err(|problems| {
        let is_error = |p: &&Problem| p.severity == ohmic_base::Severity::Error;
        line(problems.iter().find(is_error).unwrap())
    })?;
    let mut out: String = warnings.iter().map(|warning| line(warning) + ";").collect();
    let mut machine = Machine::new(Arc::new(design));
    machine.start(&[]);
    for _ in 0..1000 {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(text) | Notice::Warning(text) | Notice::Failure(text) => {
                    out.push_str(&(text + ";"))
                }
                Notice::File(file) => out.push_str(&file.text),
                Notice::Finish => return Ok(out),
                Notice::Fault(message, _) => return Err(format!("fault: {message}")),
            }
        }
        let Some(tick) = machine.next() else { break };
        machine.run(tick, &[]);
        machine.commit();
    }
    machine.end();
    for notice in machine.take_notices() {
        if let Notice::Text(text) = notice {
            out.push_str(&(text + ";"));
        }
    }
    Ok(out)
}

/// Runs `items` in a module with some names. The items begin in line 5.
fn items(items: &str) -> Result<String, String> {
    run(&format!(
        "typedef enum logic [1:0] {{A, B, C}} letter_t;\n\
         typedef struct packed {{logic [3:0] a, b;}} pair_t;\n\
         module m;\nlogic l, clk; logic [7:0] v; int i; letter_t e; pair_t p; logic [7:0] u [4];\n\
         {items}\nendmodule"
    ))
}

/// Items of a module, and what is wrong with them.
const WRONG_ITEMS: &[(&str, &str)] = &[
    ("class c; endclass", "5: `class` is not supported"),
    ("int q [*];", "5: an associative array with keys of any type, `[*]` is not supported"),
    ("string s; initial s = 5;", "5: a string belongs here, and this is none"),
    ("string s; initial i = s + 1;", "5: a string cannot be a part of a calculation"),
    ("string s; initial i = s.size();", "5: a string has no method `size`"),
    ("string s; initial $display(\"%d\", s);", "5: `%d` cannot write a string, and `%s` can"),
    (
        "string s; always @(s) i = 1;",
        "5: an event of a string or of something whose size changes is not supported",
    ),
    ("int q [$]; initial q = 3;", "5: this is a single value, and a queue belongs here"),
    ("int q [$]; initial i = q;", "5: a queue cannot be a part of a calculation"),
    (
        "int q [$]; initial q[0] <= 1;",
        "5: an element of something whose size changes gets its value at once",
    ),
    ("int q [$]; initial i = q.exists(1);", "5: a queue has no method `exists`"),
    ("int q [$]; initial i = $;", "5: `$` is the last element in the index of a queue"),
    ("int q [$:-1];", "5: the greatest index of a queue is a number from 0 to 4194303"),
    ("int d []; initial d.push_back(1);", "5: a dynamic array has no method `push_back`"),
    ("int m [string]; initial m[1] = 1;", "5: a string belongs here, and this is none"),
    ("int m [real];", "5: an associative array whose keys are a real number is not supported"),
    ("int d []; initial d = new[-1];", "a list has 0 to 4194304 elements"),
    ("int q [$] = '{1, 2}; initial u = q;", "5: this is a queue, and an array belongs here"),
    (
        "int a [3], q [$] = '{1, 2}; initial a = q;",
        "an array of 3 elements gets a list with 2 elements",
    ),
    ("shortreal x;", "5: `shortreal` is not supported"),
    ("chandle x;", "5: `chandle` is not supported"),
    ("initial v = i++;", "5: `++` inside an expression is not supported"),
    (
        "initial assert property (@(posedge clk) l);",
        "5: an assertion about a property inside a procedure is not supported",
    ),
    ("event ev; initial ->> ev;", "5: `->>` is not supported"),
    (
        "event ev; initial wait (ev.triggered);",
        "5: the event `ev` as a value, or `triggered` of it is not supported",
    ),
    (
        "initial process::self().srandom(3);",
        "5: a member or method of what `process::self` returns is not supported",
    ),
    ("initial if (v matches 1) i = 1;", "5: `matches` is not supported"),
    ("initial if ((i = v) > 1) l = 1;", "5: an assignment inside an expression is not supported"),
    ("initial i = $sformatf(\"5\");", "5: a string cannot be a part of a calculation"),
    ("initial begin v = 1; break; end", "5: `break` belongs into a loop"),
    ("initial return;", "5: `return` belongs into a function or task"),
    (
        "function int f(); return; endfunction\n\
         initial i = f();",
        "5: this `return` needs the result of the function",
    ),
    (
        "function void f(); return 1; endfunction\n\
         initial f();",
        "5: a task, or a function without a result, returns no value",
    ),
    ("initial e = 2;", "5: an enumeration takes only its own names and values of its type"),
    ("initial e = v;", "5: an enumeration takes only its own names and values of its type"),
    (
        "initial begin e = A; e++; end",
        "5: an enumeration takes only its own names and values of its type",
    ),
    ("initial p.c = 1;", "5: a structure has no member `c`"),
    ("initial v.a = 1;", "5: only signals, their parts, and these in braces can be assigned to"),
    ("initial u = 0;", "5: this is a single value, and an array belongs here"),
    ("initial u = '{1, 2, 3};", "5: there are 4 parts, and this has values for 3"),
    ("initial u = '{1, 2, 3, 4, 5};", "5: there are 4 parts, and this has values for 5"),
    ("initial p = '{a: 1};", "5: the pattern has no value for `b`"),
    ("initial p = '{a: 1, b: 2, c: 3};", "5: the structure has no member `c`"),
    ("initial v = u;", "5: an array cannot be a part of a calculation"),
    (
        "initial i = 1; always_comb i = v;",
        "5: `i` belongs to an `always_comb`, and no other process can set it",
    ),
    (
        "always_comb v = 1; always_ff @(posedge clk) v <= 2;",
        "5: `v` belongs to an `always_comb`, and no other process can set it",
    ),
    (
        "always_ff @(posedge clk) begin v <= 1; #1 v <= 2; end",
        "5: nothing inside of `always_ff` can wait or start a process",
    ),
    ("always_ff v <= 1;", "5: `always_ff` begins with one list of events, as `@(posedge clk)`"),
    ("always_comb @(clk) v = 1;", "5: nothing inside of `always_comb` can wait or start a process"),
    (
        "assign v = 1; initial v = 2;",
        "5: `v` is driven by an assignment or a port, and a procedure cannot set it too",
    ),
    ("assign v = 1; assign v = 2;", "5: the variable `v` has a driver, and this is a second one"),
    (
        "logic [7:0] w = 3; assign w = 1;",
        "5: `w` is driven by an assignment or a port, and cannot have a first value too",
    ),
    ("const int c = 3; initial c = 4;", "5: `c` is constant"),
    ("import nothing::*;", "5: there is no package `nothing` before this"),
    ("initial v = nothing::x;", "5: there is no `nothing::x` here"),
    ("initial i = $bits(nothing);", "5: there is no `nothing` here"),
    ("initial begin int x; x = 5; static int y = 3; end", "5: `static` is a reserved word"),
    (
        "function automatic void swap(ref int a); a = 1; endfunction\n\
         initial swap(v);",
        "6: this is bits, but not of the type that belongs here",
    ),
    (
        "function automatic void swap(ref int a); a = 1; endfunction\n\
         initial swap(3);",
        "6: the argument `a` needs a variable",
    ),
    (
        "function void swap(ref int a); a = 1; endfunction\n\
         initial swap(i);",
        "5: a `ref` belongs to an `automatic` function or task",
    ),
    (
        "function int f(int a, int b = 2); return a + b; endfunction\n\
         initial $display(\"%0d\", f());",
        "6: `f` needs its argument `a`",
    ),
    (
        "function int f(int a, int b = 2); return a + b; endfunction\n\
         initial $display(\"%0d\", f(.c(4), .a(1)));",
        "6: `f` has no argument `c`",
    ),
    (
        "function int f(int a, output int b); b = 1; return a; endfunction\n\
         initial $display(\"%0d\", f(1, i));",
        "5: a function with `output`, `inout` or `ref` arguments inside an expression is not supported",
    ),
    (
        "function void f(); #1; endfunction\n\
         initial f();",
        "5: a function cannot have a delay",
    ),
    ("initial for (int k; k < 3; k++) i++;", "5: the variable `k` of this loop needs a value"),
    ("initial foreach (v[a, b]) i++;", "5: there are 2 names for 1 dimensions"),
    ("initial $display(\"%0d\", $size(l));", "5: this has 0 dimensions, and no number 1"),
    ("initial v = {<<{p, v}};", "5: this stream has 16 bits, and only 8 have a place"),
    ("initial i = real'(3.5) + e.foo();", "5: there is no function `foo` for this"),
    ("let x = 3;", "5: `let` is not supported"),
    ("export p::*;", "5: `export` is not supported"),
    ("typedef letter_t; initial v = 1;", "5: a `typedef` without its type is not supported"),
    ("union tagged {int a; int b;} t;", "5: `tagged` is not supported"),
    (
        "typedef union packed {logic [3:0] a; logic [7:0] b;} bad_t; bad_t z;",
        "5: all members of a packed union have the same number of bits",
    ),
    ("struct {real r; int k;} s;", "5: a real number in a structure is not supported"),
    ("struct packed {real r;} s;", "5: a packed structure cannot have a real number"),
    ("initial v = l inside {[1:$]};", "5: `$` is not supported"),
    ("modport x(input v);", "5: a `modport` belongs into an interface"),
    ("wire logic [3:0] n; initial n = 1;", "5: `n` is a net, and a procedure cannot assign to it"),
    ("wire int n;", "5: a net needs a type with four states, such as `logic` or `integer`"),
    ("automatic int n = 1;", "5: an `automatic` variable belongs into a block, function or task"),
    (
        "initial begin automatic int k = 1; fork #1 k = 2; join_none @(k) i++; end",
        "5: an event of an automatic variable that several processes have is not supported",
    ),
    (
        "initial begin automatic int k = 1; fork #1 k = 2; join_none k <= 3; end",
        "5: `<=` for an automatic variable that several processes have is not supported",
    ),
    (
        "initial begin automatic int k = 1; fork #1 k = 2; join_none $strobe(\"%0d\", k); end",
        "5: `$strobe` or `$monitor` of an automatic variable that several processes have is not supported",
    ),
    (
        "task automatic t(ref int x); fork #1 x = 1; join_none endtask initial t(i);",
        "5: `x` is a `ref`, and this process can live longer",
    ),
    (
        "function void f(); fork i = 1; join_any endfunction initial f();",
        "5: a function cannot have a `fork`",
    ),
    ("mailbox m = new; string s; initial s = m;", "5: a string belongs here, and this is none"),
    ("mailbox m = new; initial m = 3;", "5: a mailbox or `null` belongs here"),
    ("mailbox m = new; initial m.push(1);", "5: a mailbox has no method `push`"),
    ("mailbox m = new; initial i = m.put(1);", "5: `put` has no value, and is a statement"),
    ("mailbox m = new; initial i = m + 1;", "5: a mailbox cannot be a part of a calculation"),
    (
        "mailbox #(int) m = new; string s; initial m.get(s);",
        "5: this is a string, and bits belongs here",
    ),
    ("process own = new;", "5: `new` makes no process"),
    ("process own; initial own.srandom(3);", "5: `srandom` of a process is not supported"),
    ("initial i = null;", "5: `null` and `new` belong to a mailbox, a semaphore or a process"),
    ("initial if (i == null) i = 1;", "5: only an object can be compared with `null`"),
    ("program x; endprogram", "5: a `program` inside another part is not supported"),
    (
        "clocking cb @(posedge l); input v; output i; endclocking initial cb.i = 3;",
        "5: an output of a clocking block gets its value with `<=`",
    ),
    (
        "clocking cb @(posedge l); input v; output i; endclocking initial cb.v <= 3;",
        "5: `v` is no output of `cb`",
    ),
    (
        "clocking cb @(posedge l); output i; endclocking initial cb.i <= #3 3;",
        "5: an output of a clocking block waits for cycles, as in `<= ##2 x`",
    ),
    (
        "clocking cb @(posedge l); input posedge #1 v; endclocking",
        "5: an edge as the skew of a clocking block is not supported",
    ),
    (
        "clocking cb @(posedge l); output #1step i; endclocking",
        "5: `1step` is the skew of an input",
    ),
    (
        "clocking cb @(posedge l); input #i v; endclocking",
        "5: the skew of a clocking block is constant",
    ),
    (
        "initial ##1 i = 1;",
        "5: `##` counts the events of a `default clocking`, and there is none here",
    ),
    ("initial i <= ##1 1;", "5: `<= ##n` belongs to an output of a clocking block"),
    ("default clocking zz;", "5: `zz` is not a clocking block"),
    (
        "task automatic t(int n); if (n > 0) t(n - 1); endtask initial t(3);",
        "5: a task that calls itself is not supported",
    ),
    (
        "function automatic void f(int n, output int x); if (n > 0) f(n - 1, x); endfunction initial f(3, i);",
        "5: a function that calls itself, and is static or gives something back by its arguments is not supported",
    ),
    ("initial $exit;", "5: `$exit` ends a `program`, and this is none"),
    ("initial begin end : wrong", "5: this ends `wrong`, but what ends here has no name"),
    ("initial begin : right end : wrong", "5: this ends `wrong`, but what ends here is `right`"),
    ("covergroup g; endgroup", "5: `covergroup` is not supported"),
    (
        "assert property (l |-> i);",
        "5: this property has no clock, and there is no `default clocking` here",
    ),
    (
        "assert property (@(posedge l) l |-> @(negedge l) i);",
        "5: a second clock in a property is not supported",
    ),
    ("assert property (@(posedge l) l until i);", "5: `until` is not supported"),
    ("assert property (@(posedge l) strong(l));", "5: `strong` is not supported"),
    ("assert property (@(posedge l) l intersect i);", "5: `intersect` is not supported"),
    (
        "assert property (@(posedge l) l[*0:2]);",
        "5: a property whose sequence can be found without any event, such as `a[*0:2]` is not supported",
    ),
    (
        "assert property (@(posedge l) l ##[3:1] l);",
        "5: the end of this range is less than its start",
    ),
    (
        "assert property (@(posedge l) l[*1000][*1000]);",
        "5: a sequence can have at most 4096 events",
    ),
    (
        "assert property (@(posedge l) not (l |-> i));",
        "5: a property that is no plain sequence behind `not` is not supported",
    ),
    (
        "sequence a; int x; (l, x = 1); endsequence",
        "5: a variable in a sequence or property is not supported",
    ),
    ("sequence a; (l, i = 1); endsequence", "5: a statement in a sequence is not supported"),
    (
        "sequence a(x); x ##1 l; endsequence assert property (@(posedge l) a);",
        "5: the argument `x` is missing",
    ),
    (
        "sequence a; l; endsequence initial if (a.triggered) i = 1;",
        "5: the sequence `a` outside of an assertion is not supported",
    ),
    (
        "assert property (@(posedge l) l) #1 i = 1;",
        "5: the action of an assertion cannot have a delay",
    ),
    ("restrict property (@(posedge l) l);", "5: `restrict` is not supported"),
    ("cover sequence (@(posedge l) l);", "5: `cover sequence` is not supported"),
    ("initial if ($rose(l)) i = 1;", "5: `$rose` belongs into an assertion about a property"),
    ("assert property (@(posedge l) $past(l, 0));", "5: `$past` looks back by 1 to 4096 events"),
    ("initial i = 5'd3 'd4;", "5: expected `;`, found `'d4`"),
    ("enum logic [1:0] {D = 5} x;", "5: this value does not fit into the 2 bits"),
    (
        "enum bit [1:0] {D = 2'b1x} x;",
        "5: an enumeration of a type with two states has no `x` and no `z`",
    ),
    (
        "enum logic [1:0] {D = 2'b1x, E} x;",
        "5: `E` needs a value, as the one before has `x` or `z`",
    ),
    ("enum logic [1:0] {D[3] = 2} x;", "5: the enumeration has too few bits for the value of `D2`"),
    (
        "enum logic signed [1:0] {D = 1, E} x;",
        "5: the enumeration has too few bits for the value of `E`",
    ),
    (
        "enum logic [1:0] {D = 1, E = 1} x;",
        "5: `E` has the value of another name in this enumeration",
    ),
    ("int w [0];", "5: an array cannot have 0 elements"),
    ("initial u = '{0: 1, 0: 2, default: 0};", "5: the pattern has two values for element 0"),
    ("initial foreach (u[k]) k = 2;", "5: `k` is constant"),
    ("initial @(edge posedge clk) v = 1;", "5: one edge is enough"),
    (
        "task automatic show(const ref int a); a = 1; endtask\n\
         initial show(i);",
        "5: `a` is an input of its module, which only what is outside can set",
    ),
    (
        "function automatic int f(const ref int a); a = 1; return a; endfunction\n\
         initial i = f(i);",
        "5: `a` is constant",
    ),
];

/// Whole files, and what is wrong with them.
const WRONG_FILES: &[(&str, &str)] = &[
    ("program p; always #1; endprogram", "1: a `program` cannot have an `always`"),
    (
        "program p; int x; endprogram module top; p a(); initial $display(a.x); endmodule",
        "1: there is no `a.x` here",
    ),
    (
        "program p; wire x; assign x = 1; endprogram",
        "1: a continuous assignment in a `program` is not supported",
    ),
    (
        "`define S(x) `\"x`\"\nmodule m; initial $display(`S(a)); endmodule",
        "1: a text made from the arguments of a macro is not supported",
    ),
    ("module m; localparam int N; endmodule", "1: the parameter `N` needs a value here"),
    (
        "module m #(parameter int A [2] = '{1, 2}); endmodule",
        "1: a parameter with an unpacked array is not supported",
    ),
    ("module m; localparam int A [2] = '{1, 2}; initial A[0] = 2; endmodule", "1: `A` is constant"),
    (
        "interface i; logic a; modport s(input a); endinterface\n\
         module k(i.s b); assign b.a = 1; endmodule\n\
         module m; i x(); k y(x); endmodule",
        "2: `b.a` is an input of its module, which only what is outside can set",
    ),
    (
        "interface i; logic a, c; modport s(input a); endinterface\n\
         module k(i.s b); initial $display(b.c); endmodule\n\
         module m; i x(); k y(x); endmodule",
        "2: `modport s` does not have `c`",
    ),
    (
        "interface i; logic a; endinterface\n\
         module k(i.s b); endmodule\n\
         module m; i x(); k y(x); endmodule",
        "2: the interface `i` has no `modport s`",
    ),
    (
        "interface i; logic a; endinterface\n\
         module k(i b); endmodule\n\
         module m; logic x; k y(x); endmodule",
        "3: the port `b` needs an instance of the interface `i`",
    ),
    (
        "interface i; logic a; endinterface\n\
         module k(i b); endmodule\n\
         module m; k y(); endmodule",
        "2: the port `b` needs an instance of the interface `i`",
    ),
    (
        "interface i; logic a; endinterface\n\
         module m(i b); endmodule",
        "2: an interface as a port of a module that a netlist uses is not supported",
    ),
    (
        "module k(input logic a, b); endmodule\n\
         module m; logic a; k y(.*); endmodule",
        "2: `.*` finds no `b` here for the port of this name",
    ),
    (
        "module k #(parameter type T = int); initial $display(\"%0d\", $bits(T)); endmodule\n\
         module m; k #(.T(byte)) y(); k #(3) z(); endmodule",
        "1: `T` is not a number, but a type",
    ),
    (
        "module k #(parameter int N); initial $display(\"%0d\", N); endmodule\n\
         module m; k y(); endmodule",
        "1: the parameter `N` needs a value here",
    ),
    (
        "module k(output logic [3:0] q); assign q = 4'h5; endmodule\n\
         module m; logic [3:0] q; k a(q); k b(q); endmodule",
        "2: the variable `q` has a driver, and this is a second one",
    ),
    (
        "module k(input logic [3:0] d [2]); endmodule\n\
         module m; logic [3:0] q [3]; k a(q); endmodule",
        "2: this is an array, but not of the type that belongs here",
    ),
    (
        "package a; int x = 1; endpackage\n\
         package b; int x = 2; endpackage\n\
         module m; import a::*; import b::*; initial $display(\"%0d\", x); endmodule",
        "3: there is no `x` here",
    ),
    (
        "package a; localparam int x = 1; endpackage\n\
         module m; import a::y; endmodule",
        "2: the package `a` has no `y`",
    ),
    (
        "package a; localparam x = 1; endpackage\n\
         module m; import a::x; int x; endmodule",
        "2: `x` comes from an `import` already",
    ),
    (
        "package a;\nint x; always_comb x = 1; endpackage\n\
         module m; endmodule",
        "2: a package has only declarations, functions and tasks",
    ),
    (
        "interface i; function int f(); return 1; endfunction logic a; modport s(input a); endinterface\n\
         module k(i.s b); initial $display(\"%0d\", b.f()); endmodule\n\
         module m; i x(); k y(x); endmodule",
        "2: `modport s` does not have `f`",
    ),
    (
        "interface i; modport s(import task t()); endinterface\nmodule m; endmodule",
        "1: a function or task with its arguments in a `modport` is not supported",
    ),
    (
        "module m; module n; endmodule endmodule",
        "1: a `module` inside another part is not supported",
    ),
];

/// Items of a module, and what they write, with all warnings.
const ITEMS: &[(&str, &str)] = &[
    ("initial e = letter_t'(2);", ""),
    ("initial u[1] = p;", ""),
    (
        "always_comb if (l) v = i;",
        "VA101 5: `v` keeps its value on some way through this `always_comb`, so it is a latch;",
    ),
    (
        "always_comb case (e) A: v = 1; B: v = 2; endcase",
        "VA101 5: `v` keeps its value on some way through this `always_comb`, so it is a latch;",
    ),
    ("always_comb case (v[1:0]) 0: i = 1; 1: i = 2; 2: i = 3; 3: i = 4; endcase", ""),
    (
        "always_comb unique case (e) A: v = 1; B: v = 2; C: v = 3; endcase",
        "test.sv:5:20: no branch fits in this `unique case` of `m` at 0e0 s;",
    ),
    (
        "always_latch v = i;",
        "VA101 5: every variable of this `always_latch` always gets a value, so there is no latch;",
    ),
    ("always_latch if (l) v = i;", ""),
    ("assign v[3:0] = 1; assign v[7:4] = 2; initial #1 $display(\"%h\", v);", "21;"),
    (
        "initial begin unique if (1) v = 1; else if (1) v = 2; end",
        "test.sv:5:22: more than one branch fits in this `unique if` of `m` at 0e0 s;",
    ),
    (
        "initial begin v = 7; unique case (v) 1: i = 1; 2: i = 2; endcase end",
        "test.sv:5:29: no branch fits in this `unique case` of `m` at 0e0 s;",
    ),
    (
        "initial #3 priority if (v == 1) i = 1;",
        "test.sv:5:21: no branch fits in this `priority if` of `m` at 3e-9 s;",
    ),
    ("initial begin v = 7; unique0 case (v) 1: i = 1; 2: i = 2; endcase end", ""),
    (
        "initial begin v = 7; priority if (v == 1) i = 1; end",
        "test.sv:5:31: no branch fits in this `priority if` of `m` at 0e0 s;",
    ),
    (
        "initial begin v = 1; unique casez (v[1:0]) 2'b?1: i = 1; 2'b0?: i = 2; endcase end",
        "test.sv:5:29: more than one branch fits in this `unique case` of `m` at 0e0 s;",
    ),
    (
        "initial begin v = 2; unique case (1'b1) v[0]: i = 1; v[1]: i = 2; endcase $display(\"%0d\", i); end",
        "2;",
    ),
    (
        "initial begin v = 3; unique case (1'b1) v[0]: i = 1; v[1]: i = 2; endcase $display(\"%0d\", i); end",
        "1;test.sv:5:29: more than one branch fits in this `unique case` of `m` at 0e0 s;",
    ),
    (
        "initial begin int x = 5; $display(\"%0d\", x); end",
        "VA101 5: `x` gets this value once, before the simulation;5;",
    ),
    (
        "function int f(int a, int b = 2); return a + b; endfunction\n\
         initial $display(\"%0d %0d\", f(1), f(.b(4), .a(1)));",
        "3 5;",
    ),
    (
        "function int f(int a); return a; endfunction\n\
         initial f(1);",
        "VA101 6: the result of `f` is lost;",
    ),
    ("initial {<<{v}} = 16'h1;", ""),
    ("bit [3:0] n = 4'bxx01; initial $display(\"%b\", n);", "0001;"),
    ("always_comb begin v = 0; for (int k = 0; k < 4; k++) v[k] = i[k]; end", ""),
    ("always_comb begin for (int k = 0; k < 4; k++) if (l) v[k] = i[k]; end", ""),
    ("initial $display(\"%0d\", 4'(300), signed'(4'hf));", "-4-1;"),
    ("genvar g; for (g = 0; g < 2; g++) begin : x initial $display(\"%0d\", g); end", "0;1;"),
    (
        "if (1) begin : y int k = 4; end\n\
         initial $display(\"%0d\", y.k);",
        "4;",
    ),
    ("initial e = e.next;", ""),
    ("nettype real r_t; r_t x;", ""),
    ("`define LINE `__LINE__\ninitial $display(\"%0d %0d\", `__LINE__, `LINE);", "6 6;"),
    ("initial $display(\"%s\", `__FILE__);", "test.sv;"),
    ("`define LINE\n`undefineall\n`ifdef LINE\n nothing\n`endif", ""),
    ("initial e = e.next().next();", ""),
    ("enum logic [1:0] {D = -1, E = '0} x = D; initial $display(\"%0d\", x);", "3;"),
    ("enum logic [3:0] {D = 1, E = D + 4, F} x = F; initial $display(\"%0d\", x);", "6;"),
    ("int w [0:-1]; initial $display(\"%0d\", $size(w));", "2;"),
];

/// Whole files, and what they write.
const FILES: &[(&str, &str)] = &[
    (
        "module k(input logic a, input logic b = 1); initial #1 $display(\"%b\", b); endmodule\n\
         module m; logic a; k y(.*); endmodule",
        "1;",
    ),
    (
        "module k(input logic a, b); endmodule\n\
         module m; logic a; k y(.a, .b); endmodule",
        "",
    ),
    (
        "package a; localparam int x = 1; endpackage\n\
         module m; localparam int x = 5; import a::*; initial $display(\"%0d %0d\", x, a::x); endmodule",
        "5 1;",
    ),
];

/// Compares the error without its code.
#[track_caller]
fn fails(text: &str, result: Result<String, String>, wanted: &str) {
    match result {
        Ok(out) => panic!("{text}\nshould fail with `{wanted}`: {out}"),
        Err(message) => assert!(message.ends_with(wanted), "{text}\n{message}"),
    }
}

#[test]
fn what_is_wrong_or_missing_is_an_error() {
    WRONG_ITEMS.iter().for_each(|(text, wanted)| fails(text, items(text), wanted));
    WRONG_FILES.iter().for_each(|(text, wanted)| fails(text, run(text), wanted));
}

#[test]
fn what_is_right_works_and_what_is_doubtful_is_a_warning() {
    for (text, wanted) in ITEMS {
        assert_eq!(items(text).as_deref(), Ok(*wanted), "{text}");
    }
    for (text, wanted) in FILES {
        assert_eq!(run(text).as_deref(), Ok(*wanted), "{text}");
    }
}
