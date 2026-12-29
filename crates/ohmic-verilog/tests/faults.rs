//! No text makes the compiler or the machine panic, or run without an end.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Bit, Input, Library, Limits, Machine};
use ohmic_veriloga::{NoFiles, Options};
use proptest::prelude::*;

const LIMITS: Limits = Limits { bits: 1 << 18, parts: 20_000, work: 50_000 };

/// Compiles all modules of a text and runs each for a few steps, with some undone.
fn exercise(text: &str) {
    exercise_library(Library::parse("test.v", text, &NoFiles, &Options::default()));
}

/// The same for SystemVerilog.
fn exercise_system(text: &str) {
    exercise_library(Library::parse_system("test.sv", text, &NoFiles, &Options::default()));
}

fn exercise_library<E>(library: Result<Library, E>) {
    let Ok(library) = library else { return };
    let cancel = CancelToken::default();
    let names: Vec<String> = library.modules().map(str::to_owned).take(3).collect();
    for name in names {
        let Ok((design, _)) = library.build(&name, &[], &NoFiles, LIMITS, &cancel) else {
            continue;
        };
        let kinds: Vec<bool> = design.pins().map(|pin| pin.is_real).collect();
        let levels = [Bit::Zero, Bit::One, Bit::Unknown, Bit::Open];
        let inputs = |step: usize| -> Vec<Input> {
            let bit = |pin: usize| levels[(step + pin * 7) / (pin + 1) % 4];
            let numbers = [0.0, 1.5, f64::NAN, f64::INFINITY];
            let input = |(pin, is_real): (usize, &bool)| match is_real {
                true => Input::Number(numbers[(step + pin) % 4]),
                false => Input::Level { bit: bit(pin), is_weak: pin % 3 == 2 },
            };
            kinds.iter().enumerate().map(input).collect()
        };
        let mut machine = Machine::new(Arc::new(design));
        machine.start(&inputs(0));
        machine.take_notices();
        let mut outputs = Vec::new();
        for step in 1..12 {
            let tick = machine.next().unwrap_or(machine.now() + 5);
            machine.run(tick, &inputs(step));
            if step % 3 == 0 {
                machine.rollback();
            } else {
                machine.commit();
            }
            machine.outputs(&mut outputs);
            assert_eq!(outputs.len(), kinds.len());
            machine.take_notices();
        }
        machine.end();
    }
}

