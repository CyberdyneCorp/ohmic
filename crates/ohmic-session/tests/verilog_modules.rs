//! Modules of digital Verilog in a netlist: their bridges, their time and their mistakes.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ohmic_base::{CancelToken, Diagnostic, SimError};
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, LoadLimits, Loaded, ModuleLimits, NetlistFiles,
    PointOutcome, Session,
};
use proptest::prelude::*;

const PARTS: &str = include_str!("verilog/parts.v");
const SAR: &str = include_str!("../../../examples/sar_converter.v");
const SAR_DECK: &str = include_str!("../../../examples/sar_converter.cir");
const LINK: &str = include_str!("../../../examples/bit_errors.v");
const LINK_DECK: &str = include_str!("../../../examples/bit_errors.cir");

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

fn load_with(own: &str, text: String, limits: LoadLimits) -> (Option<Session>, Loaded) {
    let files = [
        ("parts.v", PARTS),
        ("own.v", own),
        ("sar_converter.v", SAR),
        ("bit_errors.v", LINK),
        ("data/words.hex", "5 a\n@3 f // the last one\n"),
        (
            "data/table.v",
            "`include \"size.vh\"\nmodule table_of(input [`SIZE-1:0] a, output [3:0] d);\n\
          reg [3:0] words [0:3];\ninitial $readmemh(\"words.hex\", words);\n\
          assign d = words[a];\nendmodule\n",
        ),
        ("data/size.vh", "`define SIZE 2\n"),
    ];
    let files = files.map(|(name, text)| (PathBuf::from(name), text.to_owned()));
    let files = Arc::new(Memory(files.into()));
    let context = LoadContext { files, limits, ..LoadContext::default() };
    Session::parse_in("deck.cir".into(), text, &[], context)
}

/// Reads a netlist without title and end, with `own.v` beside the common modules.
fn load(own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let text = format!("test\n.hdl parts.v\n{netlist}\n.end\n");
    load_with(own, text, LoadLimits::default())
}

/// The code, message and place of every diagnostic.
fn problems_of(loaded: &Loaded) -> Vec<String> {
    let show = |found: &Diagnostic| {
        let source = &loaded.sources[found.span.source.0 as usize];
        let (line, column) = found.span.line_column(&source.text);
        format!("{} {} {}:{line}:{column}", found.code, found.message, source.path.display())
    };
    loaded.diagnostics.iter().map(show).collect()
}

fn problems(own: &str, netlist: &str) -> Vec<String> {
    problems_of(&load(own, netlist).1)
}

fn points(own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(own, netlist);
    let session = session.unwrap_or_else(|| panic!("{netlist}\n{:?}", problems_of(&loaded)));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// Runs the only analysis of a netlist with one point, which may fail.
fn attempt(own: &str, netlist: &str) -> AnalysisOutcome {
    let mut point = points(own, netlist).remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    point.analyses.remove(0)
}

fn run(own: &str, netlist: &str) -> AnalysisOutcome {
    let outcome = attempt(own, netlist);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

/// A column by its name.
fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()));
    &table.columns[at]
}

fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    *column(&outcome.tables[0], name).last().unwrap()
}

