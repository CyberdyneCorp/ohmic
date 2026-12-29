//! What is wrong or missing is an error with its place, and what has no end stops.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Library, Limits, Machine, Notice};
use ohmic_veriloga::{IncludedFile, NoFiles, Options, SourceFiles};

/// Files that a test has.
#[derive(Debug)]
struct Files(&'static [(&'static str, &'static str)]);

impl SourceFiles for Files {
    fn read(&self, path: &str, _from: &str) -> Result<Option<IncludedFile>, String> {
        let found = self.0.iter().find(|(name, _)| *name == path);
        Ok(found.map(|(name, text)| IncludedFile { name: (*name).into(), text: (*text).into() }))
    }
}

/// Builds the first module of a text and runs it for a while: the texts that it writes, or the first
/// problem as `code line: message`.
fn run_with(text: &str, limits: Limits, files: &dyn SourceFiles) -> Result<String, String> {
    let line = |problem: &ohmic_veriloga::Problem| {
        let line = problem.place.span.line_column(text).0;
        format!("{} {line}: {}", problem.code, problem.message)
    };
    let library = Library::parse("test.v", text, files, &Options::default())
        .map_err(|failure| line(failure.problems.last().unwrap()))?;
    let module = library.modules().next().unwrap().to_owned();
    let (design, _) = library.build(&module, &[], files, limits, &CancelToken::default()).map_err(
        |problems| {
            let is_error = |p: &&ohmic_veriloga::Problem| p.severity == ohmic_base::Severity::Error;
            line(problems.iter().find(is_error).unwrap())
        },
    )?;
    let mut machine = Machine::new(Arc::new(design));
    machine.start(&[]);
    let mut out = String::new();
    for _ in 0..1000 {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(text) | Notice::Warning(text) | Notice::Failure(text) => {
                    out.push_str(&(text + ";"))
                }
                Notice::File(file) => out.push_str(&file.text),
                Notice::Finish => return Ok(out),
                Notice::Fault(message, place) => {
                    let line = place.span.line_column(text).0;
                    return Err(format!("fault {line}: {message}"));
                }
            }
        }
        let Some(tick) = machine.next() else { break };
        machine.run(tick, &[]);
        machine.commit();
    }
    Ok(out)
}

fn run(text: &str) -> Result<String, String> {
    run_with(text, Limits { bits: 1 << 22, parts: 100_000, work: 1_000_000 }, &NoFiles)
}

/// Runs `items` in a module with some signals. The items begin in line 3.
fn items(items: &str) -> Result<String, String> {
    run(&format!(
        "module m;\nreg r; reg [7:0] v; wire w; wire [7:0] u; integer i;\n{items}\nendmodule"
    ))
}

#[track_caller]
fn fails(result: Result<String, String>, code: &str, part: &str) {
    match result {
        Ok(out) => panic!("this should fail with `{part}`: {out}"),
        Err(message) => assert!(message.starts_with(code) && message.contains(part), "{message}"),
    }
}

#[test]
fn what_is_missing_is_named() {
    for (text, name) in [
        ("initial fork r = 1; join_any", "`join_any`"),
        ("trireg #(1, 2, 3) t;", "a charge is lost"),
        ("tranif1 #2 (w, u[0], r);", "the delay of a switch in both directions"),
        ("wire #2 d; tran (d, w);", "a delay of a net that is"),
        ("initial i = $fread(v, 3);", "`$fread`"),
        ("initial -> e[1];", "an array of events"),
        ("event e [0:3];", "an array of events"),
        ("initial i = $fopen(\"x\", \"a\");", "the mode `a`"),
        ("initial i = $fopen(v, \"r\");", "name is not constant"),
    ] {
        fails(items(text), "VA007 3", name);
    }
    fails(run("config c; endconfig"), "VA007 1", "`config`");
}

