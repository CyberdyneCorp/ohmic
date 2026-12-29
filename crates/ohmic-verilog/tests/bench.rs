//! The language for test benches: what a module says when it is wrong, and what the kept modules in
//! `tests/system` cannot show.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Library, Limits, Machine, Notice};
use ohmic_veriloga::{NoFiles, Options, Problem};

/// What the last module of a text says. Messages begin with `W` or `E`, a finish is `finish`, and a
/// text that is not accepted gives its first error. Every step is taken twice.
fn run(text: &str) -> Vec<String> {
    let line = |problem: &Problem| problem.message.clone();
    let library = match Library::parse_system("t.sv", text, &NoFiles, &Options::default()) {
        Ok(library) => library,
        Err(failure) => return vec![line(&failure.problems[0])],
    };
    let module = library.modules().last().unwrap().to_owned();
    let limits = Limits { bits: 1 << 22, parts: 200_000, work: 5_000_000 };
    let built = library.build(&module, &[], &NoFiles, limits, &CancelToken::default());
    let (design, warnings) = match built {
        Ok(built) => built,
        Err(problems) => {
            let is_error = |p: &&Problem| p.severity == ohmic_base::Severity::Error;
            return vec![line(problems.iter().find(is_error).unwrap())];
        }
    };
    let mut found: Vec<String> = warnings.iter().map(line).collect();
    let mut machine = Machine::new(Arc::new(design));
    machine.start(&[]);
    let mut has_ended = false;
    loop {
        for notice in machine.take_notices() {
            found.push(match notice {
                Notice::Text(text) => text,
                Notice::Warning(text) => format!("W {text}"),
                Notice::Failure(text) => format!("E {text}"),
                Notice::File(file) => file.text,
                Notice::Finish => "finish".to_owned(),
                Notice::Fault(message, _) => format!("fault: {message}"),
            });
        }
        if let Some(tick) = machine.next() {
            machine.run(tick, &[]);
            machine.rollback();
            machine.run(tick, &[]);
            machine.commit();
        } else if has_ended {
            return found;
        } else {
            machine.end();
            has_ended = true;
        }
    }
}

/// Runs statements in an `initial` that begins in line 3.
fn initial(statements: &str) -> Vec<String> {
    run(&format!(
        "`timescale 1ns/1ns\nmodule top; int i; logic l, k;\ninitial begin {statements} end\nendmodule"
    ))
}

#[test]
fn an_assertion_says_where_and_when_it_fails() {
    let found = initial(
        "#3 assert (i == 1); assert (i == 0); check: assert (l) else $error(\"l is %b\", l);",
    );
    let expected = [
        "E t.sv:3:18: the assertion in `top` failed at 3e-9 s",
        "E t.sv:3:75: `$error` in `top` at 3e-9 s: l is x",
    ];
    assert_eq!(found, expected);
    // The empty statement is an action, too.
    assert!(initial("assert (0) else;").is_empty());
    let found = initial("a1: assume (i) $display(\"yes\"); else $display(\"no\"); a2: assume (i);");
    assert_eq!(found, ["no", "E t.sv:3:68: the assumption `a2` of `top` failed at 0e0 s"]);
}

#[test]
fn an_assertion_about_a_property_says_when_it_began() {
    // Every step is taken twice, and what is undone leaves no attempt behind.
    let found = run("`timescale 1ns/1ns\nmodule top; logic c = 0, a = 1;\n\
         next: assert property (@(posedge c) a |-> ##2 !a);\n\
         now: assert property (@(posedge c) !a) else $error(\"a was %b\", $sampled(a));\n\
         cover property (@(posedge c) a ##1 a);\n\
         initial repeat (3) begin #5 c = 1; #1 a = 1; #4 c = 0; end\nendmodule");
    let expected = [
        "E t.sv:4:45: `$error` in `top` at 5e-9 s: a was 1",
        "E t.sv:4:45: `$error` in `top` at 1.5e-8 s: a was 1",
        "E t.sv:3:1: the assertion `next` of `top` failed at 2.5e-8 s, which began at 5e-9 s",
        "E t.sv:4:45: `$error` in `top` at 2.5e-8 s: a was 1",
        "t.sv:5:1: the cover in `top` was true 2 times",
    ];
    assert_eq!(found, expected);
}

#[test]
fn covers_are_counted() {
    let found =
        initial("repeat (3) begin i++; c: cover (i > 1); cover (i == 2) $display(\"two\"); end");
    let expected = [
        "two",
        "t.sv:3:37: the cover `c` of `top` was true 2 times",
        "t.sv:3:55: the cover in `top` was true 1 time",
    ];
    assert_eq!(found, expected);
}

