//! Currents, voltages and powers of devices that `.probe` and `i(r1)` ask for.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::{MemorySink, Run, Signal, Silent, Table};
use ohmic_session::{RowReader, Session};

fn load(body: &str) -> (Session, Vec<Diagnostic>) {
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    (session.unwrap_or_else(|| panic!("{body}\n{:?}", loaded.diagnostics)), loaded.diagnostics)
}

fn solve(session: &mut Session) -> Table {
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().remove(0)
}

/// The table of the first analysis of a netlist without warnings.
fn run(body: &str) -> Table {
    let (mut session, warnings) = load(body);
    assert_eq!(warnings, []);
    solve(&mut session)
}

fn at(table: &Table, name: &str) -> f64 {
    Signal::resolve(&table.info, name).unwrap().in_table(table, table.rows() - 1)[0]
}

#[track_caller]
fn close(found: f64, expected: f64) {
    let error = (found - expected).abs();
    assert!(error <= 1e-9 * expected.abs() + 1e-15, "{found:e} is not {expected:e}");
}

const STAGE: &str = "Vdd d 0 5\nVg g 0 1.5\nVb b 0 -1\nRl d o 1k\nM1 o g 0 b mm w=10u l=1u\n\
    .model mm nmos(kp=1e-4 vto=0.7)\n";

#[test]
fn the_current_of_an_element_is_a_result_in_every_analysis() {
    let table = run(&format!("{STAGE}.op\n.probe i(rl) i(m1,g) i(m1,1)"));
    let current = (5.0 - at(&table, "v(o)")) / 1e3;
    assert!(current > 1e-5);
    close(at(&table, "i(rl)"), current);
    close(at(&table, "rl#branch"), current);
    close(at(&table, "i(m1:d)"), current);
    close(at(&table, "i(m1,d)"), current);
    close(at(&table, "i(m1:g)"), 0.0);

    let table = run("V1 a 0 dc 0 ac 1\nR1 a 0 50\n.ac lin 1 1k 1k\n.probe i(r1)");
    close(at(&table, "ir(r1)"), 0.02);
}

#[test]
fn a_probe_changes_no_other_result_and_shows_no_node_of_its_own() {
    let without = run(&format!("{STAGE}.op"));
    let with = run(&format!("{STAGE}.op\n.probe alli"));
    for (variable, column) in without.info.variables.iter().zip(&without.columns) {
        close(at(&with, &variable.name), column[0]);
    }
    let names: Vec<&str> = with.info.variables.iter().map(|v| v.name.as_str()).collect();
    assert!(names.iter().all(|name| !name.contains("probe")), "{names:?}");
    for name in ["i(rl)", "i(m1:d)", "i(m1:g)", "i(m1:s)", "i(m1:b_tj)"] {
        assert!(names.contains(&name), "{names:?}");
    }
}

#[test]
fn ports_of_subcircuits_have_currents_and_powers() {
    let divider =
        "V1 a 0 5\nV2 b 0 2\nX1 a b 0 sub\n.subckt sub p q r\nR1 p q 1k\nR2 q r 1k\n.ends\n";
    let table =
        run(&format!("{divider}.op\n.probe i(x1) i(x1,q) p(x1) i(x1.r2) i(r.x1.r1) p(x1.r1)"));
    close(at(&table, "i(x1:p)"), 3e-3);
    close(at(&table, "i(x1:q)"), -1e-3);
    close(at(&table, "i(x1:r)"), -2e-3);
    close(at(&table, "x1:power"), 5.0 * 3e-3 - 2.0 * 1e-3);
    close(at(&table, "i(x1.r2)"), 2e-3);
    close(at(&table, "i(x1.r1)"), 3e-3);
    close(at(&table, "x1.r1:power"), 9e-3);
}

/// 1 V and 1 mA at rest, and half as much of the signal.
#[test]
fn the_power_in_ac_is_the_change_at_the_operating_point() {
    let table = run("V1 a 0 dc 2 ac 1\nR1 a b 1k\nR2 b 0 1k\n.ac lin 1 1k 1k\n.probe p(r1) vd(r1)");
    close(at(&table, "vd_r1"), 0.5);
    close(at(&table, "r1:power"), 1.0 * 0.5e-3 + 1e-3 * 0.5);
}

#[test]
fn one_port_can_be_measured_twice() {
    let table = run("V1 a 0 5\nX1 a 0 sub\n.subckt sub p q\nR1 p q 1k\n.ends\n.op\n\
                     .probe i(x1) i(x1,1) i(x1,p) p(x1)");
    close(at(&table, "i(x1)"), 5e-3);
    close(at(&table, "i(x1:p)"), 5e-3);
    close(at(&table, "x1:power"), 25e-3);
}