#[test]
fn mistakes_have_a_place_and_a_reason() {
    for (text, code, part) in [
        ("initial q = 1;", "VA008", "no `q`"),
        ("wire (strong0, pull1) a, b = 1;", "VA006", "`a` has a strength"),
        (
            "initial case (r) default: r = 1; 1: r = 0; default r = 0; endcase",
            "VA006",
            "one `default`",
        ),
        ("if (1) case (1) default: wire a; default: wire b; endcase", "VA006", "one `default`"),
        ("initial w = 1;", "VA010", "a net"),
        ("assign r = 1;", "VA010", "a variable"),
        ("reg r;", "VA009", "twice"),
        ("reg \\b.q ; if (1) begin : b reg q; end initial b.q = 1;", "VA008", "no `b.q`"),
        ("initial r = 1", "VA006", "expected `;`"),
        ("initial r = ;", "VA006", "an expression"),
        ("wire begin;", "VA006", "reserved"),
        ("foo f(r);", "VA008", "no module `foo`"),
        ("initial foo(r);", "VA008", "no function or task"),
        // The search for these once went around in a circle.
        ("initial begin : b reg q; b.q; end", "VA008", "no function or task `b.q`"),
        ("initial begin : b reg q; disable b.q; end", "VA008", "no block or task `b.q`"),
        ("reg [r:0] x;", "VA015", "constant"),
        ("reg [70000:0] x;", "VA005", "65536"),
        ("initial v[1:3] = 0;", "VA015", "wrong way"),
        ("initial r[0] = 1;", "VA010", "fewer brackets"),
        ("reg [3:0] m [0:3]; initial v = m;", "VA010", "array"),
        ("initial v = {3, r};", "VA011", "needs a width"),
        ("initial v = {0{r}};", "VA015", "repeated"),
        ("initial v = 4'b12;", "VA001", "digits"),
        ("initial $display(\"%d\");", "VA012", "no argument"),
        ("initial $display(\"%\", r);", "VA012", "format"),
        ("function f(input a); f = b; endfunction initial r = f(1);", "VA008", "no `b`"),
        ("function f(input a); f = a; endfunction initial r = f(1, 2);", "VA012", "takes 1"),
        (
            "function f(input a); begin #1 f = a; end endfunction initial r = f(1);",
            "VA013",
            "delay",
        ),
        ("and (w);", "VA012", "connections"),
        ("assign u[9] = 1;", "VA015", "inside"),
        ("initial r = 1.5 & 2;", "VA011", "real numbers"),
        ("wire [1.5 * i:0] q;", "VA015", "constant"),
        ("real x; initial v = {x, r};", "VA011", "a real number"),
        ("real x; initial r = x[3];", "VA010", "fewer brackets"),
        ("real x; always @(posedge x) r = 1;", "VA011", "no edges"),
        ("initial r = $sqrt(1, 2);", "VA012", "takes 1"),
        ("task t(output integer a); a = 1; endtask real x; initial t(x);", "VA007", "a result of"),
        ("sub s(r); endmodule module sub(input x); real x;", "VA010", "`$itor`"),
        ("initial #(-1) r = 1;", "VA015", "negative"),
        ("generate for (g = 0; g < 2; g = g + 1) wire x; endgenerate", "VA008", "no `g`"),
        ("sub s(.a(r), .a(r)); endmodule module sub(input a);", "VA012", "twice"),
        ("sub s(.b(r)); endmodule module sub(input a);", "VA012", "no port"),
        ("sub s(r, r); endmodule module sub(input a);", "VA012", "1 ports"),
        ("sub #(.B(1)) s(r); endmodule module sub(input a);", "VA008", "no parameter"),
        ("sub s(r); endmodule module sub(output a); assign a = 0;", "VA010", "a variable"),
        ("sub s(v); endmodule module sub(inout a);", "VA010", "inout"),
        ("sub s(w); endmodule module sub(a);", "VA006", "no direction"),
    ] {
        fails(items(text), code, part);
    }
    fails(run("module m; endmodule module m; endmodule"), "VA009", "twice");
    fails(run("`timescale 1ns/1us\nmodule m; endmodule"), "VA002 1", "1ns/1ps");
    fails(run("module m; assign x[1] = 1; endmodule"), "VA008", "no `x`");
    fails(
        run("`default_nettype none\nmodule m; wire a; not (b, a); endmodule"),
        "VA008 2",
        "no `b`",
    );
    fails(run("module m;"), "VA006", "end of the file");
}

