//! What the compiler says about broken or unsupported models.

use ohmic_veriloga::{IncludedFile, Limits, NoFiles, Options, SourceFiles, code, compile};

/// The files that the tests include.
#[derive(Debug)]
struct Files(&'static [(&'static str, &'static str)]);

impl SourceFiles for Files {
    fn read(&self, path: &str, _from: &str) -> Result<Option<IncludedFile>, String> {
        let found = self.0.iter().find(|(name, _)| *name == path);
        Ok(found.map(|(name, text)| IncludedFile {
            name: (*name).to_owned(),
            text: (*text).to_owned(),
        }))
    }
}

/// The codes of the problems of a module with `body`, and their text.
fn problems(body: &str) -> (Vec<&'static str>, String) {
    let text = format!(
        "`include \"disciplines.vams\"\nmodule m(a, c); inout a, c; electrical a, c;\n{body}\nendmodule\n"
    );
    match compile("m.va", &text, &NoFiles, &Options::default()) {
        Ok(library) => {
            (library.warnings.iter().map(|problem| problem.code).collect(), String::new())
        }
        Err(why) => (why.problems.iter().map(|problem| problem.code).collect(), why.to_string()),
    }
}

#[test]
fn an_error_shows_the_line_and_the_macro_it_came_from() {
    let files = Files(&[(
        "macros.inc",
        "// macros\n`define PART(x) (x * gain)\n`define ALL(x) `PART(x) + 1\n",
    )]);
    let text = "`include \"disciplines.vams\"\n`include \"macros.inc\"\n\
        module m(a);\n  inout a; electrical a;\n  analog I(a) <+ `ALL(V(a));\nendmodule\n";
    let why = compile("m.va", text, &files, &Options::default()).unwrap_err();
    let expected = "\
error[VA008]: there is no `gain` here
  --> macros.inc:2:22
   | `define PART(x) (x * gain)
   |                      ^
  in macro `PART`, used here: macros.inc:3:16
  in macro `ALL`, used here: m.va:5:18
";
    assert_eq!(why.to_string(), expected);

    let files = Files(&[("bad.inc", "\nmodule 1;")]);
    let why = compile("m.va", "`include \"bad.inc\"", &files, &Options::default()).unwrap_err();
    let expected = "\
error[VA006]: expected a name, found a number
  --> bad.inc:2:8
   | module 1;
   |        ^
  in a file included here: m.va:1:1
";
    assert_eq!(why.to_string(), expected);
}

#[test]
fn an_argument_is_shown_where_it_was_written() {
    let (_, text) = problems("`define SQUARE(x) (x * x)\nanalog I(a) <+ `SQUARE(\n   wrong);");
    assert!(text.contains("m.va:5:4\n   |    wrong);\n   |    ^\n"), "{text}");
}

#[test]
fn messages_stay_short_for_long_lines_and_names() {
    let name = "n".repeat(100_000);
    let (_, text) = problems(&format!("real x; analog x = {}{name};", " ".repeat(100_000)));
    assert!(text.len() < 1500 && text.contains("nnn..."), "{}", text.len());
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[2].find('n'), lines[3].find('^'));
}

#[test]
fn several_mistakes_are_reported_together() {
    let (codes, text) = problems(
        "real x; analog begin x = one; if (two) x = 1; else x = three; I(a) <+ 1 + \"t\"; end",
    );
    let unknown = code::UNKNOWN_NAME;
    assert_eq!(codes, [unknown, unknown, unknown, code::WRONG_TYPE], "{text}");
}

