//! Pairs of pins of the IBIS files in `examples/ibis` against the transistors that the tables
//! were made from: how close the difference of both pins comes, and their middle.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ibis");

/// When the loop in the output that steers a current has settled, and the end.
const TIMES: [f64; 2] = [25e-9, 45e-9];

fn run(body: &str) -> Table {
    let text = format!("test\n{body}\n.tran 20p 45n 25n 20p\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from(FOLDER).join("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:#?}", loaded.diagnostics));
    assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    session
        .run(&analysis, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
        .unwrap();
    sink.into_tables().remove(0)
}

/// The voltages at the far ends.
fn ends(table: &Table, time: f64) -> [f64; 2] {
    ["v(a)", "v(b)"].map(|name| {
        let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
        let (times, values) = (&table.columns[0], &table.columns[at]);
        let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
        let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
        values[after - 1] + (values[after] - values[after - 1]) * share.clamp(0.0, 1.0)
    })
}

/// The effective difference between two runs, of the voltage between the ends and of their middle.
fn misses(a: &Table, b: &Table) -> [f64; 2] {
    const POINTS: u32 = 4000;
    let mut squares = [0.0; 2];
    for step in 0..=POINTS {
        let time = TIMES[0] + (TIMES[1] - TIMES[0]) * f64::from(step) / f64::from(POINTS);
        let [[a1, a2], [b1, b2]] = [ends(a, time), ends(b, time)];
        squares[0] += ((a1 - a2) - (b1 - b2)).powi(2);
        squares[1] += (f64::midpoint(a1, a2) - f64::midpoint(b1, b2)).powi(2);
    }
    squares.map(|sum| (sum / f64::from(POINTS + 1)).sqrt())
}

/// Two coupled traces with a resistor between their ends.
fn coupled(ohms: u32) -> String {
    format!(
        "P1 p n 0 a b 0 traces len=0.15\nR9 a b {ohms}\n\
         .model traces cpl r=0 0 0 l=300n 45n 300n g=0 0 0 c=120p -6p 120p length=1"
    )
}

/// Two single lines, of which one is 0.2 ns longer.
const UNEQUAL: &str = "T1 p 0 a 0 z0=50 td=1n\nT2 n 0 b 0 z0=50 td=1.2n\nR9 a b 100";

/// The package of both files between the pads and the pins.
fn package(ohms: &str, henries: &str, farads: &str) -> String {
    ["p", "n"]
        .map(|k| format!("R{k} {k}d {k}x {ohms}\nL{k} {k}x {k} {henries}\nC{k} {k} 0 {farads}\n"))
        .concat()
}

#[test]
fn two_separate_outputs_are_well_described() {
    let package = package("100m", "3n", "0.6p");
    for (load, most) in [(coupled(100), 0.03), (coupled(200), 0.03), (UNEQUAL.to_owned(), 0.03)] {
        let transistors = run(&format!(
            ".include io_cell.lib\n.temp 50\nVdd vdd 0 3.3\n\
             X1 pd i1 vdd c1 vdd 0 io_cell\nX2 nd i2 vdd c2 vdd 0 io_cell\n{package}\
             V1 i1 0 pulse(0 3.3 5.02n 10p 10p 10n 20n)\nV2 i2 0 pulse(3.3 0 5n 10p 10p 10n 20n)\n{load}"
        ));
        let pair = run(&format!(
            "B1 vdd 0 p n in file=io_cell.ibs pair=7\nV1 in 0 pulse(0 1 5n 10p 10p 10n 20n)\n{load}"
        ));
        let [difference, middle] = misses(&transistors, &pair);
        assert!(difference < most && middle < most, "{load}: {difference} V, {middle} V");
    }
}

/// The tables hold for the load at which they were measured. With another one the current that
/// this output steers stays, which two tables cannot know.
#[test]
fn an_output_that_steers_a_current_is_described_at_its_own_load() {
    let package = package("50m", "1n", "0.3p");
    let miss = |load: &str| {
        let transistors = run(&format!(
            ".include lvds_cell.lib\n.temp 50\nVdd vdd 0 3.3\nX1 pd nd in vdd 0 lvds_cell\n\
             {package}V1 in 0 pulse(0 3.3 5n 10p 10p 10n 20n)\n{load}"
        ));
        let pair = run(&format!(
            "B1 vdd 0 p n in file=lvds_cell.ibs pair=1\nV1 in 0 pulse(0 1 5n 10p 10p 10n 20n)\n{load}"
        ));
        misses(&transistors, &pair)
    };
    // The swing is 0.75 V.
    let [difference, middle] = miss(&coupled(100));
    assert!(difference < 0.025 && middle < 0.09, "{difference} V, {middle} V");
    // What the guide warns of. If this gets better, the guide is out of date.
    let [difference, _] = miss(&coupled(200));
    assert!(difference > 0.1, "{difference} V");
}

/// `.tran` of the example, with fewer bits.
#[test]
fn random_bits_leave_an_eye_open() {
    let text = std::fs::read_to_string(PathBuf::from(FOLDER).join("pair_line.cir")).unwrap();
    let body = text.split_once('\n').unwrap().1.split_once(".tran").unwrap().0;
    let table = run(body);
    let column = |name: &str| {
        let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
        &table.columns[at]
    };
    let least = column("v(open)").iter().copied().fold(f64::INFINITY, f64::min);
    assert!(least > 0.27 && least < 0.4, "{least}");
    let seen = column("v(seen)");
    assert!(seen.contains(&0.0) && seen.contains(&1.0));
}
