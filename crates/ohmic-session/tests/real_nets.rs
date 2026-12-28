//! Nets with real numbers (`wreal`) in netlists. The expected numbers follow by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![allow(clippy::float_cmp, reason = "numbers of modules are exact")]

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

const MODULES: &str = include_str!("verilog/real_nets.vams");
const CLOCK: &str = "Vc clk 0 pulse(0 5 10n 1p 1p 5n 10n)\n";

/// The modules above, and those of a test.
#[derive(Debug)]
struct Files(String);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = ["nets.vams", "own.vams"].iter().any(|name| path == Path::new(name));
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        let is_own = identity == Path::new("own.vams");
        Ok(if is_own { self.0.clone() } else { MODULES.to_owned() }.into_bytes())
    }
}

fn load(own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let own = format!("`include \"disciplines.vams\"\n`timescale 1ns/1ps\n{own}");
    let context = LoadContext { files: Arc::new(Files(own)), ..LoadContext::default() };
    let deck = format!("test\n.hdl nets.vams\n{netlist}\n.end\n");
    Session::parse_in("deck.cir".into(), deck, &[], context)
}

fn problems(own: &str, netlist: &str) -> String {
    let messages = load(own, netlist).1.diagnostics;
    messages.iter().map(|found| format!("{}\n", found.message)).collect()
}

fn attempt(own: &str, netlist: &str) -> PointOutcome {
    let (session, _) = load(own, netlist);
    let session = session.unwrap_or_else(|| panic!("{netlist}\n{}", problems(own, netlist)));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0)
}

fn run_own(own: &str, netlist: &str) -> AnalysisOutcome {
    let mut point = attempt(own, netlist);
    assert!(point.error.is_none(), "{:?}", point.error);
    let outcome = point.analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

fn run(netlist: &str) -> AnalysisOutcome {
    run_own("", netlist)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()))]
}

fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    *column(&outcome.tables[0], name).last().unwrap()
}