/// The value of a column at a time, on straight lines.
fn at(outcome: &AnalysisOutcome, name: &str, time: f64) -> f64 {
    let table = &outcome.tables[0];
    let (times, values) = (&table.columns[0], column(table, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share
}

/// The times at which a digital node takes this level.
fn times_of(outcome: &AnalysisOutcome, name: &str, level: f64) -> Vec<f64> {
    let table = &outcome.tables[0];
    let values = column(table, name);
    let is_new = |index: &usize| values[*index] == level && values[index - 1] != level;
    (1..values.len()).filter(is_new).map(|index| table.columns[0][index]).collect()
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    let is_close = (found - expected).abs() <= tolerance;
    assert!(is_close, "{found:e} is not {expected:e}");
}

#[test]
fn pins_on_analog_nodes_get_bridges() {
    let outcome = run(
        "",
        "Vclk clk 0 pulse(0 5 10n 1n 1n 9n 20n)\nVr reset 0 0\n\
         N1 clk reset [q3 q2 q1 q0] counter width=4\nR1 q1 0 450\nR2 q0 0 10k\n.tran 1n 200n",
    );
    // An output has 50 ohm, and the input its threshold in the middle: 10.5 ns, 30.5 ns, ...
    // The module counts 2 ns later, and prints a rounded time.
    let expected: Vec<String> = (1..=10).map(|n| format!("{} q={n:2}", 20 * n - 7)).collect();
    assert_eq!(outcome.texts, expected);
    assert_close(at(&outcome, "v(q1)", 70e-9), 4.5, 1e-3);
    assert_close(at(&outcome, "v(q1)", 85e-9), 0.0, 1e-3);
    // One without analog devices stays digital. Each output comes 1 ps after its cause.
    let edges = times_of(&outcome, "v(q2)", 1.0);
    assert_eq!(edges.len(), 1);
    assert_close(edges[0], 72.501e-9, 3e-12);
}

#[test]
fn voltages_of_the_levels_can_be_chosen() {
    let deck = "V1 a 0 1.4\nN1 a b not_gate vhigh=3 vlow=0\nR1 b 0 1Meg\n\
                N2 a c not_gate vhigh=2.5 vlow=-1\nR2 c 0 1Meg\n\
                N3 a d low\n.model low not_gate vhigh=1\nR3 d 0 1Meg\n.op";
    let outcome = run("", deck);
    assert_close(last(&outcome, "v(b)"), 3.0, 1e-3);
    // The threshold is at 0.75 V here, and at 0.5 V there.
    assert_close(last(&outcome, "v(c)"), -1.0, 1e-3);
    assert_close(last(&outcome, "v(d)"), 0.0, 1e-3);
}

#[test]
fn a_model_statement_gives_parameters() {
    let deck = ".model fast clock half=2\n.param slow=4\nN1 a fast\nN2 b fast half={2*slow}\n\
                N3 c clock\n.tran 1n 41n";
    let outcome = run("", deck);
    for (name, half) in [("v(a)", 2.0), ("v(b)", 8.0), ("v(c)", 5.0)] {
        let edges = times_of(&outcome, name, 1.0);
        assert_close(edges[0], half * 1e-9, 2e-12);
        assert_close(edges[1], 3.0 * half * 1e-9, 2e-12);
    }
}

#[test]
fn a_shared_pin_on_an_analog_node() {
    let deck = "Voe oe 0 pulse(0 5 50n 1n 1n 50n)\nVd d 0 0\nN1 oe d p seen pad\nRp p vdd 10k\n\
                Vdd vdd 0 5\n.tran 1n 150n";
    let outcome = run("", deck);
    // The resistor pulls the node up until the module drives it, and the module sees that. An
    // output that is off leaks 250 kohm to both sides.
    for (time, voltage, seen) in
        [(40e-9, 4.9038, 1.0), (80e-9, 0.02488, 0.0), (140e-9, 4.9038, 1.0)]
    {
        assert_close(at(&outcome, "v(p)", time), voltage, 1e-3);
        assert_close(at(&outcome, "v(seen)", time), seen, 0.0);
    }
}

#[test]
fn modules_share_a_digital_bus() {
    // Two pads take turns, and each reads what the other one drives.
    let deck = "N0 c clock half=10\nN1 c n inverter\nN2 c high bus r1 pad\nN3 n low bus r2 pad\n\
                N4 high low levels\n.tran 1n 58n";
    let outcome = run("", deck);
    for (time, level) in [(15e-9, 1.0), (25e-9, 0.0), (35e-9, 1.0)] {
        for name in ["v(bus)", "v(r1)", "v(r2)"] {
            assert_close(at(&outcome, name, time), level, 0.0);
        }
    }
    // With both on at once nobody knows.
    let both = run("", "N2 one one bus r1 pad\nN3 one zero bus r2 pad\nN4 one zero levels\n.op");
    assert_eq!(last(&both, "v(bus)"), 0.5);
    // A weak driver gives way, and holds the node when nobody else does.
    let deck = "N1 {oe} zero bus r pad\nN2 one zero levels\nN3 one bus weak\n.op";
    for (enable, level) in [("one", 0.0), ("zero", 1.0)] {
        let outcome = run("", &deck.replace("{oe}", enable));
        assert_eq!(last(&outcome, "v(bus)"), level);
        assert_eq!(last(&outcome, "v(r)"), level);
    }
}

#[test]
fn modules_beside_the_digital_devices_of_other_programs() {
    // A flip-flop of XSPICE halves the clock of a module, and a module inverts that.
    let deck = "N1 c clock half=5\nA1 nq c null null q nq half\n\
                .model half d_dff(clk_delay=1n rise_delay=1n fall_delay=1n)\nN2 q y inverter\n.tran 1n 60n";
    let outcome = run("", deck);
    let (rises, falls) = (times_of(&outcome, "v(q)", 1.0), times_of(&outcome, "v(y)", 0.0));
    assert!(rises.len() >= 2, "{rises:?}");
    for (rise, fall) in rises.iter().zip(&falls) {
        assert_close(fall - rise, 1e-9 + 1e-12, 2e-12);
    }
    // A buffer of PSpice, whose supply the module shares.
    let deck = ".options dialect=pspice\nV1 a 0 5\nN1 a b not_gate\nR1 b 0 1Meg\n\
                U1 inv $G_DPWR $G_DGND b c t io\n.model t ugate(tplhty=1n tphlty=1n)\n.model io uio\n\
                R2 c 0 1Meg\n.op";
    let outcome = run("", deck);
    assert_close(last(&outcome, "v(b)"), 0.0, 1e-3);
    assert_close(last(&outcome, "v(c)"), 5.0, 1e-3);
    assert_close(last(&outcome, "v($g_dpwr)"), 5.0, 1e-9);
}

/// An inverter with a delay, a resistor and a capacitor. The exact period follows from the
/// exponentials between the thresholds.
#[test]
fn an_oscillator_around_a_module() {
    let deck = "N1 v y slow_inverter delay=200\nR1 y v 950\nC1 v 0 1n\n.options reltol=1e-5\n\
                .tran 10n 30u uic";
    let outcome = run("", deck);
    let edges = times_of(&outcome, "v(y$dtoa)", 1.0);
    let (delay, tau) = (200e-9, 1000.0 * 1e-9);
    let expected = 2.0 * (delay + tau * (2.0 - f64::exp(-delay / tau)).ln());
    let count = edges.len();
    assert!(count > 30, "{count}");
    let period = (edges[count - 1] - edges[5]) / (count - 6) as f64;
    assert_close(period, expected, 5e-4 * expected);
}

#[test]
fn the_converter_of_the_examples() {
    let (session, loaded) = load_with("", SAR_DECK.to_owned(), LoadLimits::default());
    let session = session.unwrap_or_else(|| panic!("{:?}", problems_of(&loaded)));
    let cancel = CancelToken::default();
    let point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    let outcome = &point.analyses[0];
    assert_eq!(outcome.texts.len(), 50);
    for (index, text) in outcome.texts.iter().enumerate() {
        let time = 50.5e-9 + index as f64 * 1e-6;
        let voltage = 2.5 + 2.0 * (std::f64::consts::TAU * 20e3 * time).sin();
        let code = (voltage * 256.0 / 5.0).floor();
        assert_eq!(*text, format!("{} ns: code {code}", 951 + 1000 * index));
    }
    assert_close(at(outcome, "v(out)", 13.5e-6), 5.0 * 230.0 / 255.0, 0.01);
}

#[test]
fn files_beside_a_module() {
    // Paths begin at the file that has them.
    let deck = ".hdl data/table.v\nV1 a1 0 5\nV0 a0 0 5\nN1 a1 a0 d3 d2 d1 d0 table_of\n\
                N2 zero a0 e3 e2 e1 e0 table_of\nN3 one zero levels\n.op";
    let outcome = run("", deck);
    let word = |name: &str| {
        (0..4).map(|bit| last(&outcome, &format!("v({name}{bit})")) * f64::from(1 << bit)).sum()
    };
    let (first, second): (f64, f64) = (word("d"), word("e"));
    assert_eq!((first, second), (15.0, 10.0));
}

#[test]
fn texts_are_said_once_and_finish_ends_the_analysis() {
    let deck = "N1 c clock half=5\nN2 c stopper last=3\nR1 a 0 1\nI1 0 a 1\n.tran 1n 1u";
    let outcome = run("", deck);
    assert_eq!(outcome.texts, ["begin", "enough", "n2: the model ends the analysis"]);
    assert_close(*outcome.tables[0].columns[0].last().unwrap(), 25.001e-9, 2e-12);
    // At rest a module is at its time zero, and each point of a sweep begins anew.
    let outcome = run("", "V1 a 0 0\nN1 a b shows\n.dc V1 0 5 5");
    assert_eq!(outcome.texts, ["0 at 0", "1 at 0"]);
    assert_eq!(column(&outcome.tables[0], "v(b)"), [1.0, 0.0]);
}

#[test]
fn files_of_modules_are_refused_with_a_reason() {
    let module = "module m(input a, output b); assign b = ~a;\n\
                  initial begin $dumpfile(\"/etc/passwd\"); $dumpvars; end endmodule";
    let outcome =
        run(module, ".hdl own.v\nV1 a 0 pulse(0 5 1n 1n 1n 5n 10n)\nN1 a b m\n.tran 1n 90n");
    let warnings: Vec<String> = outcome.warnings.iter().map(ToString::to_string).collect();
    let expected = "`n1`: the file `/etc/passwd` is not written: no files are written here that a \
                    netlist names";
    assert_eq!(warnings, [expected]);
}

#[test]
fn every_point_of_a_sweep_has_its_own_modules() {
    let deck =
        "N1 c clock half={half}\nR1 a 0 1\n.param half=5\n.step param half list 2 5\n.tran 1n 21n";
    let points = points("", deck);
    let counts = points.iter().map(|point| times_of(&point.analyses[0], "v(c)", 1.0).len());
    assert_eq!(counts.collect::<Vec<_>>(), [5, 2]);
}

/// A module without an end stops with its place, and so does a fault at time zero.
#[test]
fn a_module_without_an_end() {
    let own = "module hang(input c);\nalways @(posedge c)\nwhile (1) ;\nendmodule\n";
    let small = LoadLimits {
        modules: ModuleLimits { work: 100_000, ..ModuleLimits::default() },
        ..LoadLimits::default()
    };
    for source in ["pulse(0 5 10n)", "5"] {
        let deck = format!("t\n.hdl own.v\nV1 c 0 {source}\nN1 c hang\n.tran 1n 1u\n.end\n");
        let session = load_with(own, deck, small).0.unwrap();
        let cancel = CancelToken::default();
        let mut point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
        let outcome = point.analyses.remove(0);
        let error = outcome.error.unwrap().to_string();
        assert!(error.starts_with("n1: own.v:3:1: the module does not come to rest"), "{error}");
    }
}

#[test]
fn cancellation_reaches_into_a_module() {
    let own = "module hang(input c);\ninteger i;\nalways @(c) for (i = 0; i < 2000000000; i = i + 1) ;\nendmodule\n";
    let endless = ModuleLimits { work: u64::MAX, ..ModuleLimits::default() };
    let limits = LoadLimits { modules: endless, ..LoadLimits::default() };
    for source in ["pulse(0 5 10n)", "5"] {
        let deck = format!("t\n.hdl own.v\nV1 c 0 {source}\nN1 c hang\n.tran 1n 1u\n.end\n");
        let session = load_with(own, deck, limits).0.unwrap();
        let cancel = CancelToken::default();
        let stopper = cancel.clone();
        let start = Instant::now();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            stopper.cancel();
        });
        let point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
        thread.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        let of_analysis = point.analyses.first().and_then(|analysis| analysis.error.as_ref());
        let error = of_analysis.or(point.error.as_ref());
        assert!(matches!(error, Some(SimError::Cancelled)), "{error:?}");
    }
}