#[test]
fn copies_in_parallel_count_for_the_power() {
    let table =
        run("V1 a 0 5\nX1 a sub m=3\n.subckt sub p\nR1 p 0 1k\nL1 p x 1\nRx x 0 1k\n.ends\n\
                     .op\n.probe p(x1.r1) p(x1.rx) p(v1)");
    close(at(&table, "x1.r1:power"), 75e-3);
    close(at(&table, "x1.rx:power"), 75e-3);
    close(at(&table, "v1:power"), -150e-3);
}

#[test]
fn voltages_between_terminals() {
    let table = run(&format!(
        "{STAGE}R2 b 0 1k\n.op\n.probe vd(rl) vd(m1:d:s) vd(m1:1:0) vd(m1:4:g) vd(m1:1, r2:1)"
    ));
    let output = at(&table, "v(o)");
    let last = |name: &str| {
        let at = table.info.variables.iter().position(|variable| variable.name == name);
        table.columns[at.unwrap_or_else(|| panic!("no {name}"))][0]
    };
    close(last("vd_rl"), 5.0 - output);
    close(last("vd_m1:d:s"), output);
    close(last("vd_m1:d:0"), output);
    close(last("vd_m1:b_tj:g"), -2.5);
    close(last("vd_m1:d_r2:n1"), output + 1.0);
}

#[test]
fn what_probe_cannot_give_is_a_warning() {
    let digital = "V1 a 0 5\nR1 a 0 1k\nX1 a 0 sub\n.subckt sub p q\nA1 [p] [z] adc\nR1 p q 1k\n\
                   .model adc adc_bridge\nA2 [z] [y] dac\n.model dac dac_bridge\nRy y 0 1k\n.ends\n.op\n";
    let (_, warnings) =
        load(&format!("{digital}.probe i(r9) i(r1,3) i(x1) vd(r1:1) foo v(zz) vd(r1, a1:2)"));
    let messages: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
    for part in ["`r9`", "no terminal `3`", "`x1` has digital", "vd(r1:1)", "`foo`", "`zz`"] {
        assert!(messages.iter().any(|message| message.contains(part)), "{part}: {messages:?}");
    }
    assert_eq!(messages.len(), 7);
}

#[test]
fn save_keeps_what_probe_asks_for() {
    let (session, warnings) =
        load("V1 a 0 5\nR1 a b 1k\nR2 b 0 1k\n.op\n.save v(b)\n.probe i(r1) p(r2) vd(r1)");
    assert_eq!(warnings, []);
    let saves: Vec<&str> = session.deck().saves.iter().map(|save| save.signal.as_str()).collect();
    assert_eq!(saves, ["v(b)", "i(r1)", "r2:power", "vd_r1"]);
}

#[test]
fn elements_and_measurements_read_the_current_of_any_element() {
    let body = "V1 a 0 5\nR1 a 0 1k\nB1 b 0 v=100*i(r1)\nR2 b 0 1k\n.tran 1u 10u\n\
                .meas tran most max i(r2)\n.print tran i(r1)";
    let (mut session, warnings) = load(body);
    assert_eq!(warnings, []);
    let table = solve(&mut session);
    close(at(&table, "v(b)"), 0.5);
    let (measured, problems) = session.measure(&[table]);
    assert_eq!(problems, []);
    close(*measured[0].value.as_ref().unwrap(), 0.5e-3);
}

/// Quantities of devices are computed from tables without the added nodes.
#[test]
fn stored_rows_are_enough_for_quantities() {
    let (mut session, _) = load(&format!("{STAGE}.op\n.probe alli"));
    let table = solve(&mut session);
    let mut reader = RowReader::new(&session, &[]);
    reader.go_to(&[], table.columns.iter().map(|column| column[0]), false).unwrap();
    close(reader.quantity("m1", "id").unwrap(), at(&table, "i(rl)"));
}

/// The input of `.noise` is still a current.
#[test]
fn a_measured_current_source_stays_a_current_source() {
    let noise = |probe: &str| {
        let table =
            run(&format!("I1 0 a dc 0 ac 1\nR1 a 0 1k\n.noise v(a) i1 lin 1 1k 1k\n{probe}"));
        table.info.variables
    };
    assert_eq!(noise(".probe i(i1)"), noise(""));
}
