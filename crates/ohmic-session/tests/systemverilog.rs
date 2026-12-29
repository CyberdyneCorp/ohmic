//! Modules of SystemVerilog in a netlist, beside modules of Verilog and Verilog-AMS.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, SimWarning};

use ohmic_session::{AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, Session};

const METER: &str = include_str!("../../../examples/dual_slope.sv");
const METER_DECK: &str = include_str!("../../../examples/dual_slope.cir");

const BENCH: &str = include_str!("../../../examples/converter_bench.sv");
const BENCH_DECK: &str = include_str!("../../../examples/converter_bench.cir");

const OWN: &str = r#"
`timescale 1ns/1ps
`include "size.svh"
package shapes;
    typedef enum logic [1:0] {UP, DOWN, HOLD} mode_t;
    typedef struct packed { logic [`SIZE-1:0] high, low; } halves_t;
endpackage
module counter import shapes::*; (input bit clk, input mode_t mode, output halves_t count = '0);
    always_ff @(posedge clk)
        unique case (mode)
            UP: count <= count + 1'b1;
            DOWN: count <= count - 1'b1;
            HOLD: ;
        endcase
    final $display("count %0d", count);
endmodule
module spread(input bit [1:0] in [0:1], output logic [1:0] out [3:2], output real level [0:1]);
    assign out[3] = in[1];
    assign out[2] = ~in[0];
    assign level[0] = in[0];
    assign level[1] = in[1] + 10;
endmodule
module scale #(parameter real K = 2)(input real in, output real out);
    assign out = K * in;
endmodule
module inverter(input logic a, output logic y);
    always_comb y = !a;
endmodule
"#;

/// Files in memory.
#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, String>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> io::Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| io::Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> io::Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

fn load(text: &str) -> (Option<Session>, Loaded) {
    let files = [
        ("own.sv", OWN),
        ("size.svh", "`define SIZE 2\n"),
        ("old.v", "module old(input logic, output bit);\nassign bit = ~logic;\nendmodule\n"),
        (
            "mixed.vams",
            "`include \"disciplines.vams\"\nmodule half(a, y);\ninput a; output y; electrical a; \
             logic y; reg y;\nanalog I(a) <+ V(a) / 1k;\ninitial y = 0;\n\
             always @(cross(V(a) - 1.5, 0)) y = V(a) > 1.5;\nendmodule\n",
        ),
        ("wrong.sv", "module wrong(input logic a);\n    always_comb begin a = 1; end\nendmodule\n"),
        ("dual_slope.sv", METER),
        ("converter_bench.sv", BENCH),
    ];
    let files = files.map(|(name, text)| (PathBuf::from(name), text.to_owned()));
    let context = LoadContext { files: Arc::new(Memory(files.into())), ..LoadContext::default() };
    Session::parse_in("deck.cir".into(), text.to_owned(), &[], context)
}

fn run(text: &str) -> AnalysisOutcome {
    let (session, loaded) = load(text);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    let outcome = point.analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

/// The last value of a column.
fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    let table = &outcome.tables[0];
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    *table.columns[at.unwrap_or_else(|| panic!("no {name}"))].last().unwrap()
}

/// 123.4 and 205.5 clocks pass until the capacitor is empty, and only whole ones count.
#[test]
fn the_voltmeter_of_the_examples_shows_its_input() {
    let outcome = run(METER_DECK);
    assert_eq!(
        outcome.texts,
        ["39 us: 1.23 V", "87 us: 2.05 V", "The meter stops in the state CHARGE."]
    );
    let lowest = outcome.measurements[0].value.as_ref().unwrap();
    assert!((lowest + 3.085).abs() < 1e-3, "{lowest}");
}