#[test]
fn limits_count_all_modules_together() {
    let deck = |lines: &str| format!("t\n.hdl parts.v\n{lines}\nR1 a 0 1\n.op\n.end\n");
    let modules = ModuleLimits { bits: 40, ..ModuleLimits::default() };
    let limits = LoadLimits { modules, ..LoadLimits::default() };
    let try_with = |lines: &str| problems_of(&load_with("", deck(lines), limits).1);
    let one = "V1 clk 0 0\nV2 r 0 0\nN1 clk r q3 q2 q1 q0 counter";
    assert_eq!(try_with(one), Vec::<String>::new());
    let more = |n: usize| format!("\nN{n} clk r q3 q2 q1 q0 counter");
    let found = try_with(&(one.to_owned() + &(2..20).map(more).collect::<String>()));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("too large together: they may have 40 bits"), "{found:?}");
    let found = try_with("N1 clk r q3 q2 q1 q0 counter width=100");
    assert!(found[0].contains("more than 40 bits parts.v:"), "{found:?}");
    // What modules read counts as well.
    let limits = LoadLimits { repeated_bytes: 30, ..LoadLimits::default() };
    let lines = ".hdl data/table.v\nV1 x 0 0\nN1 x x d3 d2 d1 d0 table_of";
    assert_eq!(problems_of(&load_with("", deck(lines), limits).1), Vec::<String>::new());
    let limits = LoadLimits { repeated_bytes: 10, ..LoadLimits::default() };
    let found = problems_of(&load_with("", deck(lines), limits).1);
    assert!(found[0].contains("read too much from files data/table.v:4:"), "{found:?}");
}