#[test]
fn each_mistake_has_its_code() {
    let cases = [
        ("analog x = 1;", code::UNKNOWN_NAME),
        ("analog I(a) <+ foo(1);", code::UNKNOWN_NAME),
        ("parameter real p = q; parameter real q = 1;", code::UNKNOWN_NAME),
        ("real x; real x;", code::NAME_TAKEN),
        ("real a;", code::NAME_TAKEN),
        ("analog begin : b real x; real x; x = 1; end", code::NAME_TAKEN),
        ("analog begin : b real x[0:1]; real x; x[0] = 1; end", code::NAME_TAKEN),
        ("parameter real p = 1; parameter real p = 2; analog I(a) <+ p;", code::NAME_TAKEN),
        ("branch (a) b; branch (c) b; analog I(b) <+ 1;", code::NAME_TAKEN),
        ("electrical e; electrical e; analog I(e) <+ V(e);", code::NAME_TAKEN),
        ("analog function real exp; input x; real x; exp = x; endfunction", code::NAME_TAKEN),
        ("analog a = 1;", code::WRONG_KIND),
        ("parameter real p = 1; analog p = 2;", code::WRONG_KIND),
        ("real x; analog x = \"text\";", code::WRONG_TYPE),
        ("real x; analog x = 1.5 & 2;", code::WRONG_TYPE),
        ("real x[0:1]; analog x = 1;", code::WRONG_TYPE),
        ("real x; analog x[0] = 1;", code::WRONG_TYPE),
        ("real x; analog x = exp(1, 2);", code::BAD_ARGUMENTS),
        ("real x; analog x = exp();", code::BAD_ARGUMENTS),
        ("analog $strobe(\"%d\");", code::BAD_ARGUMENTS),
        ("analog $strobe(\"%q\", 1);", code::BAD_ARGUMENTS),
        ("analog $strobe(\"%d\", \"text\");", code::WRONG_TYPE),
        ("real x; analog x = $limit(V(a), \"pnjlim\", 1);", code::BAD_ARGUMENTS),
        ("real x; analog x = ddx(x, V(a, c));", code::BAD_ARGUMENTS),
        ("integer i; analog for (i = 0; i < 2; i = i + 1) I(a) <+ 1;", code::NOT_HERE),
        ("real x; analog while (x < 1) x = ddt(x);", code::NOT_HERE),
        ("analog @(initial_step) I(a) <+ 1;", code::NOT_HERE),
        ("real x; analog initial x = V(a);", code::NOT_HERE),
        ("real y; analog function real f; input x; real x; f = y; endfunction", code::NOT_HERE),
        ("analog function real f; input x; real x; f = V(a); endfunction", code::NOT_HERE),
        ("analog function real f; input x; real x; f = f(x); endfunction", code::NOT_HERE),
        ("parameter real p = V(a);", code::NOT_HERE),
        ("real x; analog @(cross()) x = 1;", code::BAD_ARGUMENTS),
        ("real x; analog @(cross(, 1)) x = 1;", code::BAD_ARGUMENTS),
        ("real x; analog @(above(1, 1, 1, 1, 1)) x = 1;", code::BAD_ARGUMENTS),
        ("real x; analog @(crossing(V(a))) x = 1;", code::UNKNOWN_NAME),
        ("real x; analog x = cross(V(a));", code::NOT_HERE),
        ("real x; analog x = absdelay(V(a));", code::BAD_ARGUMENTS),
        ("real x; analog x = transition(, 1);", code::BAD_ARGUMENTS),
        ("real x; analog @(timer(1)) x = slew(V(a), 1);", code::NOT_HERE),
        ("real x; analog while (x < 1) x = transition(x);", code::NOT_HERE),
        ("integer x; analog while (x < 1) @(timer(1)) x = 1;", code::NOT_HERE),
        ("analog function real f; input x; real x; f = slew(x, 1); endfunction", code::NOT_HERE),
        ("real x; analog initial x = absdelay(V(a), 1);", code::NOT_HERE),
        ("analog Temp(a) <+ 1;", code::BAD_DISCIPLINE),
        ("thermal t; analog I(a, t) <+ 1;", code::BAD_DISCIPLINE),
        ("analog I(a, a) <+ 1;", code::BAD_DISCIPLINE),
        ("parameter integer n = 2; real x[0:n];", code::BAD_CONSTANT),
        ("parameter real p = 1 from [inf:0];", code::BAD_CONSTANT),
        ("parameter real p[0:1] = '{1};", code::BAD_ARGUMENTS),
        ("real x[0:2000000000];", code::TOO_LARGE),
        ("analog I(a) <+ 1", code::SYNTAX),
        ("analog I(a) = 1;", code::SYNTAX),
        ("analog begin", code::SYNTAX),
        ("real case;", code::SYNTAX),
        ("real x; analog x = 1abc;", code::BAD_TEXT),
        ("real x; analog x = #;", code::SYNTAX),
        ("analog $strobe(\"open);", code::BAD_TEXT),
        ("/* open", code::BAD_TEXT),
        ("`ifdef X", code::BAD_DIRECTIVE),
        ("`endif", code::BAD_DIRECTIVE),
        ("`define", code::BAD_DIRECTIVE),
        ("`define M(x, x) x", code::BAD_DIRECTIVE),
        ("`include nothing", code::BAD_DIRECTIVE),
        ("`include \"nothing.va\"", code::BAD_INCLUDE),
        ("`NOTHING", code::BAD_MACRO),
        ("`define M(x) x\n`M", code::BAD_MACRO),
        ("`define M(x) x\n`M(1, 2)", code::BAD_MACRO),
        ("`define M(x) x\n`M(1", code::BAD_MACRO),
        ("`define M `M\n`M", code::BAD_MACRO),
        ("`define ifdef 1", code::NAME_TAKEN),
    ];
    for (body, expected) in cases {
        let (codes, text) = problems(body);
        assert_eq!(codes, [expected], "{body}\n{text}");
        assert!(text.starts_with("error"), "{body}");
    }
}

