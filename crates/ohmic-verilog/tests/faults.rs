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
    let Ok(library) = Library::parse("test.v", text, &NoFiles, &Options::default()) else { return };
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
    }
}

/// The modules that are kept for the comparison with Icarus Verilog.
fn modules() -> Vec<String> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/modules");
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let is_module = |path: &std::path::PathBuf| path.extension().is_some_and(|e| e == "v");
    paths.iter().filter(|p| is_module(p)).map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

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
        let modules = modules();
        let text = &modules[which.index(modules.len())];
        let mut words: Vec<&str> = text.split_inclusive(|c: char| !c.is_alphanumeric()).collect();
        for (at, kind, piece) in &changes {
            let at = at.index(words.len());
            match kind {
                0 => { words.remove(at); }
                1 => words[at] = piece,
                _ => words.insert(at, piece),
            }
        }
        exercise(&words.concat());
    }

    #[test]
    fn any_characters(text in "\\PC{0,200}") {
        exercise(&text);
        exercise(&format!("module m; initial $display({text}); endmodule"));
    }
}

/// More with `PROPTEST_CASES` for a longer search.
fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|count| count.parse().ok()).unwrap_or(60)
}