#[test]
fn mistakes_have_their_place() {
    let own = "module broken(input a, output y);\nassign y = b;\nendmodule\n\
               module takes_vhigh(input a);\nparameter vhigh = 1;\nendmodule\n\
               module closed;\nendmodule\nmodule Inverter(input a, output y);\nendmodule\n";
    let hdl = ".hdl own.v";
    for (lines, expected) in [
        (
            "N1 a inverter",
            "E0609 the module `inverter` needs 2 nodes, but there are 1. One for each \
                           bit, the highest first: `a`, `y` deck.cir:3:1",
        ),
        (
            "N1 a b [c d] e inverter",
            "E0609 the module `inverter` needs 2 nodes, but there are 5. One \
                           for each bit, the highest first: `a`, `y` deck.cir:3:1",
        ),
        (
            "N1 c r [q3 q2] q1 q0 counter",
            "E0609 this list of 2 nodes is not one port of the module. \
                           It has `clk`, `reset`, `q` with 4 bits deck.cir:3:8",
        ),
        ("N1 [a b inverter", "E0602 this list has no `]` deck.cir:3:4"),
        (
            "N1 a ~b inverter",
            "E0602 expected a node, or `[` and `]` around the bits of a port \
                           deck.cir:3:6",
        ),
        (
            "N1 a b inverter size=2",
            "E0603 the module has no parameter `size`; it has none \
                           deck.cir:3:17",
        ),
        (
            "N1 a clock size=2",
            "E0603 the module has no parameter `size`; it has `half` deck.cir:3:12",
        ),
        ("N1 a b inverter vhigh=0", "E0605 `vhigh`, 0 V, must be above `vlow`, 0 V deck.cir:3:1"),
        (
            "N1 a b other\n.model other d",
            "E0607 the model `other` has type `d`, but this element needs `counter` or `inverter` \
             or `not_gate` or `slow_inverter` or `clock` or `pad` or `weak` or `levels` or \
             `stopper` or `shows` deck.cir:3:8",
        ),
        (
            "N1 a b other\n.model other nothing",
            "E0607 the model type `nothing` is not supported \
                           deck.cir:4:14",
        ),
    ] {
        let expected = expected.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(problems(own, lines), [expected], "{lines}");
    }
    for (lines, expected) in [
        ("N1 a b broken", "VA008 there is no `b` here own.v:2:12"),
        (
            "N1 a takes_vhigh vhigh=2",
            "E0603 `vhigh` is a voltage of the pins here, so the parameter \
                           `vhigh` of the module cannot be set deck.cir:4:18",
        ),
        (
            "N1 a closed",
            "E0609 the module `closed` has no ports, so no nodes belong here deck.cir:4:1",
        ),
        (
            "N1 a b inverter",
            "E0606 the files of `.hdl` have several modules `inverter`; netlists \
                           ignore upper case deck.cir:4:8",
        ),
    ] {
        let expected = expected.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(problems(own, &format!("{hdl}\n{lines}")), [expected], "{lines}");
    }
    let found = problems("module m(input a);\nalways @(a) fork join_any\nendmodule", ".hdl own.v");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("VA007") && found[0].contains("own.v:2:18"), "{found:?}");
    let found = problems("", "N1 a b invertor");
    assert!(found[0].starts_with("E0606 no file of `.hdl` has a module `invertor`; there is"));
}