#[test]
fn what_is_missing_is_refused_by_its_name() {
    let cases = [
        ("real x; analog x = zi_nd(1);", "zi_nd"),
        ("real x; analog x = ac_stim(\"ac\");", "ac_stim"),
        ("real x; analog @(absdelta(V(a), 1)) x = 1;", "absdelta"),
        ("real x; analog x = $urandom;", "$urandom"),
        ("analog $fopen(\"f\");", "$fopen"),
        ("real x; analog x = $table_model(1);", "$table_model"),
        ("genvar i;", "genvar"),
        ("generate endgenerate", "generate"),
        ("electrical [0:3] bus;", "vector"),
        ("resistor #(.r(1)) r1[0:3](a, c);", "an array of modules"),
        ("real x[0:1][0:1];", "several dimensions"),
        ("real x; analog x = 1 === 1;", "==="),
        ("real x; analog x = &3;", "all bits"),
        ("real x; analog x = m.y;", "inside another module"),
        ("wreal w;", "wreal"),
        ("initial ;", "initial"),
        ("analog casex (1) default: ; endcase", "casex"),
        ("`default_discipline electrical", "default_discipline"),
    ];
    for (body, name) in cases {
        let (codes, text) = problems(body);
        assert_eq!(codes, [code::UNSUPPORTED], "{body}\n{text}");
        assert!(text.contains(name) && text.contains("is not supported"), "{text}");
        assert!(text.contains("m.va:3:"), "{text}");
    }
}

#[test]
fn what_has_no_effect_gives_a_warning() {
    let cases = [
        "`timescale 1ns / 1ps",
        "integer x; analog x = analysis(\"dream\");",
        "(* desc = 5 *) real x;",
        "`undef __VAMS_ENABLE__",
    ];
    for body in cases {
        let (codes, text) = problems(body);
        assert_eq!(codes, [code::NO_EFFECT], "{body}\n{text}");
    }
}

#[test]
fn files_that_include_themselves_and_growing_macros_stop() {
    let files = Files(&[("loop.inc", "`include \"loop.inc\"\n")]);
    let why = compile("m.va", "`include \"loop.inc\"", &files, &Options::default()).unwrap_err();
    assert_eq!(why.problems[0].code, code::TOO_LARGE);

    let mut text = "`define M0 x x x x x x x x\n".to_owned();
    for level in 1..20 {
        let last = format!("`M{} ", level - 1).repeat(8);
        text += &format!("`define M{level} {last}\n");
    }
    text += "`M19";
    let why = compile("m.va", &text, &NoFiles, &Options::default()).unwrap_err();
    assert_eq!(why.problems[0].code, code::TOO_LARGE);

    for count in [50, 100_000] {
        let text = format!("`define M(x) x\n{}{}", "`M(".repeat(count), ")".repeat(count));
        let why = compile("m.va", &text, &NoFiles, &Options::default()).unwrap_err();
        let expected = if count == 50 { code::SYNTAX } else { code::TOO_LARGE };
        assert_eq!(why.problems[0].code, expected, "{why}");
    }

    let options =
        Options { limits: Limits { bytes: 100, ..Limits::default() }, ..Options::default() };
    let why = compile("m.va", &" ".repeat(101), &NoFiles, &options).unwrap_err();
    assert_eq!(why.problems[0].code, code::TOO_LARGE);
}

/// The deepest models that are allowed fit into the stack of a test, which has 2 MB.
#[test]
fn deep_models_are_refused_or_fit_the_stack() {
    let wrap = |open: &str, middle: &str, close: &str, count: usize| {
        format!("real x; analog {}{middle}{}", open.repeat(count), close.repeat(count))
    };
    let cases = [
        ("x = ", "(", "1", ")", ";"),
        ("x = ", "-", "1", "", ";"),
        ("x = ", "1 + ", "1", "", ";"),
        ("x = ", "exp(", "1", ")", ";"),
        ("x = ", "1 ? 2 : ", "1", "", ";"),
        ("", "if (1) ", ";", "", ""),
        ("", "begin ", "", " end", ""),
        ("", "if (1) ; else ", ";", "", ""),
    ];
    for (start, open, middle, close, end) in cases {
        let mut is_refused = false;
        for count in [50, 120, 500, 100_000] {
            let nested =
                wrap(open, middle, close, count).replace("analog ", &format!("analog {start}"));
            let (codes, _) = problems(&format!("{nested}{end}"));
            is_refused |= codes == [code::TOO_LARGE];
            assert!(codes.is_empty() || codes == [code::TOO_LARGE], "{open} {count} {codes:?}");
            assert!(count > 100 || codes.is_empty(), "{open} {count}");
        }
        assert!(is_refused, "{open}");
    }
    // A long sum is a tree that is deep on its left side.
    let (codes, _) = problems(&format!("real x; analog x = 1{};", " + 1".repeat(600)));
    assert_eq!(codes, [code::TOO_LARGE]);
    let (codes, _) = problems(&format!("real x; analog x = 1{};", " + 1".repeat(500)));
    assert!(codes.is_empty());
}

#[test]
fn a_function_whose_name_is_taken_inside_is_an_error() {
    for (inside, call) in [
        ("localparam real f = 1; f = 1;", "f()"),
        ("input x; real x; localparam real f = 1; f = x;", "f(1)"),
        ("input f; real f; f = 1;", "f(1)"),
        ("input f; localparam real f = 1; f = 1;", "f(1)"),
    ] {
        let body = format!("analog function real f; {inside} endfunction\nanalog I(a) <+ {call};");
        let (codes, text) = problems(&body);
        assert!(codes.contains(&code::NAME_TAKEN), "{body}\n{text}");
    }
}
