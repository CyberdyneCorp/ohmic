//! No text of a file with mixed modules makes the simulator panic, or run without an end.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, LoadContext, NetlistFiles, Session};
use proptest::prelude::*;

const PARTS: &str = include_str!("verilog/parts.vams");
const CONVERTER: &str = include_str!("../../../examples/mixed_converter.vams");
const RULES: &str = include_str!("verilog/rules.vams");
const NUMBERS: &str = include_str!("verilog/real_nets.vams");

/// One file, whatever its name.
#[derive(Debug)]
struct Only(String);

impl NetlistFiles for Only {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = path == Path::new("own.vams");
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, _: &Path) -> Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

/// Loads each module with as many nodes as it needs, and runs it. Returns how many can run.
fn exercise(text: &str, modules: &[(&str, usize)]) -> usize {
    let mut count_of_runs = 0;
    let mut context =
        LoadContext { files: Arc::new(Only(text.to_owned())), ..LoadContext::default() };
    context.limits.modules.parts = 20_000;
    context.limits.modules.work = 50_000;
    context.limits.modules.bits = 1 << 16;
    for (module, count) in modules {
        let nodes: Vec<String> = (0..*count).map(|at| format!("n{at}")).collect();
        let loads: Vec<String> =
            nodes.iter().map(|node| format!("R{node} {node} 0 1k\n")).collect();
        let deck = format!(
            "test\n.hdl own.vams\n{}V1 n0 0 pulse(0 5 1n 1n 1n 3n 6n)\nN1 {} {module}\n\
             .options itl4=10\n.tran 1n 12n\n.end\n",
            loads.concat(),
            nodes.join(" ")
        );
        let session = Session::parse_in("deck.cir".into(), deck, &[], context.clone()).0;
        let Some(session) = session else { continue };
        let cancel = CancelToken::default();
        let _ = session.run_all(&BatchSettings::new(&cancel));
        count_of_runs += 1;
    }
    count_of_runs
}

#[test]
fn the_files_run_as_they_are() {
    for (text, modules) in FILES {
        assert_eq!(exercise(text, modules), modules.len());
    }
}

const FILES: [(&str, &[(&str, usize)]); 4] = [
    (PARTS, &[("sampler", 7), ("chain", 4), ("ladder", 6)]),
    (CONVERTER, &[("converter", 13), ("comparator", 4)]),
    (RULES, &[("m", 4)]),
    (NUMBERS, &[("gain", 2), ("hold", 3), ("track", 3), ("around", 2), ("follow", 2)]),
];

const PIECES: &[&str] = &[
    "module",
    "endmodule",
    "connectmodule",
    "connectrules",
    "endconnectrules",
    "connect",
    "merged",
    "split",
    "resolveto",
    "exclude",
    "input",
    "output",
    "inout",
    "wire",
    "reg",
    "integer",
    "real",
    "electrical",
    "logic",
    "ground",
    "branch",
    "analog",
    "initial",
    "always",
    "begin",
    "end",
    "function",
    "endfunction",
    "assign",
    "posedge",
    "negedge",
    "or",
    "cross",
    "timer",
    "above",
    "V",
    "I",
    "V(a)",
    "I(<a>)",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ";",
    ",",
    ":",
    "=",
    "<=",
    "<+",
    "<",
    "===",
    "!==",
    "~",
    "|",
    "^",
    "#",
    "@",
    "@(",
    "?",
    "+",
    "-",
    "*",
    "/",
    "genvar",
    "generate",
    "endgenerate",
    "for",
    "if",
    "else",
    "case",
    "endcase",
    "default",
    "parameter",
    "from",
    "0",
    "1",
    "-1",
    "1n",
    "1e9",
    "4'b1x0z",
    "'bx",
    "$abstime",
    "$realtime",
    "$temperature",
    "$display",
    "$param_given",
    "$random",
    "transition",
    "ddt",
    "a",
    "d",
    "x",
    "i",
    "k",
    "in",
    "out",
    "clk",
    "nature",
    "discipline",
    "enddiscipline",
    "domain",
    "discrete",
    "wreal",
    "`wrealZState",
    "`wrealXState",
    "nettype real",
    "absdelta(V(a), 0.1)",
    "$port_connected",
    "electrical",
    "real",
    "\\x ",
    ".",
    "\"%d\"",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

    #[test]
    fn modules_with_words_changed(
        which in 0..FILES.len(),
        changes in prop::collection::vec(
            (any::<prop::sample::Index>(), 0..4, prop::sample::select(PIECES)),
            1..4,
        ),
    ) {
        let (text, modules) = FILES[which];
        let mut words: Vec<&str> = text.split_inclusive(|c: char| !c.is_alphanumeric()).collect();
        for (at, kind, piece) in &changes {
            let at = at.index(words.len());
            match kind {
                0 => { words.remove(at); }
                1 => words[at] = piece,
                2 => { words.insert(at, " "); words.insert(at, piece); }
                _ => { let from = (at * 7 + 3) % words.len(); words.insert(at, words[from]); }
            }
        }
        exercise(&words.concat(), modules);
    }

    #[test]
    fn words_in_any_order(words in prop::collection::vec(prop::sample::select(PIECES), 0..40)) {
        let text = words.join(" ");
        let head = "`include \"disciplines.vams\"\n";
        let ports = "module m(a, d); inout a; output d; electrical a; reg d;";
        for body in [
            format!("{head}{text}"),
            format!("{head}{ports} real x; initial d = 0; {text} endmodule"),
            format!("{head}{ports} real x; initial d = 0; analog begin {text} end endmodule"),
            format!("{head}{ports} real x; initial d = 0; always @({text}) d = 1; endmodule"),
        ] {
            exercise(&body, &[("m", 2)]);
        }
    }
}

/// More with `PROPTEST_CASES` for a longer search.
fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|count| count.parse().ok()).unwrap_or(40)
}