/// The modules that are kept for the comparison with other programs.
fn modules(folder: &str, end: &str) -> Vec<String> {
    let folder = format!("{}/tests/{folder}", env!("CARGO_MANIFEST_DIR"));
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let is_module = |path: &std::path::PathBuf| path.extension().is_some_and(|e| e == end);
    paths.iter().filter(|p| is_module(p)).map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

/// Changes some words of a text.
fn changed(text: &str, changes: &[(prop::sample::Index, i32, &str)]) -> String {
    let mut words: Vec<&str> = text.split_inclusive(|c: char| !c.is_alphanumeric()).collect();
    for (at, kind, piece) in changes {
        let at = at.index(words.len());
        match kind {
            0 => drop(words.remove(at)),
            1 => words[at] = piece,
            _ => words.insert(at, piece),
        }
    }
    words.concat()
}

/// Words and signs that only SystemVerilog has, and names of the kept modules.
const SYSTEM_PIECES: &[&str] = &[
    "logic",
    "property",
    "endproperty",
    "sequence",
    "endsequence",
    "assert property (",
    "|->",
    "|=>",
    "##1",
    "##[1:$]",
    "##[0:2]",
    "[*2]",
    "[*0:$]",
    "[->1]",
    "[=1]",
    "throughout",
    "disable iff (",
    "$past(",
    "$rose(",
    "clocking",
    "endclocking",
    "program",
    "endprogram",
    "default",
    "bit",
    "int",
    "byte",
    "longint",
    "struct",
    "packed",
    "union",
    "enum",
    "typedef",
    "package",
    "endpackage",
    "import",
    "::",
    "::*",
    "interface",
    "endinterface",
    "modport",
    "always_comb",
    "always_ff",
    "always_latch",
    "final",
    "unique",
    "unique0",
    "priority",
    "inside",
    "return",
    "break",
    "continue",
    "do",
    "foreach",
    "void",
    "automatic",
    "static",
    "const",
    "ref",
    "var",
    "type",
    "parameter",
    "localparam",
    ".*",
    "'{",
    "'(",
    "'0",
    "'1",
    "'x",
    "++",
    "--",
    "+=",
    "<<=",
    ">>>=",
    "==?",
    "!=?",
    "->",
    "<->",
    "{<<{",
    "{>>8{",
    "$bits",
    "$clog2",
    "$left",
    "$size",
    "$countones",
    ".name",
    ".next",
    ".num",
    "10ns",
    "1step",
    "$unit",
    "$",
    "default",
    ":",
    ";",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ".",
    "=",
    "<=",
    "0",
    "4096",
    "99999999",
    "8'hxz",
    "a",
    "i",
    "s",
    "state",
    "state_t",
    "word_t",
    "begin",
    "end",
    "if",
    "else",
    "case",
    "endcase",
    "for",
    "while",
    "function",
    "endfunction",
    "task",
    "endtask",
    "module",
    "endmodule",
    "generate",
    "genvar",
    "wire",
    "real",
    "input",
    "output",
    "inout",
    "assign",
    "initial",
    "#1",
    "@",
    "signed",
    "unsigned",
];

const PIECES: &[&str] = &[
    "module",
    "endmodule",
    "input",
    "output",
    "inout",
    "wire",
    "reg",
    "integer",
    "signed",
    "[",
    "]",
    "(",
    ")",
    "{",
    "}",
    ":",
    ";",
    ",",
    "=",
    "<=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "**",
    "<<",
    ">>>",
    "?",
    "~^",
    "&&",
    "===",
    "@",
    "#",
    "(*",
    "*)",
    ".",
    "always",
    "initial",
    "fork",
    "join",
    "disable",
    "force",
    "release",
    "assign",
    "deassign",
    "repeat",
    "$monitor",
    "$fopen",
    "$random",
    "primitive",
    "table",
    "endtable",
    "endprimitive",
    "defparam",
    "specify",
    "endspecify",
    "nmos",
    "tran",
    "trireg",
    "begin",
    "end",
    "if",
    "else",
    "case",
    "casez",
    "endcase",
    "default",
    "for",
    "while",
    "repeat",
    "forever",
    "assign",
    "posedge",
    "negedge",
    "or",
    "wait",
    "function",
    "endfunction",
    "task",
    "endtask",
    "automatic",
    "generate",
    "endgenerate",
    "genvar",
    "wreal",
    "real",
    "nettype real",
    "`wrealZState",
    "`wrealXState",
    "$port_connected",
    "parameter",
    "localparam",
    "and",
    "bufif1",
    "pullup",
    "tri1",
    "wor",
    "supply0",
    "disable",
    "->",
    "event",
    "a",
    "b",
    "c",
    "m",
    "f",
    "0",
    "1",
    "7",
    "4'b1x0z",
    "8'hff",
    "'bx",
    "3'sd5",
    "1.5",
    "$display",
    "$signed",
    "$time",
    "$finish",
    "\"%d %b\"",
    "`timescale 1ns/1ps\n",
    "`define A a+\n",
    "`A",
    "65'd1",
    "99999999",
    "-1",
    "\\x ",
    "$clog2",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

    #[test]
    fn words_in_any_order(words in prop::collection::vec(prop::sample::select(PIECES), 0..60)) {
        let text = words.join(" ");
        exercise(&text);
        exercise(&format!("module m(input a, output reg [3:0] b, inout c); {text} endmodule"));
        exercise(&format!("module m(input a, output reg [3:0] b, inout c); always @(a) {text}; endmodule"));
    }

    #[test]
    fn modules_with_words_changed(
        which in any::<prop::sample::Index>(),
        changes in prop::collection::vec((any::<prop::sample::Index>(), 0..3, prop::sample::select(PIECES)), 1..6),
    ) {
        let modules = modules("modules", "v");
        let text = &modules[which.index(modules.len())];
        exercise(&changed(text, &changes));
    }

    #[test]
    fn systemverilog_with_words_changed(
        which in any::<prop::sample::Index>(),
        changes in prop::collection::vec(
            (any::<prop::sample::Index>(), 0..3, prop::sample::select(SYSTEM_PIECES)), 1..6,
        ),
    ) {
        let modules = modules("system", "sv");
        exercise_system(&changed(&modules[which.index(modules.len())], &changes));
    }

    #[test]
    fn words_of_systemverilog_in_any_order(
        words in prop::collection::vec(prop::sample::select(SYSTEM_PIECES), 0..30),
    ) {
        let text = words.join(" ");
        exercise_system(&text);
        exercise_system(&format!("module m(input logic a, output int b); {text} endmodule"));
        exercise_system(&format!("module m; int i, s; logic [3:0] a; initial begin {text}; end endmodule"));
        exercise_system(&format!("module m; int i, s; logic [3:0] a; initial i = {text}; endmodule"));
    }

    #[test]
    fn any_characters(text in "\\PC{0,200}") {
        exercise(&text);
        exercise_system(&text);
        exercise(&format!("module m; initial $display({text}); endmodule"));
    }
}

/// More with `PROPTEST_CASES` for a longer search.
fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|count| count.parse().ok()).unwrap_or(60)
}