#[test]
fn mistakes_with_processes_files_and_holds() {
    for (text, code, part) in [
        ("initial disable a;", "VA008", "no block or task `a`"),
        ("initial force v[i] = 1;", "VA015", "must be constant"),
        ("initial assign w = 1;", "VA010", "a net"),
        (
            "function f(input a); force r = a; endfunction initial r = f(1);",
            "VA013",
            "holds a value",
        ),
        (
            "function f(input a); fork f = a; join endfunction initial r = f(1);",
            "VA013",
            "a `fork`",
        ),
        ("initial r = @* 1;", "VA013", "in front of a statement"),
        ("initial r = repeat (2) #1 1;", "VA006", "`@`"),
        ("initial i = $random(v);", "VA012", "32 bits"),
        ("initial i = $dist_normal(i, 1);", "VA012", "number of arguments"),
        ("initial i = $sscanf(v, \"%d\");", "VA012", "no variable"),
        ("initial i = $sscanf(v, \"a\", i);", "VA012", "more variables"),
        ("initial $fdisplay;", "VA012", "number of a file"),
        ("initial $writememh(\"x\", v);", "VA012", "range of addresses"),
        ("initial $timeformat(1, 2, \"\", 3);", "VA015", "-15 to 0"),
    ] {
        fails(items(text), code, part);
    }
}

#[test]
fn mistakes_with_other_scopes_and_arrays() {
    for (text, code, part) in [
        ("genvar g; for (g = 0; g >= 0; g = g) wire x;", "VA009", "twice"),
        ("initial r = top.x;", "VA008", "no `top.x`"),
        ("initial r = m.y;", "VA008", "no `m.y`"),
        ("initial r = m[1].r;", "VA008", "no `m[1].r`"),
        ("initial r = m[1 + ].r;", "VA008", "here"),
        ("reg a.b;", "VA006", "cannot be declared"),
        ("initial m.t;", "VA008", "no function or task"),
        ("initial begin : a disable m.b; end", "VA008", "no block or task"),
        ("n x[1:0](v, w);", "VA010", "as many as one of them"),
        ("nand x[2:0](v, r, r);", "VA010", "as many as one of them"),
        ("n x[1:0](r, w); n x[0:0](r, w);", "VA009", "twice"),
        ("n x(r, w); assign x.o = 1; assign x.c = 1;", "VA010", "input"),
        ("nmos (strong0, strong1) (w, r, r);", "VA006", "none itself"),
        ("nmos (w, r);", "VA012", "number of connections"),
        ("tranif0 (w, w);", "VA012", "number of connections"),
        ("cmos (w, r, v, r);", "VA012", "single bits"),
        ("nmos (v, r, r);", "VA010", "variable"),
        ("tran (r, w);", "VA010", "fixed bit of a net"),
        ("trireg (huge) t;", "VA006", "expected"),
        ("initial $display(\"%v\", v);", "VA012", "`%v` shows a bit"),
        ("uwire a; assign a = 1; assign a = r;", "VA010", "one driver"),
    ] {
        let text = format!(
            "module m;\nreg r; reg [7:0] v; wire w;\n{text}\nendmodule\n\
             module n(input c, output o); endmodule"
        );
        fails(run(&text), code, part);
    }
}

#[test]
fn mistakes_with_ports_that_are_expressions() {
    let with = |head: &str, ends: &str| {
        run(&format!(
            "module m; wire [2:0] w; n x({ends}); endmodule\nmodule n({head}); input a; input [1:0] b; endmodule"
        ))
    };
    assert_eq!(with(".p({a, b})", "w"), Ok(String::new()));
    for (head, ends, code, part) in [
        (".p({a, b})", "w[1:0]", "VA010", "the port has 3 bits, and what is connected to it has 2"),
        ("{a, b}", ".p(w)", "VA012", "no port `p`"),
        (".p(a), .q(b)", ".a(w[0])", "VA012", "no port `a`"),
        (".p(a), .q(a), b", "w", "VA007", "a signal in two ports"),
        (".p(a), b[0]", "w", "VA007", "a part of a signal"),
        (".p(a)", "w[0]", "VA006", "`b` has a direction"),
        ("{a, b", "w", "VA006", "expected `}`"),
        ("{a, b}, ,", "w, w, w, w", "VA012", "has 3 ports"),
    ] {
        fails(with(head, ends), code, part);
    }
}