#[test]
fn severity_tasks_speak_and_only_fatal_ends_the_run() {
    let found = initial(
        "$info; $warning(\"w %0d\", i); $error(\"e\"); $fatal(1, \"f\"); $display(\"never\");",
    );
    let expected = [
        "t.sv:3:15: `$info` in `top` at 0e0 s",
        "W t.sv:3:22: `$warning` in `top` at 0e0 s: w 0",
        "E t.sv:3:44: `$error` in `top` at 0e0 s: e",
        "E t.sv:3:57: `$fatal` in `top` at 0e0 s: f",
        "finish",
    ];
    assert_eq!(found, expected);
    assert_eq!(initial("$fatal(3);"), ["`$fatal` begins with 0, 1 or 2, or with the text"]);
}

/// A glitch in logic fails a plain assertion, but not a deferred one.
#[test]
fn deferred_assertions_do_not_see_glitches() {
    let module = |when: &str| {
        run(&format!(
            "module top; logic a = 0, b, n;\nassign b = ~a; assign n = b;\n\
             always_comb assert {when} (a != n) else $error(\"glitch\");\n\
             initial begin #1 a = 1; #1 a = 0; end\nendmodule"
        ))
    };
    let count = |found: Vec<String>| found.iter().filter(|text| text.contains("glitch")).count();
    assert!(count(module("")) >= 2);
    assert_eq!(count(module("#0")), 0);
    assert_eq!(count(module("final")), 0);
    // The value is that of the moment when it failed.
    let found = initial("i = 1; assert final (i == 0) else $warning(\"i was %0d\", i); i = 2;");
    assert_eq!(found, ["W t.sv:3:49: `$warning` in `top` at 0e0 s: i was 1"]);
    let found = initial("assert #0 (l) else i = 3;");
    assert!(found[0].contains("an action of a deferred assertion"), "{found:?}");
}

#[test]
fn a_module_can_refuse_its_parameters() {
    let module = |width: u32| {
        run(&format!(
            "module child #(int W = 8) (); if (W > 8) $error(\"W is %0d\", W); else $info(\"fits\"); endmodule\n\
             module top; child #({width}) c(); endmodule"
        ))
    };
    assert_eq!(module(9), ["W is 9"]);
    assert_eq!(module(4), ["t.sv:1:70: `$info` in `top.c.genblk1` at 0e0 s: fits"]);
}

/// Lists that grow without an end stop with an error, and what nobody needs any more goes away.
#[test]
fn memory_for_lists_has_a_bound() {
    let run = |body: &str| {
        run(&format!("module top; int q[$]; string s; initial begin {body} end endmodule"))
    };
    let found = run(
        "for (int i = 0; i < 200000; i++) begin q.push_back(i); void'(q.pop_front()); end $display(\"%0d\", q.size());",
    );
    assert_eq!(found, ["0"]);
    let found = run("s = \"abcdefgh\"; forever s = {s, s};");
    assert!(found[0].starts_with("fault: "), "{found:?}");
    let found = run("q = '{1, 2}; forever q = {q, q};");
    assert!(found[0].starts_with("fault: "), "{found:?}");
}

/// The numbers come from Ohmic's own generator, so only their rows can be compared.
#[test]
fn random_numbers_can_be_repeated() {
    let text = "i = $urandom(5); $display(\"%0d\", $urandom); $display(\"%0d\", $urandom);\
                i = $urandom(5); $display(\"%0d\", $urandom); $display(\"%0d\", $urandom_range(9, 3));\
                i = $urandom(6); $display(\"%0d\", $urandom);";
    let found = initial(text);
    assert_eq!(found[0], found[2]);
    assert_ne!(found[0], found[1]);
    assert_ne!(found[0], found[4]);
    assert!((3..=9).contains(&found[3].parse().unwrap()));
    assert_eq!(found, initial(text));
}

#[test]
fn objects_that_do_not_fit_stop_the_run() {
    let objects = |text: &str| {
        run(&format!(
            "module top; int i; string s; mailbox m; semaphore k; process p; initial begin {text} end endmodule"
        ))
    };
    for (text, message) in [
        ("m.put(3);", "this variable is `null`; it needs an object from `new`"),
        (
            "m = new; m.put(3); m.get(s);",
            "the next message is bits, and not of the type of this variable, a string",
        ),
        ("k = new(-1);", "a semaphore counts keys, whose number is not negative"),
        ("p = process::self(); p.await();", "a process cannot wait for its own end"),
        ("forever fork #1; join_none", "more than 65536 processes run beside each other"),
    ] {
        assert_eq!(objects(text), [format!("fault: {message}")]);
    }
    // A function of an object wakes those that wait for its value.
    let found = objects(
        "m = new; fork #1 m.put(4); join_none wait (m.num() > 0); $display(\"%0t\", $time);",
    );
    assert_eq!(found, ["1000"]);
}