#[test]
fn names_that_a_netlist_cannot_tell_apart() {
    let own = "module m #(parameter W = 1, w = 2) (output y);\nassign y = W;\nendmodule\n\
               module inverter(input a, output y);\nendmodule\n";
    let found = problems(own, ".hdl own.v\nN1 a m w=3\nR1 a 0 1k\n.op");
    let expected = "E0603 the module has several parameters `w`; netlists ignore upper case";
    assert_eq!(found, [format!("{expected} deck.cir:4:8")]);
    let found = problems(own, ".hdl own.v\nN1 a b inverter\nR1 b 0 1k\n.op");
    assert_eq!(found, ["E0606 several files of `.hdl` have a module `inverter` deck.cir:4:8"]);
}

#[test]
fn small_signals_and_noise_beside_a_module() {
    let circuit = "V1 a 0 0 ac 1\nN1 a y not_gate\nR1 y 0 1k";
    let found = run("", &format!("{circuit}\n.op"));
    assert_close(last(&found, "v(y)"), 5.0 * 1000.0 / 1050.0, 1e-5);
    // The module holds its level: nothing passes, and R1 has the 50 ohm of the output beside it.
    let found = run("", &format!("{circuit}\n.ac dec 1 1 10"));
    assert!(column(&found.tables[0], "v(y)").iter().all(|part| *part == 0.0));
    let found = run("", &format!("{circuit}\n.noise v(y) V1 dec 1 1 10"));
    let expected = (4.0 * 1.380_649e-23 * 300.15 / 1000.0_f64).sqrt() * 1000.0 / 21.0;
    assert_close(last(&found, "onoise_spectrum"), expected, 1e-4 * expected);
}