/// The bench reads the voltage that its own design makes with resistors: 5 V times the byte / 256.
#[test]
fn a_test_bench_checks_an_analog_voltage_and_finds_a_fault() {
    let good = run(BENCH_DECK);
    let expected = [
        "1650 ns: 80 gives 2.500 V",
        "4150 ns: 33 gives 0.996 V",
        "6050 ns: 08 gives 0.156 V",
        "7 bytes, 0 mistakes",
    ];
    assert_eq!(good.texts[..4], expected);
    let is_failure = |outcome: &AnalysisOutcome| {
        outcome
            .warnings
            .iter()
            .filter_map(|w| match w {
                SimWarning::Failure { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(is_failure(&good).is_empty());
    let bad = run(&BENCH_DECK.replace(".param fault=0", ".param fault=1"));
    assert_eq!(bad.texts[2], "7 bytes, 1 mistakes");
    let failures = is_failure(&bad);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("08 gives 0.078 V and not 0.156 V"), "{failures:?}");
}

/// The clock is an analog node, and `mode` comes from two sources. Six edges count, the last one
/// with the count held.
#[test]
fn ports_can_be_enumerations_and_structures_of_an_included_size() {
    let outcome = run("test\n.hdl own.sv\nVc c 0 pulse(0 5 5n 0.1n 0.1n 5n 10n)\n\
                       V0 m0 0 pwl(0 0 40n 0 40.1n 5)\nV1 m1 0 0\n\
                       N1 c [m1 m0] [q3 q2 q1 q0] counter\nR3 q3 0 1k\nR2 q2 0 1k\nR1 q1 0 1k\n\
                       R0 q0 0 1k\n.tran 1n 63n\n.end\n");
    // Up at 5, 15, 25 and 35 ns, down at 45 and 55 ns.
    assert_eq!(outcome.texts, ["count 2"]);
    assert!(last(&outcome, "v(q1)") > 4.0 && last(&outcome, "v(q0)") < 0.1);
}

/// Each element is a list of nodes, from the left.
#[test]
fn ports_can_be_arrays() {
    let deck = |nodes: &str| {
        format!(
            "test\n.hdl own.sv\nV1 h 0 5\nN1 {nodes} [l0 l1] spread\nR1 x1 0 1k\nR2 x0 0 1k\n\
             R3 y1 0 1k\nR4 y0 0 1k\nR5 l0 0 1k\nR6 l1 0 1k\n.op\n.end\n"
        )
    };
    // in[0] is 2 and in[1] is 0.
    let outcome = run(&deck("[h 0] [0 0] [x1 x0] [y1 y0]"));
    let found = ["v(x1)", "v(x0)", "v(y1)", "v(y0)", "v(l0)", "v(l1)"].map(|n| last(&outcome, n));
    let expected = [0.0, 0.0, 0.0, 4.76, 2.0, 10.0];
    let is_near = found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(is_near, "{found:?}");
    let loaded = load(&deck("[h 0 0 0] [x1 x0] [y1 y0]")).1;
    let message = &loaded.diagnostics[0].message;
    assert!(message.contains("`in[1]` with 2 bits, `out[3]` with 2 bits"), "{message}");
}

#[test]
fn a_real_port_is_a_node_and_all_languages_work_together() {
    let outcome = run("test\n.hdl own.sv\n.hdl old.v\n.hdl mixed.vams\n\
                       Va a 0 pwl(0 0 100n 1)\nN1 a b scale k=3\nR1 b 0 1k\n\
                       N2 b d half\nN3 d e inverter\nN4 e f old\nR2 f 0 1k\n.tran 1n 80n\n.end\n");
    assert!((last(&outcome, "v(b)") - 2.4).abs() < 0.05, "{}", last(&outcome, "v(b)"));
    // 3 V(a) passes 1.5 V at 50 ns, and two inverters follow.
    assert!(last(&outcome, "v(f)") > 4.0);
}

#[test]
fn a_mistake_shows_its_place_in_the_file() {
    let loaded = load("test\n.hdl wrong.sv\nN1 a wrong\nR1 a 0 1k\n.op\n.end\n").1;
    let found = &loaded.diagnostics[0];
    let source = &loaded.sources[found.span.source.0 as usize];
    let place = found.span.line_column(&source.text);
    assert_eq!((source.path.as_path(), place), (Path::new("wrong.sv"), (2, 23)), "{found:?}");
    assert!(found.message.contains("`a` is a net"), "{found:?}");
}