/// The value at a time, on straight lines.
fn at(outcome: &AnalysisOutcome, name: &str, time: f64) -> f64 {
    let table = &outcome.tables[0];
    let (times, values) = (&table.columns[0], column(table, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found:e} is not {expected:e}");
}

#[test]
fn a_module_samples_an_analog_node_at_its_events() {
    // The steps alone would be much longer than the time between two edges.
    let deck = "Va a 0 pwl(0 0 1u 1)\nN1 clk a y hold\nVc clk 0 pulse(0 5 10n 1p 1p 40n 100n)";
    let outcome = run(&format!("{deck}\n.tran 100n 1u"));
    for index in 0..9 {
        let edge = 10e-9 + 100e-9 * f64::from(index);
        // The bridge of the clock passes the edge on within 0.1 ns.
        assert_close(at(&outcome, "v(y)", edge + 20e-9), edge / 1e-6, 2e-4);
    }
}

#[test]
fn a_number_is_sent_when_the_voltage_has_moved() {
    let deck = "Va a 0 pwl(0 0 1u 1)\n.tran 1n 1u 0 1n\n";
    let coarse = run(&format!("{deck}N1 a y gain vdelta=0.1"));
    let mut sent = column(&coarse.tables[0], "v(y)").to_vec();
    sent.dedup();
    assert_eq!(sent.len(), 10, "{sent:?}");
    // It is one step late at most.
    for pair in sent.windows(2) {
        assert!(pair[1] - pair[0] > 0.1 && pair[1] - pair[0] < 0.1015, "{pair:?}");
    }
    let usual = run(&format!("{deck}N1 a y gain k=3"));
    let table = &usual.tables[0];
    for (a, y) in column(table, "v(a)").iter().zip(column(table, "v(y)")) {
        assert_close(*y, 3.0 * a, 3.0 * 2.1e-3);
    }
    let fine = "Va a 0 pwl(0 0 1u 1)\n.tran 1n 1u 0 0.2n\n";
    let usual = run(&format!("{fine}N1 a y gain"));
    let every = run(&format!("{fine}N1 a y gain vdelta=0"));
    let count = |outcome: &AnalysisOutcome| {
        let mut sent = column(&outcome.tables[0], "v(y)").to_vec();
        sent.dedup();
        sent.len()
    };
    assert!(count(&every) > 4900 && count(&usual) < 1001, "{} {}", count(&every), count(&usual));
}

#[test]
fn numbers_pass_between_modules_and_to_analog_nodes() {
    let deck = "N1 y [p1 p0] steps\nN2 [p1 p0] d difference\nN3 y out gain k=2 b=1\nR1 out 0 1k\n";
    let outcome = run(&format!("{deck}.tran 1n 30n"));
    for (time, y) in [(5e-9, 0.25), (15e-9, 1.75), (25e-9, -0.5)] {
        assert_eq!(at(&outcome, "v(y)", time), y);
        assert_eq!(at(&outcome, "v(p1)", time), -y);
        assert_eq!(at(&outcome, "v(d)", time), -3.0 * y);
        assert_close(at(&outcome, "v(out)", time), 2.0 * y + 1.0, 1e-9);
    }
    // Two modules pass it on, each a picosecond later, and the voltage arrives after 0.1 ns.
    assert_close(at(&outcome, "v(out)", 10.052e-9), 3.0, 1e-6);
    assert_close(at(&outcome, "v(out)", 10.102e-9), 4.5, 1e-6);
}

#[test]
fn code_models_and_modules_share_nodes() {
    let deck = "N1 y [p1 p0] steps\nA1 y g twice\nA2 g out volt\nR1 out 0 1k\n\
        .model twice real_gain(gain=2 in_offset=1 delay=1n)\n.model volt real_to_v(gain=0.5)\n\
        A3 [c] [d] adc\nVc c 0 1\n.model adc adc_bridge\nA4 d null f num\n.model num d_to_real(one=4)\n\
        N2 f h gain k=0.5";
    let outcome = run(&format!("{deck}\n.tran 1n 30n"));
    assert_eq!(at(&outcome, "v(g)", 15e-9), 5.5);
    assert_close(at(&outcome, "v(out)", 15e-9), 2.75, 1e-9);
    assert_eq!(last(&outcome, "v(h)"), 2.0);
}

#[test]
fn an_operating_point_goes_through_loops() {
    // y = 2 - x and x = y / 2.
    let analog = run("N1 x y gain k=-1 b=2\nR1 y x 1k\nR2 x 0 1k\n.op");
    assert_close(last(&analog, "v(y)"), 4.0 / 3.0, 1e-8);
    // Without any voltage: a = b / 2 + 1 and b = a.
    let inside = run("N1 b a gain k=0.5 b=1\nN2 a b gain\n.op");
    assert_close(last(&inside, "v(a)"), 2.0, 1e-12);
    let swept = run("Va a 0 1\nN1 a y gain k=2 b=1\nR1 y 0 1k\n.dc Va -1 1 0.5");
    assert_eq!(column(&swept.tables[0], "v(y)").len(), 5);
    for (a, y) in column(&swept.tables[0], "v(a)").iter().zip(column(&swept.tables[0], "v(y)")) {
        assert_close(*y, 2.0 * a + 1.0, 1e-9);
    }
}

#[test]
fn loops_that_grow_are_errors() {
    let analog = attempt("", "N1 x y gain k=-3 b=2\nR1 y x 1\nR2 x 0 1k\n.op");
    let message = analog.analyses[0].error.as_ref().unwrap().to_string();
    assert!(message.contains("no operating point was found"), "{message}");
    let inside = attempt("", "N1 b a gain k=2 b=1\nN2 a b gain k=-1\n.op");
    let message = inside.analyses[0].error.as_ref().unwrap().to_string();
    assert!(message.contains("does not come to rest"), "{message}");
}

#[test]
fn nets_without_a_number_are_told() {
    let outcome = run("N1 y gaps\n.tran 1n 40n");
    let shown = [5e-9, 15e-9, 25e-9, 35e-9].map(|time| at(&outcome, "v(y)", time));
    assert_eq!(shown, [1.5, 0.0, 0.0, 1.5]);
    let warnings = format!("{:?}", outcome.warnings);
    assert_eq!(warnings.matches("results show 0 then").count(), 1, "{warnings}");
    let analog = attempt("", "N1 y gaps\nR1 y 0 1k\n.tran 1n 40n");
    let message = analog.analyses[0].error.as_ref().unwrap().to_string();
    assert!(message.contains("`y`") && message.contains("no voltage"), "{message}");
    // A code model passes the state on under its own name.
    let passed = run("N1 y gaps\nA1 y z twice\n.model twice real_gain(gain=2)\n.tran 1n 40n");
    let warnings = format!("{:?}", passed.warnings);
    assert!(warnings.contains("a1") && warnings.contains("`z`"), "{warnings}");
    let turns = run(&format!("{CLOCK}N1 clk y turns\n.tran 1n 30n"));
    assert_eq!([12e-9, 18e-9].map(|time| at(&turns, "v(y)", time)), [1.0, 2.0]);
}

#[test]
fn analog_blocks_and_nets_inside_modules_meet_numbers() {
    let track = format!("Va a 0 pwl(0 0 100n 1)\n{CLOCK}N1 clk a o track\nR1 o 0 1k\n.tran 1n 50n");
    let outcome = run(&track);
    for index in 1..5 {
        let edge = 10e-9 * f64::from(index);
        assert_close(at(&outcome, "v(o)", edge + 5e-9), edge / 100e-9, 6e-4);
    }
    // 2 V behind a divider by 2.
    let around = run("Va a 0 1.5\nN1 a o around\n.op");
    assert_close(last(&around, "v(o)"), 1.5, 1e-6);
    let open = run("N1 y z left_open\n.tran 1n 2n");
    assert_eq!([last(&open, "v(y)"), last(&open, "v(z)")], [-7.0, -7.0]);
}

#[test]
fn absdelta_follows_a_voltage_in_steps() {
    let outcome = run("Va a 0 pwl(0 0.1 1u 1.1)\nN1 a y follow\n.tran 1n 1u 0 1n");
    let mut sent = column(&outcome.tables[0], "v(y)").to_vec();
    sent.dedup();
    assert_eq!(sent.len(), 4, "{sent:?}");
    for (value, expected) in sent.iter().zip([0.1, 0.35, 0.6, 0.85]) {
        assert_close(*value, expected, 4e-3);
    }
}

#[test]
fn absdelta_hears_of_a_turn() {
    let own = "module turn(input electrical a, output wreal y); real s; assign y = s;\n\
        always @(absdelta(V(a), 0.2, 0, 0.01)) s = V(a); endmodule";
    let tail = ".hdl own.vams\nN1 a y turn\n.tran 2n 200n 0 2n";
    // The top may be a point or last for a while, and other modules may look at it twice.
    for top in ["100n 0.55", "100n 0.55 110n 0.55", "100n 0.55\nVc clk 0 1\nN2 clk a z hold"] {
        let deck = top.replacen("0.55\n", "0.55 200n 0)\n", 1);
        let end = if deck.contains(')') { "" } else { " 200n 0)" };
        let outcome = run_own(own, &format!("Va a 0 pwl(0 0 {deck}{end}\n{tail}"));
        let highest = column(&outcome.tables[0], "v(y)").iter().copied().fold(0.0, f64::max);
        assert!(highest > 0.53, "{top}: {highest}");
    }
}

#[test]
fn a_model_statement_names_a_module_like_a_built_in_type() {
    // `gain` is a code model as well, which `N` cannot mean.
    let outcome = run("Va a 0 1\n.model g gain k=5 vdelta=0.5\nN1 a y g\nR1 y 0 1k\n.op");
    assert_eq!(last(&outcome, "v(y)"), 5.0);
}

#[test]
fn connect_rules_choose_modules_by_the_kind_of_net() {
    let own = "connectmodule number(input electrical a, output wreal r); real s; assign r = s + 10;\n\
          always @(absdelta(V(a), 0.01)) s = V(a); endmodule\n\
        connectmodule level(input electrical a, output logic d); assign d = 1; endmodule\n\
        connectmodule volts(input wreal r, output electrical a); analog V(a) <+ r / 2; endmodule\n\
        connectrules mine; connect level; connect number; connect volts; endconnectrules\n\
        module both(input wreal x, input l, output wreal y); assign y = l ? x : -1; endmodule\n\
        module top(input electrical a, output electrical o); both b(a, a, o); endmodule";
    let outcome = run_own(own, ".hdl own.vams\nVa a 0 3\nN1 a o top\nR1 o 0 1k\n.tran 1n 5n");
    assert_close(last(&outcome, "v(o)"), 6.5, 1e-9);
}

#[test]
fn wrong_uses_in_a_netlist_are_named() {
    for (netlist, part) in [
        ("N1 y [a b] steps\nN2 y z turns", "level at one device and a real number at another"),
        ("N1 a y gain\nB1 q 0 v=v(y)", "a node with a real number has no voltage"),
        ("N1 a 0 gain", "an output with a real number is on ground"),
        ("N1 a y gain vdelta=-1", "a voltage from 0"),
        ("Vc c 0 1\nN1 c y turns vdelta=1", "this module has none"),
        ("N1 a y gain m=2", "no parameter `m`"),
        (".hdl own.vams\nN1 a io", "`inout`"),
        ("Va a 0 1\nN1 a y dbl", "has a module `dbl`"),
        ("N1 a y gain", "nothing drives the node `a`, so it stays 0"),
        ("N1 y [a] steps", "3 nodes"),
    ] {
        let own = "module io(inout wreal p); assign p = 1; endmodule";
        let found = problems(own, &format!("{netlist}\n.tran 1n 2n"));
        assert!(found.contains(part), "{netlist}: {found}");
    }
    let two = problems("", "N1 a y gain\nN2 b y gain\nVa a 0 1\nVb b 0 1\n.tran 1n 2n");
    assert!(two.contains("one driver, and `y` has another one"), "{two}");
}

#[test]
fn an_open_number_in_an_analog_statement_is_not_called_a_bit() {
    let own = "module own(a, c); inout a; input c; electrical a; logic c; wreal w;\n\
        assign w = c ? `wrealZState : 2.0; analog V(a) <+ w; endmodule";
    let deck = ".hdl own.vams\nVc c 0 pulse(0 5 2n 1n 1n)\nN1 a c own\nR1 a 0 1k\n.tran 1n 5n";
    let message = attempt(own, deck).analyses.remove(0).error.unwrap().to_string();
    assert!(message.contains("`w` is `wrealZState`, `wrealXState` or no number here"), "{message}");
}