#[test]
fn an_input_without_a_driver_is_worth_a_warning() {
    let found = problems("", "N1 a b inverter\nR1 c 0 1\n.op");
    assert_eq!(found, ["W0601 nothing drives the digital node `a`, so it is `z` deck.cir:3:1"]);
}

/// Replaces, removes or doubles words of a text.
fn damage(text: &str, changes: &[(usize, usize, usize)]) -> String {
    let mut words: Vec<&str> = text.split_inclusive(&[' ', '\n', '(', ')', ';'][..]).collect();
    let known = words.clone();
    for (kind, at, from) in changes {
        let at = at % words.len();
        match kind {
            0 => words[at] = known[from % known.len()],
            1 => words.insert(at, known[from % known.len()]),
            _ if words.len() > 1 => drop(words.remove(at)),
            _ => {}
        }
    }
    words.concat()
}

const EVERYTHING: &str = "Voe oe 0 pulse(0 5 5n 1n 1n 9n 20n)\nN1 c clock half=3\n\
    N2 c oe [q3 q2 q1 q0] counter width=4\nN3 oe c p seen pad vhigh=3 vlow=-1\nRp p 0 10k\n\
    N4 q0 p weak\n.model quick slow_inverter delay=2\nN5 q1 y quick\nN6 c stopper last=5\n\
    A1 y c null null z nz half\n.model half d_dff(clk_delay=1n)\n.tran 1n 40n\n.end\n";

proptest! {
    /// Whatever stands in the two files, loading and running end, with an error at worst.
    #[test]
    fn damaged_files_do_no_harm(
        module in prop::collection::vec((0..3_usize, 0..10_000_usize, 0..10_000_usize), 0..4),
        deck in prop::collection::vec((0..3_usize, 0..10_000_usize, 0..10_000_usize), 0..4),
    ) {
        let modules = ModuleLimits { bits: 100_000, parts: 10_000, work: 20_000 };
        let limits = LoadLimits { modules, ..LoadLimits::default() };
        let text = format!("t\n.hdl own.v\n{}", damage(EVERYTHING, &deck));
        let (session, loaded) = load_with(&damage(PARTS, &module), text, limits);
        problems_of(&loaded);
        // A damaged time may ask for a very long run.
        if let Some(session) = session {
            let cancel = CancelToken::default();
            let stopper = cancel.clone();
            let (done, end) = std::sync::mpsc::channel::<()>();
            let watch = std::thread::spawn(move || {
                let _ = end.recv_timeout(Duration::from_millis(500));
                stopper.cancel();
            });
            let _ = session.run_all(&BatchSettings::new(&cancel));
            drop(done);
            watch.join().unwrap();
        }
    }
}

#[test]
fn a_module_takes_other_values_when_the_netlist_is_reloaded() {
    let own = "module late(output reg q);\nparameter wait_for = 1;\n\
               initial begin q = 0; #wait_for q = 1; end\nendmodule\n";
    let netlist = ".hdl own.v\n.param n=20 top=3\nN1 out late wait_for={n} vhigh={top}\n\
                   R1 out 0 1meg\n.tran 1n 100n\n.meas tran at when v(out)=1.5 rise=1\n\
                   .meas tran last find v(out) at=90n";
    let text = format!("`timescale 1ns/1ns\n{own}");
    let (session, loaded) = load(&text, netlist);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    for (n, top) in [(20.0, 3.0), (50.0, 5.0), (30.0, 2.0)] {
        let given = [("n".to_owned(), n), ("top".to_owned(), top)];
        let (reloaded, loaded) = session.reload(&given, None, &cancel);
        let reloaded = reloaded.unwrap_or_else(|_| panic!("{:?}", loaded.diagnostics));
        let outcomes = reloaded.run_all(&BatchSettings::new(&cancel)).unwrap();
        let measured = &outcomes[0].analyses[0].measurements;
        let value = |index: usize| measured[index].value.clone().unwrap();
        assert!((value(0) / 1e-9 - n).abs() < 5.0, "{} for {n}", value(0));
        assert!((value(1) - top).abs() < 0.05, "{} for {top}", value(1));
    }
}