#[test]
fn mistakes_in_specify_blocks() {
    for (text, code, part) in [
        ("(a => y) = (1, 2, 3, 4);", "VA006", "1, 2, 3, 6 or 12"),
        ("(a, b => y) = 1;", "VA006", "one input with one output"),
        ("(b => y) = 1;", "VA010", "bit by bit"),
        ("(a => b) = 1;", "VA010", "ends at an `output`"),
        ("(a => c) = 1;", "VA010", "`c` is not a digital port"),
        ("(a == y) = 1;", "VA006", "`=>` or `*>`"),
        ("(posedge a => (y & a)) = 1;", "VA006", "and an expression"),
        ("(a => y) = r;", "VA015", "must be constant"),
        ("if (a (a => y) = 1;", "VA006", "expected `)`"),
        ("$setup(a, y, 1)", "VA006", "expected `;`"),
        ("initial y = 1;", "VA006", "a path or a check"),
    ] {
        let text = format!(
            "module m(input a, input [1:0] b, output y); reg r; specify\n{text} endspecify endmodule"
        );
        fails(run(&text), code, part);
    }
}

#[test]
fn rows_of_a_primitive_that_contradict_each_other_give_a_warning() {
    let warnings = |rows: &str| -> Vec<String> {
        let text = format!(
            "module m; endmodule primitive p(q, d, c); output q; reg q; input d, c; table\n{rows}\n\
             endtable endprimitive"
        );
        let library = Library::parse("test.v", &text, &NoFiles, &Options::default()).unwrap();
        library.warnings.iter().map(|warning| warning.message.clone()).collect()
    };
    // A row without an edge wins over one with it, and rows may say the same twice.
    assert!(
        warnings("0 r : ? : 0; 1 r : ? : 1; ? 0 : ? : -; 1 0 : 1 : 1; * ? : ? : -;").is_empty()
    );
    let found = warnings("0 r : ? : 0; 1 r : ? : 1; ? (01) : 0 : 1; ? 0 : ? : -; 1 ? : ? : 1;");
    assert_eq!(
        found,
        [
            "row 3 of the table of `p` gives another output than row 1 for the same inputs",
            "row 5 of the table of `p` gives another output than row 4 for the same inputs"
        ]
    );
}

#[test]
fn mistakes_in_primitives() {
    let sequential = "output q; reg q; input d, c; table";
    for (body, part) in [
        ("output q; input d, c; endprimitive", "expected `table`"),
        ("input q, d, c; table endtable", "an output as its first port"),
        ("output q; input d; table endtable", "one output"),
        ("output [1:0] q; input d, c; table endtable", "one bit each"),
        ("output q; input d, c; reg x; table endtable", "only its ports"),
        ("output q; input d, c; initial q = 0; table endtable", "a `reg` has one"),
        ("output q; input d, c; table 0 1 : 0 : 1; endtable", "inputs : output"),
        ("output q; input d, c; table 0 : 1; endtable", "has 1 inputs"),
        ("output q; input d, c; table 0 r : 1; endtable", "none without a state"),
        ("output q; input d, c; table 0 0 : -; endtable", "`-` is no output"),
        ("output q; input d, c; table 0 0 : 1 endtable", "expected `;`"),
        (&format!("{sequential} 0 0 : 1; endtable"), "inputs : state : next"),
        (&format!("{sequential} r f : ? : 1; endtable"), "one edge"),
        (&format!("{sequential} 0 z : ? : 1; endtable"), "no level or edge"),
        (&format!("{sequential} 0 1 : r : 1; endtable"), "no state"),
    ] {
        let text = format!("module m; endmodule primitive p(q, d, c); {body} endprimitive");
        fails(run(&text), "VA006 1", part);
    }
    let table = "primitive p(output q, input a); table 0 : 1; 1 : 0; endtable endprimitive";
    for (items, code, part) in [
        ("p (a);", "VA012", "2 ports"),
        ("p (.q(a), .a(b));", "VA012", "2 ports"),
        ("p #(1, 2, 3) (a, b);", "VA012", "one or two delays"),
        ("p (v, b);", "VA012", "a single bit"),
        ("n (a, b);", "VA006", "needs a name"),
        ("n (weak0, weak1) x(a, b);", "VA006", "no strength"),
    ] {
        let module = format!("module m; wire a, b; wire [1:0] v; {items} endmodule");
        fails(run(&format!("{module} module n(input a, b); endmodule {table}")), code, part);
    }
}

