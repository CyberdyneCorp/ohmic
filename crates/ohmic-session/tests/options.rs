//! Options that add elements or give sizes. The numbers are those of ngspice 47 or of the same
//! circuit with the elements written out.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Notes, Run, Table};
use ohmic_session::Session;

fn results(netlist: &str) -> Table {
    let (session, loaded) =
        Session::parse("options.cir".into(), format!("Options\n{netlist}\n"), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let mut run =
        Run { sink: &mut sink, observer: &mut Notes::default(), cancel: &CancelToken::default() };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().pop().unwrap()
}

/// The first values of a result.
fn first(table: &Table, name: &str) -> f64 {
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    table.columns[at.unwrap()][0]
}

/// Both circuits have the same results at `v(b)`.
fn assert_same(short: &str, long: &str) {
    let (a, b) = (results(short), results(long));
    let (a, b) = (first(&a, "v(b)"), first(&b, "v(b)"));
    assert!((a - b).abs() < 1e-9 * a.abs(), "{a} {b}");
}

#[test]
fn every_node_gets_a_resistor_to_ground() {
    let netlist = "v1 a 0 1\nr1 a b 1k\n.op\n";
    assert_same(&format!("{netlist}.option rshunt=1k"), &format!("{netlist}r2 b 0 1k"));
    let found = first(&results(&format!("{netlist}.option rshunt=1k")), "v(b)");
    assert!((found - 0.5).abs() < 1e-6, "{found}");
}

#[test]
fn every_node_gets_a_capacitor_to_ground() {
    let netlist = "v1 a 0 ac 1\nr1 a b 1k\n.ac lin 1 1meg 1meg\n";
    assert_same(&format!("{netlist}.option cshunt=1n"), &format!("{netlist}c2 b 0 1n"));
}

#[test]
fn every_coil_gets_a_resistance() {
    let long = "v1 a 0 1\nl1 a c 1m\nr2 c b 1k\nr1 b 0 1k\n.op\n";
    let short = "v1 a 0 1\nl1 a b 1m\nr1 b 0 1k\n.op\n.option rseries=1k";
    assert_same(short, long);
}

#[test]
fn transistors_without_sizes_take_those_of_the_options() {
    let netlist = |size: &str| {
        format!(
            "v1 d 0 1\nr1 d b 10k\nm1 b d 0 0 nm {size}\n.model nm nmos(vto=0.5 kp=100u cj=1m)\n.op\n"
        )
    };
    assert_same(&format!("{}.option defw=20u defl=2u", netlist("")), &netlist("w=20u l=2u"));
}

#[test]
fn zero_adds_nothing() {
    let netlist = "v1 a 0 1\nr1 a b 1k\nr2 b 0 1k\n.op\n";
    let none = ".option rshunt=0 cshunt=0 rseries=0 defad=0 defas=0";
    assert_same(&format!("{netlist}{none}"), netlist);
}