/// Nothing has been solved when such a transient begins, so the nodes of the supply are at 0 V, too.
#[test]
fn a_start_with_given_voltages_makes_no_false_edge() {
    let own = "module edges(input a, input b, output reg [1:0] q);\n\
        initial q = 0;\nalways @(posedge a) q[0] = 1;\nalways @(posedge b) q[1] = 1;\nendmodule\n";
    let parts =
        "N1 a b [q1 q0] edges\nR1 q1 0 1k\nR0 q0 0 1k\nVa a 0 0\nVb b 0 pulse(0 5 5n 1n 1n)";
    let outcome = run(own, &format!(".hdl own.v\n{parts}\n.tran 1n 10n uic"));
    assert_eq!(times_of(&outcome, "v(q0$dtoa)", 1.0), [0.0; 0]);
    assert_eq!(column(&outcome.tables[0], "v(q0$dtoa)")[0], 0.0);
    assert_close(times_of(&outcome, "v(q1$dtoa)", 1.0)[0], 5.5e-9, 1e-11);
}

/// The supply of `U` devices, which sources give their nodes one above the other.
#[test]
fn a_start_with_given_voltages_knows_the_supply_of_other_parts() {
    let netlist = ".options dialect=pspice\nVa a 0 0\nVmid mid 0 1\nVhigh high mid 4\nU1 inv high 0 a y t io\n\
        .model t ugate\n.model io uio\nR1 y 0 10k\n.tran 1n 10n uic";
    let outcome = run("", netlist);
    let names = outcome.tables[0].info.variables.iter().map(|variable| variable.name.clone());
    let read = names.filter(|name| name.starts_with("v(a$")).collect::<Vec<_>>();
    assert_eq!(read.len(), 1);
    let levels = column(&outcome.tables[0], &read[0]);
    assert!(levels.iter().all(|level| *level == 0.0), "{levels:?}");
}

/// Integrating the cable alone, with the bits that `$random` gives in Icarus Verilog, has the same
/// wrong bits.
#[test]
fn a_test_bench_counts_the_bits_that_a_cable_loses() {
    let texts = |capacitance: &str| {
        let deck = LINK_DECK.replace("c=20p\n.hdl", &format!("c={capacitance}\n.hdl"));
        let (session, loaded) = load_with("", deck, LoadLimits::default());
        let session = session.unwrap_or_else(|| panic!("{:?}", problems_of(&loaded)));
        let cancel = CancelToken::default();
        session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0).analyses.remove(0).texts
    };
    let end = "n1: the model ends the analysis";
    assert_eq!(texts("20p"), ["first wrong bit at 49.0 ns", "100 bits, 24 wrong", end]);
    assert_eq!(texts("10p"), ["100 bits, 0 wrong", end]);
}

/// The voltage at one end can come from the other end, so a digital switch cannot tell who gives it.
#[test]
fn a_digital_switch_between_analog_nodes_is_refused() {
    let own = "module sw(inout a, inout b, input c); tranif1(a, b, c); endmodule";
    let netlist = |load: &str| {
        format!(
            ".hdl own.v\nVa in 0 pulse(0 5 10n 1n 1n 20n)\nRa in a 1k\nVc c 0 5\nN1 a b c sw\n\
             {load}\n.save v(b)\n.tran 1n 50n"
        )
    };
    let refused = problems(own, &netlist("Rb b 0 100k"));
    assert!(refused[0].contains("use an `S` element"), "{refused:?}");
    // A digital node at one end follows the other one.
    let follows = run(own, &netlist(""));
    assert_close(at(&follows, "v(b)", 20e-9), 1.0, 1e-9);
    assert_close(at(&follows, "v(b)", 45e-9), 0.0, 1e-9);
}