#[test]
fn models_without_an_end_are_stopped() {
    for text in [
        "always r = 1;",
        "initial forever v = v + 1;",
        "initial begin r = 0; #1 r = 1; while (r) i = 1; end",
        "initial begin #1 r = 0; end always @(r) r <= #0 !r;",
        "reg a = 0, b = 0; always @(a) b = #0 ~a; always @(b) a = #0 b; initial #1 a = 1;",
        "always #0 r = 1;",
        "initial begin v = 0; assign v = v + 1; end",
        "initial begin v = 0; #1 force v = v + 1; end",
        "function f(input a); while (1) f = a; endfunction initial r = f(1);",
    ] {
        let text = format!("module m;\nreg r; reg [7:0] v; wire w; integer i;\n{text}\nendmodule");
        let limits = Limits { work: 100_000, ..Limits::default() };
        fails(run_with(&text, limits, &NoFiles), "fault", "does not come to rest");
    }
    let endless = "function automatic f(input a); f = f(a); endfunction initial r = f(1);";
    fails(items(endless), "fault 3", "too often");
    fails(items("initial forever $display(\"%h\", 4000'b0);"), "fault 3", "text");
    let constant = "function f(input a); while (1) f = a; endfunction localparam P = f(1);";
    fails(items(constant), "VA005 3", "rest");
    // Those that wait for a signal are work as well, though they do nothing.
    let many = "genvar g; for (g = 0; g < 1000; g = g + 1) always @(r) ; \
                initial begin r = 0; repeat (2000) r = ~r; end";
    fails(items(many), "fault 3", "does not come to rest");
}

#[test]
fn what_waits_for_a_later_time_is_bounded() {
    let text = "reg [65535:0] q; initial repeat (2000) q <= #1000 0;";
    fails(items(text), "fault 3", "wait at the same time");
    let text = "reg [65535:0] q; initial repeat (2000) q <= 0;";
    fails(items(text), "fault 3", "wait at the same time");
    // What has happened waits no longer.
    let text = "reg [65535:0] q; initial repeat (500) begin repeat (10) q <= #1 0; #2; end";
    assert_eq!(items(text), Ok(String::new()));
}

#[test]
fn constants_beside_a_large_memory_take_no_time() {
    let start = std::time::Instant::now();
    let text = "reg [31:0] m [0:4194303]; genvar g; function integer f(input integer a); f = a; endfunction\n\
                for (g = 0; g < 1000; g = g + 1) begin localparam P = f(g); end";
    let text = format!("module m;\n{text}\nendmodule");
    assert_eq!(run_with(&text, Limits::default(), &NoFiles), Ok(String::new()));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn modules_that_are_too_large_are_refused() {
    for (text, part) in [
        ("reg [1023:0] m [0:1048575];", "bits"),
        ("reg [7:0] m [0:2147483647][0:2147483647];", "bits"),
        ("genvar g; for (g = 0; g < 1000000; g = g + 1) not (w, r);", "beyond"),
        ("m x[0:2000000](r);", "beyond"),
        ("bufif1 g[2147483647:0](w, r, r);", "beyond"),
        ("task t; t; endtask initial t;", "deep"),
        ("m x();", "deep"),
        ("initial v = {40000{2'b1}};", "65536"),
        ("wire [9999:0] a = 10000'd3 * 10000'd4;", "4096"),
    ] {
        fails(items(text), "VA005", part);
    }
    let long = "n".repeat(64_000);
    let names = format!("genvar g; for (g = 0; g < 3000; g = g + 1) begin : {long} reg a; end");
    fails(items(&names), "VA005 3", "beyond");
    let wide = "genvar g; for (g = 0; g < 2000; g = g + 1) assign w = ^{65536{1'b1}};";
    fails(items(wide), "VA005 3", "beyond");
    // Functions that call each other lie deeper than any of them alone.
    let chain = |count: usize| {
        let functions = (1..=count).map(|at| {
            let (sum, below) = (" + a".repeat(200), at - 1);
            format!("function f{at}(input a); f{at} = f{below}(a){sum}; endfunction\n")
        });
        let functions: String = functions.collect();
        format!("function f0(input a); f0 = a; endfunction\n{functions}initial r = f{count}(1);")
    };
    assert_eq!(items(&chain(3)), Ok(String::new()));
    fails(items(&chain(20)), "VA005", "too deep in each other");
    // Two copies of a task in each make a million.
    let mut text = "task t0; r = 1; endtask\n".to_owned();
    for level in 1..30 {
        let below = level - 1;
        text += &format!("task t{level}; begin t{below}; t{below}; end endtask\n");
    }
    fails(items(&(text + "initial t29;")), "VA005", "beyond");
    let sum = |count: usize| format!("initial v = r{};", " + r".repeat(count));
    assert_eq!(items(&sum(390)), Ok(String::new()));
    fails(items(&sum(1000)), "VA005 3", "in a row");
    let deep = |count: usize| format!("initial v = {}r{};", "(".repeat(count), ")".repeat(count));
    assert_eq!(items(&deep(40)), Ok(String::new()));
    fails(items(&deep(100_000)), "VA005 3", "nested");
    fails(items(&format!("initial {} r = 1;", "if (r) ".repeat(100_000))), "VA005 3", "nested");
    fails(items(&format!("initial r = {} r;", "~".repeat(100_000))), "VA005 3", "nested");
}

#[test]
fn work_can_be_cancelled() {
    let token = CancelToken::default();
    let text = "module m; reg r; always r = 1; endmodule";
    let library = Library::parse("test.v", text, &NoFiles, &Options::default()).unwrap();
    let build = |token: &CancelToken, text: &str| {
        let library = Library::parse("test.v", text, &NoFiles, &Options::default()).unwrap();
        library.build("m", &[], &NoFiles, Limits::default(), token).map_err(|p| p[0].clone())
    };
    let (design, _) =
        library.build("m", &[], &NoFiles, Limits::default(), &token).unwrap_or_else(|_| panic!());
    let mut machine = Machine::new(Arc::new(design));
    machine.heed(&token);
    token.cancel();
    machine.start(&[]);
    let notices = machine.take_notices();
    assert!(
        matches!(&notices[..], [Notice::Fault(message, _)] if message.contains("was stopped")),
        "{notices:?}"
    );
    let large = "module m; genvar g; for (g = 0; g < 100000; g = g + 1) wire x; endmodule";
    assert!(build(&token, large).unwrap_err().message.contains("stopped"));
}

#[test]
fn a_memory_is_read_from_a_file() {
    let files = Files(&[
        ("rom.hex", "0a 0b // two\n@4 ff x1"),
        ("bits.txt", "1010_1010 @3 11"),
        ("bad.hex", "0a hello"),
    ]);
    let limits = Limits::default();
    let text = |file: &str, more: &str, task: &str| {
        format!(
            "module m; reg [7:0] rom [0:7]; initial begin {task}(\"{file}\", rom{more}); \
             $display(\"%h%h%h%h%h%h\", rom[0], rom[1], rom[2], rom[3], rom[4], rom[5]); end endmodule"
        )
    };
    let read = |file, more, task| run_with(&text(file, more, task), limits, &files);
    assert_eq!(read("rom.hex", "", "$readmemh"), Ok("0a0bxxxxffx1;".into()));
    assert_eq!(read("bits.txt", "", "$readmemb"), Ok("aaxxxx03xxxx;".into()));
    assert_eq!(read("bits.txt", ", 2, 5", "$readmemb"), Ok("xxxxaa03xxxx;".into()));
    // The second address can be the lower one.
    assert_eq!(read("rom.hex", ", 5, 0", "$readmemh"), Ok("xxxxxxx1ff0a;".into()));
    fails(read("bad.hex", "", "$readmemh"), "VA003", "`hello` is not a number");
    fails(read("none.hex", "", "$readmemh"), "VA003", "no file");
    fails(read("rom.hex", ", 0, 3", "$readmemh"), "VA003", "address 4");
}

#[test]
fn wide_words_of_a_file_count() {
    let files = Files(&[("wide.hex", "0 1 2 3 4 5 6 7 8 9 a b c d e f")]);
    let limits = Limits { parts: 10_000, ..Limits::default() };
    let load = |count: usize| {
        let load = "$readmemh(\"wide.hex\", m); ".repeat(count);
        let text =
            format!("module m;\nreg [65535:0] m [0:15];\ninitial begin {load} end\nendmodule");
        run_with(&text, limits, &files)
    };
    assert_eq!(load(2), Ok(String::new()));
    fails(load(5), "VA005 3", "beyond");
}

#[test]
fn directives_and_included_files_work_as_in_verilog_a() {
    let files = Files(&[("sub.v", "module sub(output y); assign y = `LEVEL; endmodule")]);
    let text = "`define LEVEL 1'b1\n`define W 8\nmodule m; wire y; sub s(y); reg [7:0] v = `W'd5;\n\
        `ifdef __OHMIC__\ninitial #1 $display(\"%b %d\", y, v);\n`endif\nendmodule\n`include \"sub.v\"\n";
    assert_eq!(run_with(text, Limits::default(), &files), Ok("1   5;".into()));
}

/// Items for a module with a few nets that have real numbers. They begin in line 3.
fn numbers(items: &str) -> Result<String, String> {
    run(&format!(
        "`timescale 1ns/1ps\nmodule m; wreal a; wreal [1:0] two; wreal list [0:2]; wire w; reg r; real x;\n\
         {items}\nendmodule"
    ))
}

#[test]
fn wrong_nets_with_real_numbers_are_named() {
    for (text, code, part) in [
        ("assign a = 1.0; assign a = 2.0;", "VA010 3", "one driver"),
        ("assign #(1, 2) a = x;", "VA011 3", "one delay"),
        ("assign (weak0, weak1) a = x;", "VA011 3", "strength"),
        ("wreal signed s;", "VA006 3", "have a sign"),
        ("initial a = 1.0;", "VA010 3", "a net"),
        ("assign w = a[3];", "VA010 3", "fewer brackets"),
        ("assign two = 1.0;", "VA010 3", "an index"),
        ("assign two[2] = 1.0;", "VA015 3", "inside"),
        ("always @(posedge a) r = 1;", "VA011 3", "no edges"),
        ("initial r = a == `wrealZState;", "VA011 3", "nothing is equal"),
        ("and (a, r, r);", "VA012 3", "single bits"),
        ("sub s(a); endmodule module sub(input [3:0] v);", "VA010 3", "has 4 real numbers"),
        ("sub s(r); endmodule module sub(input wreal v);", "VA010 3", "`$itor`"),
        ("sub s(w); endmodule module sub(inout wreal v); assign v = 1.0;", "", ""),
        ("sub s(two); endmodule module sub(input wreal v);", "VA010 3", "this has 2"),
        ("sub s(a); endmodule module sub(input wreal [1:0] v);", "VA010 3", "has 2 real numbers"),
        ("initial r = $port_connected(q);", "VA010 3", "a port of this module"),
        ("initial r = $port_connected(1);", "VA010 3", "the name of a port"),
        ("always @(initial_step) r = 1;", "VA010 3", "analog blocks"),
        ("nettype real power with sum; power p;", "VA007 3", "own function"),
        ("interconnect i;", "VA007 3", "`interconnect`"),
    ] {
        let result = numbers(text);
        match code {
            "" => assert!(result.is_ok(), "{text}: {result:?}"),
            _ => fails(result, code, part),
        }
    }
    let far =
        "assign a = r ? 1.0 : `wrealZState; assign a = 2.0; initial begin r = 0; #1 r = 1; end";
    fails(numbers(far), "fault 3", "two drivers");
}

#[test]
fn nets_with_real_numbers_follow_the_manual() {
    // Without a driver it is 0, and `wire` becomes a number at a port that has one.
    let wire = "half h(x, w); half k(w, a); initial begin x = 3; #1 $display(\"%g %g %g\", w, a, list[1]); end\n\
        endmodule module half(input wreal i, output wreal o); assign o = i / 2;";
    assert_eq!(numbers(wire), Ok("1.5 0.75 0;".into()));
    // The leftmost number of a range is the first one in a list of ports.
    let vector = "assign two[1] = 1.5; assign two[0] = x; diff d(two, a); initial begin x = 1; #1 $display(\"%g\", a); end\n\
        endmodule module diff(input wreal [0:1] i, output wreal o); assign o = i[0] - i[1];";
    assert_eq!(numbers(vector), Ok("0.5;".into()));
    // Drivers take turns, and what is no number stays none in calculations.
    let turns = "assign a = r ? 1.0 : `wrealZState; assign a = r === 1'b0 ? 2.0 : `wrealZState;\n\
        always @(a) $display(\"%0t %g %b %b %g\", $realtime, a, a === `wrealZState, a !== 2.0, a + 1);\n\
        initial begin #1 r = 0; #1 r = 1; #1 r = 1'bx; end";
    let expected = "0 z 1 1 x;1000 2 0 0 3;2000 1 0 1 2;3000 z 1 1 x;";
    assert_eq!(numbers(turns), Ok(expected.into()));
    let unknown =
        "assign a = `wrealXState; initial #1 $display(\"%f %b %b %b\", a, a === a, a == a, a < 1);";
    assert_eq!(numbers(unknown), Ok("x 1 0 0;".into()));
    // By order or by name, and also for ports that have levels.
    let connected = "sub s(r, ); sub t(.q(r)); endmodule module sub(input p, input q);\n\
        initial $display(\"%b%b\", $port_connected(p), $port_connected(q));";
    assert_eq!(numbers(connected), Ok("10;01;".into()));
    let nettype = "nettype real volt; volt v; assign v = 2.5; initial #1 $display(\"%g\", v);";
    assert_eq!(numbers(nettype), Ok("2.5;".into()));
    // An event sees its expression change from what it is with 0. Icarus Verilog agrees from 1 ns on.
    let events = "assign a = x; always @(1 - a) $display(\"%0t %g\", $time, a);\n\
        always @(a > 0.5) $display(\"%0t any\", $time); always @(negedge (x > 0.5)) $display(\"%0t down\", $time);\n\
        initial begin #1 x = 1; #1 x = 0; #1 x = 0.2; end";
    let expected = ["1000 1", "1000 any", "2000 0", "2000 any", "2000 down", "3000 0.2"];
    let found = numbers(events).unwrap();
    let mut found: Vec<&str> = found.split_terminator(';').collect();
    found.sort_unstable();
    assert_eq!(found, expected);
}

#[test]
fn many_drivers_that_take_turns_are_fast() {
    // Each driver concerns one number of the array. Looking at all of them each time takes minutes.
    let text = "wreal [0:399] all; reg c; genvar g; integer i;\n\
        generate for (g = 0; g < 400; g = g + 1) begin\n\
        assign all[g] = c ? g : `wrealZState; assign all[g] = `wrealZState; end endgenerate\n\
        initial begin c = 0; for (i = 0; i < 21; i = i + 1) #1 c = ~c; #1 $display(\"%g\", all[7]); end";
    let start = std::time::Instant::now();
    assert_eq!(numbers(text), Ok("7;".into()));
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn many_drivers_that_compete_are_fast() {
    // Each driver concerns one bit of a vector. Looking at all of them each time took a minute.
    let text = "wire [999:0] all; reg c; genvar g;\n\
        generate for (g = 0; g < 1000; g = g + 1) begin\n\
        assign all[g] = c ? g & 1 : 1'bz; assign all[g] = c ? 1'bz : 1'b1; end endgenerate\n\
        initial begin c = 0; for (i = 0; i < 21; i = i + 1) #1 c = ~c; #1 $display(\"%h\", all[11:0]); end";
    let start = std::time::Instant::now();
    assert_eq!(items(text), Ok("aaa;".into()));
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
